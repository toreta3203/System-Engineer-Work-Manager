//! Slack 알림: 안 끝난 할 일을 정해진 시각에 Slack Incoming Webhook 으로 보낸다.
//!
//! - 웹후크 주소는 비밀: 설정 화면에서 넣고 `data_dir/secrets/slack.url` (권한 600)에만 둔다.
//!   화면에는 가려서 보이고, 로그·오류 문구에도 주소를 남기지 않는다.
//! - 보내는 때: 기본 평일 09:00 (한국 시간). 설정에서 시각과 요일(평일/매일)을 바꾼다.
//!   그 시각이 지난 뒤 그날 아직 안 보냈으면 보낸다 (Mac이 9시에 꺼져 있었으면 켜진 뒤 그날 안에 한 번).
//! - 같은 날 두 번 보내지 않도록 마지막으로 보낸(확인한) 날짜를 `data_dir/slack-notify.conf` 에 남긴다.
//! - 안 끝난 할 일이 없으면 보내지 않는다.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use ewm_adapter_ical::civil_from_days;
use ewm_core_api::{Query, RecordSummary};

const KST: i64 = 9 * 3600;
pub const MAX_LINES: usize = 20;
/// 보내기 실패 뒤 다시 시도하기까지 (초)
const RETRY_SECS: i64 = 15 * 60;
const HOOK_PREFIX: &str = "https://hooks.slack.com/";

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// 하루 중 분 (09:00 → 540)
    pub minute: u32,
    /// true 면 매일, false 면 평일(월~금)만
    pub daily: bool,
    /// 메시지의 'EWM 할 일 열기' 링크 앞부분. 예: https://<기기>.ts.net
    pub link: String,
    /// 마지막으로 보낸(또는 보낼 것이 없어 확인만 한) 날 YYYY-MM-DD
    pub last_date: String,
    /// 마지막으로 실제 보낸 시각 (UNIX 초)
    pub last_sent: Option<i64>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { minute: 9 * 60, daily: false, link: String::new(), last_date: String::new(), last_sent: None }
    }
}

impl Settings {
    pub fn time_str(&self) -> String {
        format!("{:02}:{:02}", self.minute / 60, self.minute % 60)
    }

    fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            match k.trim() {
                "time" => {
                    if let Some(m) = parse_time(v) {
                        s.minute = m;
                    }
                }
                "days" => s.daily = v == "daily",
                "link" => s.link = v.to_string(),
                "last_date" => s.last_date = v.to_string(),
                "last_sent" => s.last_sent = v.parse().ok(),
                _ => {}
            }
        }
        s
    }

    fn render(&self) -> String {
        format!(
            "# EWM Slack 알림 설정 (설정 화면에서 바꿉니다)\ntime = {}\ndays = {}\nlink = {}\nlast_date = {}\nlast_sent = {}\n",
            self.time_str(),
            if self.daily { "daily" } else { "weekdays" },
            self.link,
            self.last_date,
            self.last_sent.map(|t| t.to_string()).unwrap_or_default()
        )
    }
}

/// "09:00" → 540
pub fn parse_time(v: &str) -> Option<u32> {
    let (h, m) = v.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// 한국 시간 기준 (날짜 일수, 하루 중 분, 요일 0=월)
pub fn local(now: i64) -> (i64, u32, i64) {
    let t = now + KST;
    let days = t.div_euclid(86_400);
    let minute = (t.rem_euclid(86_400) / 60) as u32;
    (days, minute, (days + 3).rem_euclid(7))
}

pub fn ymd(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// 지금 보낼 때인지: 보내는 요일이고, 정한 시각이 지났고, 오늘 아직 안 보냈으면.
pub fn is_due(s: &Settings, now: i64) -> bool {
    let (days, minute, weekday) = local(now);
    (s.daily || weekday < 5) && minute >= s.minute && s.last_date != ymd(days)
}

pub fn validate_url(u: &str) -> Result<(), String> {
    if !u.starts_with(HOOK_PREFIX) {
        return Err("https://hooks.slack.com/ 으로 시작하는 Slack Incoming Webhook 주소만 입력할 수 있습니다.".into());
    }
    if u.contains(char::is_whitespace) || u.len() > 300 || u.len() <= HOOK_PREFIX.len() {
        return Err("주소 형식이 올바르지 않습니다.".into());
    }
    Ok(())
}

/// 화면용: 앞부분만 보이고 비밀 부분은 가린다.
pub fn mask(u: &str) -> String {
    let keep: String = u.chars().take("https://hooks.slack.com/services/".len()).collect();
    format!("{keep}…")
}

/// Slack 글자에서 특수하게 읽히는 &, <, > 를 바꾼다.
fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// 안 끝난 할 일을 묶은 메시지. 할 일이 없으면 None.
pub fn build_message(open: &[RecordSummary], today: i64, link: &str) -> Option<String> {
    if open.is_empty() {
        return None;
    }
    let due_of = |r: &RecordSummary| r.fields.get("마감").and_then(|d| ewm_plugin_todo::date_days(d));
    let mut overdue = Vec::new();
    let mut today_list = Vec::new();
    let mut rest = Vec::new();
    for r in open {
        match due_of(r) {
            Some(d) if d < today => overdue.push(r),
            Some(d) if d == today => today_list.push(r),
            _ => rest.push(r),
        }
    }
    let line = |r: &RecordSummary| {
        let mut extra = Vec::new();
        if let Some(d) = r.fields.get("마감") {
            extra.push(ewm_plugin_todo::due_label(d, today));
        }
        if let Some(c) = r.fields.get("고객사") {
            extra.push(c.clone());
        }
        if extra.is_empty() {
            format!("• {}", esc(&r.title))
        } else {
            format!("• {}  _{}_", esc(&r.title), esc(&extra.join(" · ")))
        }
    };
    let mut out = vec![format!("*안 끝난 할 일 {}개*", open.len())];
    let mut shown = 0;
    for (name, group) in [("마감 지남", &overdue), ("오늘 마감", &today_list), ("남은 할 일", &rest)] {
        if group.is_empty() || shown >= MAX_LINES {
            continue;
        }
        out.push(String::new());
        out.push(format!("*{name} {}*", group.len()));
        for r in group.iter() {
            if shown >= MAX_LINES {
                break;
            }
            out.push(line(r));
            shown += 1;
        }
    }
    if open.len() > shown {
        out.push(format!("…그리고 {}개 더", open.len() - shown));
    }
    let link = link.trim().trim_end_matches('/');
    if link.starts_with("https://") || link.starts_with("http://") {
        out.push(String::new());
        out.push(format!("<{link}/p/todo|EWM 할 일 열기>"));
    }
    Some(out.join("\n"))
}

#[derive(Debug, Clone, Default)]
pub struct Status {
    pub last_try: Option<i64>,
    pub error: Option<String>,
    /// 마지막 결과 한 줄 (보냄, 보낼 것 없음 …)
    pub note: Option<String>,
}

pub struct Slack {
    secret: PathBuf,
    conf: PathBuf,
    status: Mutex<Status>,
}

impl Slack {
    pub fn new(data_dir: &std::path::Path) -> Self {
        Self {
            secret: data_dir.join("secrets").join("slack.url"),
            conf: data_dir.join("slack-notify.conf"),
            status: Mutex::new(Status::default()),
        }
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    pub fn url(&self) -> Option<String> {
        std::fs::read_to_string(&self.secret).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }

    pub fn set_url(&self, url: Option<&str>) -> Result<(), String> {
        match url.map(str::trim).filter(|u| !u.is_empty()) {
            None => {
                let _ = std::fs::remove_file(&self.secret);
                *self.status.lock().unwrap() = Status::default();
                Ok(())
            }
            Some(u) => {
                validate_url(u)?;
                let dir = self.secret.parent().ok_or("폴더 없음")?;
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                let tmp = dir.join(".slack.url.tmp");
                std::fs::write(&tmp, u).map_err(|e| e.to_string())?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
                    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
                }
                std::fs::rename(&tmp, &self.secret).map_err(|e| e.to_string())?;
                Ok(())
            }
        }
    }

    pub fn settings(&self) -> Settings {
        std::fs::read_to_string(&self.conf).map(|t| Settings::parse(&t)).unwrap_or_default()
    }

    pub fn save_settings(&self, s: &Settings) -> Result<(), String> {
        if let Some(d) = self.conf.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let tmp = self.conf.with_extension("conf.tmp");
        std::fs::write(&tmp, s.render()).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.conf).map_err(|e| e.to_string())
    }

    /// 1분마다 부른다. 보낼 때가 되었으면 보낸다.
    pub fn tick(&self, q: &dyn Query, now: i64) {
        let Some(url) = self.url() else { return };
        let mut s = self.settings();
        if !is_due(&s, now) {
            return;
        }
        // 실패 뒤에는 15분 기다렸다 다시
        if let Some(t) = self.status().last_try {
            if self.status().error.is_some() && now - t < RETRY_SECS {
                return;
            }
        }
        let (today, _, _) = local(now);
        let open = match ewm_plugin_todo::open_todos(q) {
            Ok(v) => v,
            Err(e) => {
                tracing::error!("Slack 알림: 할 일 읽기 실패: {e}");
                return;
            }
        };
        let mut st = Status { last_try: Some(now), ..Default::default() };
        match build_message(&open, today, &s.link) {
            None => {
                st.note = Some("미완료 할 일이 없어 발송하지 않았습니다".into());
                s.last_date = ymd(today);
            }
            Some(msg) => match post(&url, &msg) {
                Ok(()) => {
                    tracing::info!("Slack 알림 보냄: 할 일 {}개", open.len());
                    st.note = Some(format!("할 일 {}건을 발송하였습니다", open.len()));
                    s.last_date = ymd(today);
                    s.last_sent = Some(now);
                }
                Err(e) => {
                    tracing::warn!("Slack 알림 실패: {e}");
                    st.error = Some(e);
                }
            },
        }
        *self.status.lock().unwrap() = st;
        if let Err(e) = self.save_settings(&s) {
            tracing::error!("Slack 알림 설정 저장 실패: {e}");
        }
    }

    /// 설정 화면의 '테스트 보내기'. 할 일이 없어도 한 줄을 보낸다. 보낸 날짜 기록은 바꾸지 않는다.
    pub fn send_test(&self, q: &dyn Query, now: i64) -> Result<String, String> {
        let url = self.url().ok_or("웹후크 주소가 없습니다.")?;
        let s = self.settings();
        let (today, _, _) = local(now);
        let open = ewm_plugin_todo::open_todos(q).map_err(|e| e.to_string())?;
        let body = build_message(&open, today, &s.link).unwrap_or_else(|| "미완료 할 일이 없습니다.".into());
        let msg = format!("[EWM 테스트] 알림은 {} {}에 발송됩니다.\n\n{body}", if s.daily { "매일" } else { "평일" }, s.time_str());
        let r = post(&url, &msg);
        let mut st = self.status.lock().unwrap();
        st.last_try = Some(now);
        match &r {
            Ok(()) => {
                st.error = None;
                st.note = Some("테스트 메시지를 발송하였습니다".into());
            }
            Err(e) => st.error = Some(e.clone()),
        }
        r.map(|_| "테스트 메시지를 발송하였습니다. Slack을 확인하십시오.".into())
    }
}

/// 웹후크로 보내기. 오류 문구에 주소를 넣지 않는다 (ureq 오류는 주소를 포함하므로 종류만 남김).
fn post(url: &str, text: &str) -> Result<(), String> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(20)).build();
    let body = serde_json::json!({ "text": text }).to_string();
    match agent.post(url).set("Content-Type", "application/json; charset=utf-8").send_string(&body) {
        Ok(_) => Ok(()),
        Err(ureq::Error::Status(code, resp)) => {
            let reason: String = resp.into_string().unwrap_or_default().chars().take(80).collect();
            Err(match code {
                403 | 404 | 410 => format!("Slack이 {code}({reason})로 거절하였습니다. 웹후크가 삭제되었거나 주소가 올바르지 않을 수 있습니다."),
                _ => format!("Slack이 {code}({reason})로 응답하였습니다."),
            })
        }
        Err(ureq::Error::Transport(t)) => Err(format!("연결 실패 ({:?})", t.kind())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use ewm_adapter_ical::days_from_civil;
    use ewm_core_api::SourceRef;

    fn todo(title: &str, due: Option<&str>, customer: Option<&str>) -> RecordSummary {
        let mut fields = BTreeMap::new();
        if let Some(d) = due {
            fields.insert("마감".to_string(), d.to_string());
        }
        if let Some(c) = customer {
            fields.insert("고객사".to_string(), c.to_string());
        }
        RecordSummary {
            uid: format!("todo:{title}"),
            kind: "todo".into(),
            title: title.into(),
            tags: vec![],
            fields,
            source: SourceRef { source_id: "todo".into(), path: "할일.md".into(), location: None },
            updated_at: 0,
        }
    }

    /// 한국 시간 y-m-d h:m 의 UNIX 초
    fn at(y: i64, m: u32, d: u32, h: i64, min: i64) -> i64 {
        days_from_civil(y, m, d) * 86_400 + h * 3600 + min * 60 - KST
    }

    #[test]
    fn message_groups_and_limits() {
        let today = days_from_civil(2026, 12, 15);
        assert!(build_message(&[], today, "https://x.ts.net").is_none());
        let list = vec![
            todo("보고서 <초안> & 검토", Some("2026-12-13"), Some("KCB")),
            todo("패치", Some("2026-12-15"), None),
            todo("견적", None, Some("롯데카드")),
        ];
        let m = build_message(&list, today, "https://x.ts.net/").unwrap();
        assert!(m.starts_with("*안 끝난 할 일 3개*"));
        let (a, b, c) = (m.find("*마감 지남 1*").unwrap(), m.find("*오늘 마감 1*").unwrap(), m.find("*남은 할 일 1*").unwrap());
        assert!(a < b && b < c);
        assert!(m.contains("• 보고서 &lt;초안&gt; &amp; 검토  _12/13(일) 2일 지남 · KCB_"));
        assert!(m.contains("• 패치  _12/15(화) 오늘_"));
        assert!(m.contains("• 견적  _롯데카드_"));
        assert!(m.ends_with("<https://x.ts.net/p/todo|EWM 할 일 열기>"));
        // 20줄까지만
        let many: Vec<_> = (0..25).map(|i| todo(&format!("일{i}"), None, None)).collect();
        let m = build_message(&many, today, "").unwrap();
        assert_eq!(m.lines().filter(|l| l.starts_with("• ")).count(), MAX_LINES);
        assert!(m.contains("…그리고 5개 더") && !m.contains("EWM 할 일 열기"));
    }

    #[test]
    fn due_timing() {
        let mut s = Settings::default(); // 평일 09:00
        // 2026-12-15 화요일
        assert!(!is_due(&s, at(2026, 12, 15, 8, 59)));
        assert!(is_due(&s, at(2026, 12, 15, 9, 0)));
        // Mac이 꺼져 있다가 오후에 켜져도 그날 안에 한 번
        assert!(is_due(&s, at(2026, 12, 15, 15, 30)));
        s.last_date = "2026-12-15".into();
        assert!(!is_due(&s, at(2026, 12, 15, 15, 31)));
        assert!(is_due(&s, at(2026, 12, 16, 9, 1)));
        // 토요일은 평일 설정에서 건너뛰고, 매일이면 보낸다
        assert!(!is_due(&s, at(2026, 12, 19, 10, 0)));
        s.daily = true;
        assert!(is_due(&s, at(2026, 12, 19, 10, 0)));
        // UTC 자정 근처: 한국 시간 00:30 은 그날 09:00 전
        s.minute = parse_time("07:30").unwrap();
        assert!(!is_due(&s, at(2026, 12, 20, 0, 30)));
        assert_eq!(parse_time("24:00"), None);
        assert_eq!(parse_time("9:05"), Some(545));
    }

    #[test]
    fn url_rules_and_settings_file() {
        assert!(validate_url("https://hooks.slack.com/services/T000/B000/XXXX").is_ok());
        for bad in ["http://hooks.slack.com/services/x", "https://hooks.slack.com.evil.com/x", "https://example.com/hooks.slack.com/", "https://hooks.slack.com/", "https://hooks.slack.com/services/a b"] {
            assert!(validate_url(bad).is_err(), "{bad}");
        }
        assert!(!mask("https://hooks.slack.com/services/T000/B000/SECRET").contains("SECRET"));

        let dir = tempfile::tempdir().unwrap();
        let slack = Slack::new(dir.path());
        assert!(slack.url().is_none());
        assert!(slack.set_url(Some("https://evil.com/x")).is_err());
        slack.set_url(Some(" https://hooks.slack.com/services/T/B/S ")).unwrap();
        assert_eq!(slack.url().as_deref(), Some("https://hooks.slack.com/services/T/B/S"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join("secrets/slack.url")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let mut s = slack.settings();
        assert_eq!((s.time_str().as_str(), s.daily), ("09:00", false));
        s.minute = 8 * 60 + 30;
        s.daily = true;
        s.link = "https://x.ts.net".into();
        s.last_date = "2026-12-15".into();
        s.last_sent = Some(42);
        slack.save_settings(&s).unwrap();
        assert_eq!(slack.settings(), s);
        slack.set_url(None).unwrap();
        assert!(slack.url().is_none());
    }
}
