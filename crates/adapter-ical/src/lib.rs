//! iCal 어댑터: 구글 캘린더의 비공개 iCal 주소에서 받아 둔 `.ics` 파일을 작업 일정 레코드로 바꾼다.
//!
//! - 일정 하나 = `kind = "schedule"` 레코드 하나. 반복 일정은 앞뒤 기간 안의 날짜마다 하나씩 만든다.
//! - 제목이 `[고객사] 작업명` 이면 대괄호 안을 고객사로 본다 (장비·장애 기록과 고객사로 이어짐).
//! - 시간은 한국 시간(UTC+9)으로 보여준다. TZID 가 붙은 시각은 그 표기 그대로 쓴다.
//! - 읽기 전용. 일정 추가·수정은 구글 캘린더에서 한다.

use std::collections::BTreeMap;
use std::path::Path;

use ewm_core_api::{unix_now, Adapter, AdapterError, AdapterFactory, Record, SourceContext, SourceRef};

pub const ADAPTER_NAME: &str = "ical";
pub const FILE_NAME: &str = "calendar.ics";
const KST: i64 = 9 * 3600;
/// 반복 일정을 펼칠 기간 (오늘 기준 과거·미래 일수)
const PAST_DAYS: i64 = 120;
const FUTURE_DAYS: i64 = 400;
const MAX_OCCURRENCES: usize = 400;

pub struct IcalFactory;

impl AdapterFactory for IcalFactory {
    fn name(&self) -> &str {
        ADAPTER_NAME
    }
    fn create(&self) -> Box<dyn Adapter> {
        Box::new(IcalAdapter)
    }
}

pub struct IcalAdapter;

impl Adapter for IcalAdapter {
    fn name(&self) -> &str {
        ADAPTER_NAME
    }
    fn accepts(&self, p: &Path) -> bool {
        p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ics"))
    }
    fn read(&self, ctx: &SourceContext, rel: &Path) -> Result<Vec<Record>, AdapterError> {
        let text = String::from_utf8_lossy(&std::fs::read(ctx.root.join(rel))?).into_owned();
        let path = rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
        let events = parse_ics(&text);
        let today = (unix_now() + KST).div_euclid(86_400);
        Ok(to_records(&ctx.source_id, &path, &events, today))
    }
}

// ---------------------------------------------------------------------------
// 날짜 계산
// ---------------------------------------------------------------------------

pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn weekday(days: i64) -> u32 {
    // 1970-01-01 = 목요일. 0=월 … 6=일
    ((days + 3).rem_euclid(7)) as u32
}

fn ymd(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// 일정 시각: 날짜(일 수)와 하루 중 초. 종일이면 None.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct When {
    pub day: i64,
    pub secs: Option<i64>,
}

/// `20261218`, `20261218T220000`, `20261218T130000Z` → 한국 시간 기준 When.
pub fn parse_when(v: &str) -> Option<When> {
    let v = v.trim();
    let (date, time) = match v.split_once('T') {
        Some((d, t)) => (d, Some(t)),
        None => (v, None),
    };
    if date.len() != 8 {
        return None;
    }
    let y: i64 = date[0..4].parse().ok()?;
    let m: u32 = date[4..6].parse().ok()?;
    let d: u32 = date[6..8].parse().ok()?;
    let day = days_from_civil(y, m, d);
    let Some(t) = time else { return Some(When { day, secs: None }) };
    let utc = t.ends_with('Z');
    let t = t.trim_end_matches('Z');
    if t.len() < 4 {
        return None;
    }
    let hh: i64 = t[0..2].parse().ok()?;
    let mm: i64 = t[2..4].parse().ok()?;
    let ss: i64 = t.get(4..6).and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut total = day * 86_400 + hh * 3600 + mm * 60 + ss;
    if utc {
        total += KST;
    }
    Some(When { day: total.div_euclid(86_400), secs: Some(total.rem_euclid(86_400)) })
}

// ---------------------------------------------------------------------------
// ICS 해석
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Event {
    pub uid: String,
    pub summary: String,
    pub description: String,
    pub location: String,
    pub start: Option<When>,
    pub end: Option<When>,
    pub rrule: Option<String>,
    pub exdates: Vec<i64>,
    pub status: String,
    pub url: String,
    /// 반복 일정 중 하나만 바뀐 경우 (RECURRENCE-ID)
    pub recurrence_id: Option<When>,
}

fn unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut it = v.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn parse_ics(text: &str) -> Vec<Event> {
    // 줄 이어붙이기 (다음 줄이 공백·탭으로 시작하면 앞 줄에 이어짐)
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.trim_end_matches('\r');
        if (raw.starts_with(' ') || raw.starts_with('\t')) && !lines.is_empty() {
            lines.last_mut().unwrap().push_str(&raw[1..]);
        } else {
            lines.push(raw.to_string());
        }
    }
    let mut events = Vec::new();
    let mut cur: Option<Event> = None;
    let mut depth = 0; // VEVENT 안의 VALARM 등은 건너뜀
    for line in lines {
        if line == "BEGIN:VEVENT" {
            cur = Some(Event::default());
            depth = 0;
            continue;
        }
        if line == "END:VEVENT" {
            if let Some(e) = cur.take() {
                events.push(e);
            }
            continue;
        }
        let Some(e) = cur.as_mut() else { continue };
        if line.starts_with("BEGIN:") {
            depth += 1;
            continue;
        }
        if line.starts_with("END:") {
            depth -= 1;
            continue;
        }
        if depth > 0 {
            continue;
        }
        let Some((head, value)) = line.split_once(':') else { continue };
        let name = head.split(';').next().unwrap_or("").to_ascii_uppercase();
        match name.as_str() {
            "UID" => e.uid = value.to_string(),
            "SUMMARY" => e.summary = unescape(value),
            "DESCRIPTION" => e.description = unescape(value),
            "LOCATION" => e.location = unescape(value),
            "STATUS" => e.status = value.to_string(),
            "URL" => e.url = value.to_string(),
            "DTSTART" => e.start = parse_when(value),
            "DTEND" => e.end = parse_when(value),
            "RRULE" => e.rrule = Some(value.to_string()),
            "RECURRENCE-ID" => e.recurrence_id = parse_when(value),
            "EXDATE" => e.exdates.extend(value.split(',').filter_map(parse_when).map(|w| w.day)),
            _ => {}
        }
    }
    events
}

/// 반복 규칙을 [from, to] 일 범위 안의 시작 날짜 목록으로 펼친다.
/// 지원: FREQ=DAILY/WEEKLY/MONTHLY/YEARLY, INTERVAL, COUNT, UNTIL, BYDAY(주간).
pub fn expand(start: i64, rrule: &str, from: i64, to: i64) -> Vec<i64> {
    let mut freq = "";
    let mut interval: i64 = 1;
    let mut count: Option<usize> = None;
    let mut until: Option<i64> = None;
    let mut byday: Vec<u32> = Vec::new();
    for part in rrule.split(';') {
        let Some((k, v)) = part.split_once('=') else { continue };
        match k {
            "FREQ" => freq = v,
            "INTERVAL" => interval = v.parse().unwrap_or(1).max(1),
            "COUNT" => count = v.parse().ok(),
            "UNTIL" => until = parse_when(v).map(|w| w.day),
            "BYDAY" => {
                byday = v
                    .split(',')
                    .filter_map(|d| {
                        let d = d.trim_start_matches(|c: char| c == '-' || c == '+' || c.is_ascii_digit());
                        ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].iter().position(|x| *x == d).map(|i| i as u32)
                    })
                    .collect()
            }
            _ => {}
        }
    }
    let last = until.map(|u| u.min(to)).unwrap_or(to);
    let mut out = Vec::new();
    let mut n = 0usize;
    let mut push = |d: i64, out: &mut Vec<i64>| -> bool {
        if d > last {
            return false;
        }
        n += 1;
        if count.is_some_and(|c| n > c) {
            return false;
        }
        if d >= from {
            out.push(d);
        }
        out.len() < MAX_OCCURRENCES
    };
    match freq {
        "DAILY" => {
            let mut d = start;
            while push(d, &mut out) {
                d += interval;
            }
        }
        "WEEKLY" => {
            let days = if byday.is_empty() { vec![weekday(start)] } else { byday };
            let week0 = start - weekday(start) as i64; // 그 주 월요일
            let mut w = 0;
            'outer: loop {
                let monday = week0 + w * 7 * interval;
                if monday > last {
                    break;
                }
                let mut ds: Vec<i64> = days.iter().map(|wd| monday + *wd as i64).filter(|d| *d >= start).collect();
                ds.sort();
                for d in ds {
                    if !push(d, &mut out) {
                        break 'outer;
                    }
                }
                w += 1;
            }
        }
        "MONTHLY" | "YEARLY" => {
            let (y0, m0, d0) = civil_from_days(start);
            let mut k: i64 = 0;
            loop {
                let months = if freq == "MONTHLY" { k * interval } else { k * interval * 12 };
                let total = (y0 * 12 + (m0 as i64 - 1)) + months;
                let (y, m) = (total.div_euclid(12), (total.rem_euclid(12) + 1) as u32);
                let d = days_from_civil(y, m, d0);
                // 31일 같은 날이 없는 달은 건너뜀
                if civil_from_days(d).2 == d0 {
                    if !push(d, &mut out) {
                        break;
                    }
                } else if d > last {
                    break;
                }
                k += 1;
                if k > 2000 {
                    break;
                }
            }
        }
        _ => {
            push(start, &mut out);
        }
    }
    out
}

/// 캘린더 제목에서 읽은 항목. 양식: "[분류] 담당자 / 고객사 / 내용"
#[derive(Debug, Default, Clone, PartialEq)]
pub struct TitleParts {
    /// 맨 앞 [ ] 안 (기술지원, 기술지원(원격), 연차_오후반차, 대체휴무 …)
    pub category: Option<String>,
    pub person: Option<String>,
    pub customer: Option<String>,
    /// 고객사 뒤의 작업 내용
    pub task: Option<String>,
}

/// 고객사 칸이 없는 분류 (두 번째 칸이 고객사가 아님)
const NO_CUSTOMER: [&str; 7] = ["연차", "휴무", "반차", "휴가", "병가", "교육", "외부일정"];

/// 분류의 기본 이름: "기술지원(원격)" → "기술지원", "연차_오후반차" → "연차"
pub fn base_category(c: &str) -> String {
    c.split(['(', '_', ' ']).next().unwrap_or(c).trim().to_string()
}

pub fn parse_title(summary: &str) -> TitleParts {
    let s = summary.trim();
    let mut p = TitleParts::default();
    let rest = match s.strip_prefix('[').and_then(|r| r.split_once(']')) {
        Some((c, rest)) if !c.trim().is_empty() => {
            p.category = Some(c.trim().to_string());
            rest.trim()
        }
        _ => {
            // 괄호 없는 "장혜경_외부일정" → 담당자 + 분류
            if !s.contains(' ') && !s.contains('/') {
                if let Some((who, cat)) = s.split_once('_') {
                    if !who.is_empty() && !cat.is_empty() {
                        p.person = Some(who.to_string());
                        p.category = Some(cat.to_string());
                    }
                }
            }
            return p;
        }
    };
    let parts: Vec<&str> = rest.split('/').map(str::trim).filter(|x| !x.is_empty()).collect();
    if let Some(first) = parts.first() {
        p.person = Some(first.to_string());
    }
    let cat = p.category.as_deref().unwrap_or("");
    let leave = NO_CUSTOMER.iter().any(|k| cat.contains(k));
    if parts.len() >= 2 {
        if leave {
            p.task = Some(parts[1..].join(" / "));
        } else {
            p.customer = Some(parts[1].to_string());
            if parts.len() >= 3 {
                p.task = Some(parts[2..].join(" / "));
            }
        }
    }
    p
}

/// '담당자 / 고객사 / 내용' 처럼 셋 이상으로 나뉜 제목에서 확인된 고객사들
pub fn known_customers<'a>(summaries: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut set = std::collections::BTreeSet::new();
    for s in summaries {
        let p = parse_title(s);
        if let (Some(c), Some(_)) = (p.customer, p.task) {
            set.insert(c);
        }
    }
    set.into_iter().collect()
}

/// '/' 가 하나뿐이라 "KCB 11월 정기점검" 전체가 고객사로 읽힌 경우,
/// 알려진 고객사명(가장 긴 것)으로 시작하면 그 이름만 고객사로, 나머지는 작업으로 나눈다.
pub fn split_known_customer(p: &mut TitleParts, known: &[String]) {
    if p.task.is_some() {
        return;
    }
    let Some(c) = p.customer.clone() else { return };
    let best = known
        .iter()
        .filter(|k| c.len() > k.len() && c.starts_with(k.as_str()) && c[k.len()..].starts_with(char::is_whitespace))
        .max_by_key(|k| k.len());
    if let Some(k) = best {
        let rest = c[k.len()..].trim().to_string();
        p.customer = Some(k.clone());
        if !rest.is_empty() {
            p.task = Some(rest);
        }
    }
}

fn hhmm(secs: i64) -> String {
    format!("{:02}:{:02}", secs / 3600, (secs % 3600) / 60)
}

pub fn to_records(source_id: &str, path: &str, events: &[Event], today: i64) -> Vec<Record> {
    let (from, to) = (today - PAST_DAYS, today + FUTURE_DAYS);
    // 반복 일정에서 따로 바뀐 날 (uid, 날짜)
    let overridden: std::collections::HashSet<(String, i64)> = events
        .iter()
        .filter_map(|e| e.recurrence_id.map(|r| (e.uid.clone(), r.day)))
        .collect();
    let known = known_customers(events.iter().map(|e| e.summary.as_str()));
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for e in events {
        let Some(start) = e.start else { continue };
        if e.status.eq_ignore_ascii_case("CANCELLED") {
            continue;
        }
        let days: Vec<i64> = match (&e.rrule, e.recurrence_id) {
            (Some(r), None) => expand(start.day, r, from, to)
                .into_iter()
                .filter(|d| !e.exdates.contains(d) && !overridden.contains(&(e.uid.clone(), *d)))
                .collect(),
            _ => vec![start.day],
        };
        let mut parts = parse_title(&e.summary);
        split_known_customer(&mut parts, &known);
        let customer = parts.customer.clone();
        // 제목은 구글 캘린더에 보이는 그대로
        let title = if e.summary.trim().is_empty() { "(제목 없음)".to_string() } else { e.summary.trim().to_string() };
        let span = match (start, e.end) {
            (When { secs: None, day }, Some(When { secs: None, day: end })) => (end - day - 1).max(0),
            _ => 0,
        };
        for d in days {
            let uid = format!("cal:{source_id}:{}:{}", e.uid, ymd(d));
            if !seen.insert(uid.clone()) {
                continue;
            }
            let mut f = BTreeMap::new();
            let date = ymd(d);
            f.insert("날짜".to_string(), date.clone());
            f.insert("_date".to_string(), date.clone());
            match start.secs {
                Some(s) => {
                    let mut t = hhmm(s);
                    if let Some(When { secs: Some(es), .. }) = e.end {
                        t = format!("{t}~{}", hhmm(es));
                    }
                    f.insert("시간".to_string(), t);
                }
                None => {
                    let v = if span > 0 { format!("종일 ({}일간)", span + 1) } else { "종일".to_string() };
                    f.insert("시간".to_string(), v);
                }
            }
            if let Some(c) = &customer {
                f.insert("고객사".to_string(), c.clone());
                f.insert("customer".to_string(), c.clone());
            }
            if let Some(c) = &parts.category {
                f.insert("분류".to_string(), c.clone());
                let b = base_category(c);
                if b != *c {
                    f.insert("분류(기본)".to_string(), b);
                }
            }
            if let Some(p) = &parts.person {
                f.insert("담당자".to_string(), p.clone());
            }
            if let Some(t) = &parts.task {
                f.insert("작업".to_string(), t.clone());
            }
            if !e.location.is_empty() {
                f.insert("장소".to_string(), e.location.clone());
            }
            if !e.description.is_empty() {
                f.insert("메모".to_string(), e.description.clone());
            }
            if e.rrule.is_some() {
                f.insert("반복".to_string(), "예".to_string());
            }
            f.insert("상태".to_string(), if d < today { "지남".to_string() } else { "예정".to_string() });
            f.insert("_columns".to_string(), ["날짜", "시간", "분류", "담당자", "고객사", "작업", "장소", "메모", "반복"].join("\u{1f}"));
            let mut body = format!("{}\n", e.summary);
            for k in ["장소", "메모"] {
                if let Some(v) = f.get(k) {
                    body.push_str(&format!("{k}: {v}\n"));
                }
            }
            out.push(Record {
                uid,
                kind: "schedule".into(),
                title: title.clone(),
                body,
                // 분류를 태그로도 (tag:기술지원 으로 찾기, '기술지원(원격)'도 '기술지원'에 묶임)
                tags: parts
                    .category
                    .iter()
                    .flat_map(|c| [c.clone(), base_category(c)])
                    .collect::<std::collections::BTreeSet<_>>()
                    .into_iter()
                    .collect(),
                fields: f,
                links: Vec::new(),
                source: SourceRef { source_id: source_id.into(), path: path.into(), location: Some(date) },
                updated_at: d * 86_400 - KST + start.secs.unwrap_or(0),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICS: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:a1@google.com\r\nDTSTART:20261218T130000Z\r\nDTEND:20261218T150000Z\r\nSUMMARY:[기술지원] 홍길동 / 가나다전자 / DB서버 정기 패치\r\nLOCATION:본사 전산실\r\nDESCRIPTION:커널 업데이트\\n재부팅 포함\r\nBEGIN:VALARM\r\nSUMMARY:알림\r\nEND:VALARM\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:w1@google.com\r\nDTSTART;TZID=Asia/Seoul:20261201T090000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,TH;COUNT=6\r\nEXDATE;TZID=Asia/Seoul:20261204T090000\r\nSUMMARY:주간 점검 회의가 아주 길어서 줄이 넘어가\r\n 는 경우\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:d1@google.com\r\nDTSTART;VALUE=DATE:20261224\r\nDTEND;VALUE=DATE:20261226\r\nSUMMARY:휴가\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:x@google.com\r\nDTSTART:20261220T010000Z\r\nSTATUS:CANCELLED\r\nSUMMARY:취소됨\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn dates_roundtrip() {
        for d in [-1000, 0, 20_437, 20_800] {
            let (y, m, dd) = civil_from_days(d);
            assert_eq!(days_from_civil(y, m, dd), d);
        }
        assert_eq!(weekday(days_from_civil(2026, 12, 14)), 0); // 월요일
    }

    #[test]
    fn parses_and_expands() {
        let ev = parse_ics(ICS);
        assert_eq!(ev.len(), 4);
        assert_eq!(ev[0].summary, "[기술지원] 홍길동 / 가나다전자 / DB서버 정기 패치");
        assert_eq!(ev[0].description, "커널 업데이트\n재부팅 포함");
        assert_eq!(ev[1].summary, "주간 점검 회의가 아주 길어서 줄이 넘어가는 경우");
        // UTC 13:00 → 한국 22:00
        assert_eq!(ev[0].start, Some(When { day: days_from_civil(2026, 12, 18), secs: Some(22 * 3600) }));

        let today = days_from_civil(2026, 12, 15);
        let recs = to_records("cal", "calendar.ics", &ev, today);
        let patch = recs.iter().find(|r| r.title.ends_with("DB서버 정기 패치")).unwrap();
        assert_eq!(patch.fields["날짜"], "2026-12-18");
        assert_eq!(patch.fields["시간"], "22:00~00:00");
        assert_eq!(patch.fields["customer"], "가나다전자");
        assert_eq!(patch.fields["분류"], "기술지원");
        assert_eq!(patch.fields["담당자"], "홍길동");
        assert_eq!(patch.fields["작업"], "DB서버 정기 패치");
        assert_eq!(patch.tags, vec!["기술지원".to_string()]);
        assert_eq!(patch.fields["상태"], "예정");
        // 주간 반복: 12/3(목), 12/7(월), 12/10, 12/14, 12/17 (12/1은 화요일이라 첫 주 월요일 전, 12/4 는 목요일이 아니라 무관)
        let weekly: Vec<&str> =
            recs.iter().filter(|r| r.title.starts_with("주간")).map(|r| r.fields["날짜"].as_str()).collect();
        assert_eq!(weekly, vec!["2026-12-03", "2026-12-07", "2026-12-10", "2026-12-14", "2026-12-17", "2026-12-21"]);
        let vac = recs.iter().find(|r| r.title == "휴가").unwrap();
        assert_eq!(vac.fields["시간"], "종일 (2일간)");
        assert!(!recs.iter().any(|r| r.title == "취소됨"));
    }

    #[test]
    fn monthly_and_until_and_exdate() {
        let start = days_from_civil(2026, 1, 31);
        let d = expand(start, "FREQ=MONTHLY;UNTIL=20260701T000000Z", start, start + 400);
        let s: Vec<String> = d.iter().map(|x| ymd(*x)).collect();
        assert_eq!(s, vec!["2026-01-31", "2026-03-31", "2026-05-31"]);
        let start = days_from_civil(2026, 12, 1);
        assert_eq!(expand(start, "FREQ=DAILY;INTERVAL=2;COUNT=3", start, start + 30).len(), 3);
        let ics = "BEGIN:VEVENT\nUID:e\nDTSTART;VALUE=DATE:20261214\nRRULE:FREQ=DAILY;COUNT=3\nEXDATE;VALUE=DATE:20261215\nSUMMARY:x\nEND:VEVENT\n";
        let recs = to_records("c", "c.ics", &parse_ics(ics), days_from_civil(2026, 12, 14));
        assert_eq!(recs.len(), 2);
    }

    #[test]
    fn title_form() {
        let t = |s: &str| {
            let p = parse_title(s);
            (p.category, p.person, p.customer, p.task)
        };
        let o = |s: &str| Some(s.to_string());
        assert_eq!(t("[기술지원] 하성훈 / 한국정보인증 / 인증서 교체"), (o("기술지원"), o("하성훈"), o("한국정보인증"), o("인증서 교체")));
        assert_eq!(t("[기술지원(원격)] 김재호 / 한국의약품"), (o("기술지원(원격)"), o("김재호"), o("한국의약품"), None));
        assert_eq!(t("[기술지원] 김광호 / KCB / 정기점검 / 2차"), (o("기술지원"), o("김광호"), o("KCB"), o("정기점검 / 2차")));
        assert_eq!(t("[연차] 박선용"), (o("연차"), o("박선용"), None, None));
        assert_eq!(t("[연차] 김재호 / 연차휴무"), (o("연차"), o("김재호"), None, o("연차휴무")));
        assert_eq!(t("[대체휴무_오후반차] 최은성"), (o("대체휴무_오후반차"), o("최은성"), None, None));
        assert_eq!(t("[교육] 김동민 / VME Simplivity"), (o("교육"), o("김동민"), None, o("VME Simplivity")));
        assert_eq!(t("장혜경_외부일정"), (o("외부일정"), o("장혜경"), None, None));
        assert_eq!(t("주간 장비 점검"), (None, None, None, None));
        assert_eq!(base_category("기술지원(원격)"), "기술지원");
        assert_eq!(base_category("연차_오후반차"), "연차");
    }

    #[test]
    fn single_slash_known_customer() {
        let titles = [
            "[기술지원] 김광호 / KCB / 정기점검",
            "[기술지원] 하성훈 / MG신용정보 / 패치",
            "[기술지원] 하성훈 / MG신용정보 공인전자문서보관소 / 미팅",
        ];
        let known = known_customers(titles);
        let split = |s: &str| {
            let mut p = parse_title(s);
            split_known_customer(&mut p, &known);
            (p.customer, p.task)
        };
        let o = |s: &str| Some(s.to_string());
        assert_eq!(split("[기술지원] 하성훈 / KCB 11월 정기점검 및 DMZ 커널 업데이트"), (o("KCB"), o("11월 정기점검 및 DMZ 커널 업데이트")));
        // 가장 긴 이름
        assert_eq!(split("[기술지원] 하성훈 / MG신용정보 공인전자문서보관소 서버 납품"), (o("MG신용정보 공인전자문서보관소"), o("서버 납품")));
        // 알려진 이름으로 시작하지 않거나, 이름 뒤에 띄어쓰기가 없으면 그대로
        assert_eq!(split("[기술지원] 하성훈 / 롯데카드 점검"), (o("롯데카드 점검"), None));
        assert_eq!(split("[기술지원] 하성훈 / KCBX 점검"), (o("KCBX 점검"), None));
        assert_eq!(split("[기술지원] 하성훈 / KCB"), (o("KCB"), None));
        // 세 칸짜리는 손대지 않음
        assert_eq!(split("[기술지원] 하성훈 / KCB / 점검"), (o("KCB"), o("점검")));
    }
}
