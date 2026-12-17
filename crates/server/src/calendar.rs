//! 구글 캘린더 가져오기: 비공개 iCal 주소에서 `.ics` 를 받아 원본 폴더에 저장한다.
//! 주소는 비밀이므로 설정 화면에서 넣고 `data_dir/secrets/<원본 id>.url` 에만 둔다 (권한 600).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use ewm_core::config::SourceConfig;
use ewm_core::Config;

#[derive(Debug, Clone, Default)]
pub struct CalStatus {
    pub last_try: Option<i64>,
    pub last_ok: Option<i64>,
    pub error: Option<String>,
    pub bytes: usize,
}

pub struct Calendars {
    sources: Vec<SourceConfig>,
    secrets_dir: PathBuf,
    status: Mutex<BTreeMap<String, CalStatus>>,
}

pub const MAX_BYTES: u64 = 20 * 1024 * 1024;

impl Calendars {
    pub fn new(cfg: &Config) -> Self {
        Self {
            sources: cfg.sources.iter().filter(|s| s.adapter == ewm_adapter_ical::ADAPTER_NAME).cloned().collect(),
            secrets_dir: cfg.data_dir.join("secrets"),
            status: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn ids(&self) -> Vec<String> {
        self.sources.iter().map(|s| s.id.clone()).collect()
    }

    pub fn status(&self, id: &str) -> CalStatus {
        self.status.lock().unwrap().get(id).cloned().unwrap_or_default()
    }

    /// 가장 짧은 가져오기 주기(분). 기본 10분.
    pub fn refresh_minutes(&self) -> u64 {
        self.sources
            .iter()
            .filter_map(|s| s.options.get("refresh_minutes").and_then(|v| v.parse().ok()))
            .min()
            .unwrap_or(10)
            .max(1)
    }

    fn secret_path(&self, id: &str) -> PathBuf {
        self.secrets_dir.join(format!("{id}.url"))
    }

    /// 주소: 설정 파일 options.url 이 있으면 그것, 없으면 설정 화면에서 저장한 것.
    pub fn url(&self, id: &str) -> Option<String> {
        let src = self.sources.iter().find(|s| s.id == id)?;
        if let Some(u) = src.options.get("url").filter(|u| !u.trim().is_empty()) {
            return Some(u.trim().to_string());
        }
        std::fs::read_to_string(self.secret_path(id)).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }

    pub fn set_url(&self, id: &str, url: Option<&str>) -> Result<(), String> {
        if !self.sources.iter().any(|s| s.id == id) {
            return Err("알 수 없는 캘린더".into());
        }
        let path = self.secret_path(id);
        match url.map(str::trim).filter(|u| !u.is_empty()) {
            None => {
                let _ = std::fs::remove_file(&path);
                self.status.lock().unwrap().remove(id);
                Ok(())
            }
            Some(u) => {
                validate_url(u)?;
                std::fs::create_dir_all(&self.secrets_dir).map_err(|e| e.to_string())?;
                std::fs::write(&path, u).map_err(|e| e.to_string())?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
                    let _ = std::fs::set_permissions(&self.secrets_dir, std::fs::Permissions::from_mode(0o700));
                }
                Ok(())
            }
        }
    }

    /// 모든 캘린더를 가져온다. 하나라도 새로 받으면 true.
    pub fn fetch_all(&self) -> bool {
        let mut any = false;
        for s in &self.sources {
            if self.url(&s.id).is_some() {
                any |= self.fetch(&s.id);
            }
        }
        any
    }

    pub fn fetch(&self, id: &str) -> bool {
        let Some(src) = self.sources.iter().find(|s| s.id == id) else { return false };
        let Some(url) = self.url(id) else { return false };
        let now = ewm_core_api::unix_now();
        let res = download(&url).and_then(|body| {
            std::fs::create_dir_all(&src.path).map_err(|e| e.to_string())?;
            let dest = src.path.join(ewm_adapter_ical::FILE_NAME);
            if std::fs::read(&dest).ok().as_deref() == Some(body.as_slice()) {
                return Ok((body.len(), false));
            }
            let tmp = src.path.join(".calendar.ics.tmp");
            std::fs::write(&tmp, &body).map_err(|e| e.to_string())?;
            // 일정 내용이므로 이 계정만 읽게
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
            }
            std::fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
            Ok((body.len(), true))
        });
        let mut st = self.status.lock().unwrap();
        let e = st.entry(id.to_string()).or_default();
        e.last_try = Some(now);
        match res {
            Ok((n, changed)) => {
                e.last_ok = Some(now);
                e.error = None;
                e.bytes = n;
                changed
            }
            Err(err) => {
                tracing::warn!("[{id}] 캘린더 가져오기 실패: {err}");
                e.error = Some(err);
                false
            }
        }
    }
}

pub fn validate_url(u: &str) -> Result<(), String> {
    if !u.starts_with("https://") {
        return Err("https:// 로 시작하는 주소를 입력하십시오.".into());
    }
    if u.contains(char::is_whitespace) {
        return Err("주소에 공백이 포함되어 있습니다.".into());
    }
    Ok(())
}

/// 화면에 보여줄 때 비밀 부분을 가린다.
pub fn mask(u: &str) -> String {
    let keep: String = u.chars().take(42).collect();
    format!("{keep}…")
}

fn download(url: &str) -> Result<Vec<u8>, String> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(30)).build();
    let resp = agent.get(url).call().map_err(|e| match e {
        ureq::Error::Status(code, _) => format!("서버가 {code} 로 응답 (주소가 변경되었거나 재설정되었을 수 있습니다)"),
        other => format!("연결 실패: {other}"),
    })?;
    let mut body = Vec::new();
    use std::io::Read;
    resp.into_reader().take(MAX_BYTES).read_to_end(&mut body).map_err(|e| e.to_string())?;
    let head = String::from_utf8_lossy(&body[..body.len().min(200)]).to_string();
    if !head.trim_start_matches('\u{feff}').trim_start().starts_with("BEGIN:VCALENDAR") {
        return Err("iCal 형식이 아닙니다. 'iCal 형식의 비공개 주소'를 입력하였는지 확인하십시오.".into());
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_rules() {
        assert!(validate_url("http://x").is_err());
        assert!(validate_url("https://calendar.google.com/calendar/ical/a/private-b/basic.ics").is_ok());
        assert!(mask("https://calendar.google.com/calendar/ical/abc/private-secret/basic.ics").ends_with('…'));
        assert!(!mask("https://calendar.google.com/calendar/ical/abc/private-secret/basic.ics").contains("secret"));
    }
}
