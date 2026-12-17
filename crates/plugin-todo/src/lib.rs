//! 할 일 플러그인.
//!
//! - 저장: 원본(`adapter = "todo"`) 폴더 바로 아래 `할일.md` 체크 목록 (Obsidian Tasks 형식).
//!   vault 루트를 원본으로 두면 Obsidian에서도 보인다. 그때 vault 원본에는 `skip = "할일.md"` 를 넣어
//!   기술 문서로 겹쳐 잡히지 않게 한다.
//!   `- [ ] 내용 📅 2026-12-20 #고객사` , 완료하면 `- [x] 내용 … ✅ 2026-12-15`
//! - 대시보드: 미완료 할 일 카드 (한 줄 추가, 체크로 완료, 마감 지난 것 강조)
//! - 메뉴 `/p/todo`: 할 일 / 완료 / 전체, 고객사로 좁히기, 마감일·고객사 넣어 추가, 완료 취소
//! - 쓰기는 모두 코어의 `SourceWriter`(경로 검사·충돌 확인·백업·임시 파일 교체)를 거친다.

use std::collections::BTreeMap;
use std::path::Path;

use ewm_adapter_ical::{civil_from_days, days_from_civil};
use ewm_core_api::*;

pub struct TodoPlugin;

pub const ID: &str = "todo";
pub const KIND: &str = "todo";
pub const ADAPTER: &str = "todo";
/// 할 일을 적는 파일 (원본 폴더 안)
pub const FILE: &str = "할일.md";
const NEW_FILE_HEAD: &str = "# 할 일\n\nEWM(업무 관리)에서 추가하고 완료한 할 일입니다. Obsidian Tasks 형식이므로 Obsidian에서도 완료 처리할 수 있습니다.\n\n";
const CARD_MAX: usize = 8;

impl Plugin for TodoPlugin {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: ID.into(),
            name: "할 일".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            requires_api: ApiVersion { major: 1, minor: 3 },
        }
    }

    fn register(&self, reg: &mut Registry) {
        reg.add_adapter_factory(Box::new(TodoFactory));
        reg.add_menu(MenuItem { title: "할 일".into(), path: "/p/todo".into(), order: 25, mobile_tab: false });
        reg.add_kind(KindInfo {
            kind: KIND.into(),
            label: "할 일".into(),
            detail_href: "/p/todo?show=all&uid={uid}".into(),
            search_tab: true,
        });
        reg.add_kind(KindInfo {
            kind: LOG_KIND.into(),
            label: "완료 기록".into(),
            detail_href: "/p/todo-log?uid={uid}".into(),
            search_tab: true,
        });
        reg.add_page("todo", Box::new(TodoPage));
        reg.add_page("todo-log", Box::new(LogPage));
        reg.add_action("todo-add", Box::new(TodoAdd));
        reg.add_action("todo-toggle", Box::new(TodoToggle));
        reg.add_dashboard_card(15, Box::new(TodoCard));
    }
}

// ---------------------------------------------------------------------------
// 형식
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Task {
    /// 파일 안 줄 번호 (0부터)
    pub line: usize,
    pub done: bool,
    pub text: String,
    pub due: Option<String>,
    pub done_on: Option<String>,
    pub tags: Vec<String>,
}

impl Task {
    /// 첫 태그를 고객사로 본다 (`#애큐온_저축은행` → "애큐온 저축은행").
    pub fn customer(&self) -> Option<String> {
        self.tags.first().map(|t| t.replace('_', " "))
    }
}

/// `- [ ] ` / `- [x] ` 로 시작하는 줄이면 (완료 여부, 나머지).
fn checkbox(line: &str) -> Option<(bool, &str)> {
    let t = line.trim_start();
    let rest = t.strip_prefix("- ").or_else(|| t.strip_prefix("* "))?;
    let (done, rest) = if let Some(r) = rest.strip_prefix("[ ]") {
        (false, r)
    } else if let Some(r) = rest.strip_prefix("[x]").or_else(|| rest.strip_prefix("[X]")) {
        (true, r)
    } else {
        return None;
    };
    if !(rest.is_empty() || rest.starts_with(' ')) {
        return None;
    }
    Some((done, rest.trim()))
}

pub fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && s.chars().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
        && s[5..7].parse::<u32>().is_ok_and(|m| (1..=12).contains(&m))
        && s[8..10].parse::<u32>().is_ok_and(|d| (1..=31).contains(&d))
}

/// Obsidian Tasks 날짜 표시
const DATE_MARKS: [&str; 6] = ["📅", "✅", "⏳", "🛫", "➕", "❌"];

pub fn parse_task(line_no: usize, line: &str) -> Option<Task> {
    let (done, rest) = checkbox(line)?;
    let mut t = Task { line: line_no, done, ..Default::default() };
    let mut words: Vec<&str> = Vec::new();
    let toks: Vec<&str> = rest.split_whitespace().collect();
    let mut i = 0;
    while i < toks.len() {
        let tok = toks[i];
        // "📅 2026-12-20" 또는 "📅2026-12-20"
        if let Some(mark) = DATE_MARKS.iter().find(|m| tok.starts_with(**m)) {
            let glued = &tok[mark.len()..];
            let (date, skip) = if !glued.is_empty() {
                (glued, 1)
            } else if let Some(n) = toks.get(i + 1) {
                (*n, 2)
            } else {
                ("", 1)
            };
            if is_date(date) {
                match *mark {
                    "📅" => t.due = Some(date.to_string()),
                    "✅" => t.done_on = Some(date.to_string()),
                    _ => {}
                }
                i += skip;
                continue;
            }
        }
        if let Some(tag) = tok.strip_prefix('#') {
            if !tag.is_empty() && !tag.starts_with('#') {
                t.tags.push(tag.to_string());
                i += 1;
                continue;
            }
        }
        words.push(tok);
        i += 1;
    }
    t.text = words.join(" ");
    if t.text.is_empty() && t.tags.is_empty() {
        return None;
    }
    Some(t)
}

pub fn parse_file(content: &str) -> Vec<Task> {
    content.lines().enumerate().filter_map(|(i, l)| parse_task(i, l)).collect()
}

/// 고객사를 태그로: 공백은 `_`, 태그에 못 쓰는 글자는 뺀다.
pub fn customer_tag(c: &str) -> String {
    c.trim()
        .trim_start_matches('#')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("_")
        .chars()
        .filter(|ch| !matches!(ch, '#' | ',' | '.' | '[' | ']' | '(' | ')' | '"' | '\''))
        .collect()
}

/// 새 할 일 한 줄 (줄 끝 없이).
pub fn format_task(text: &str, due: Option<&str>, customer: Option<&str>) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut s = format!("- [ ] {text}");
    if let Some(d) = due.filter(|d| is_date(d)) {
        s.push_str(&format!(" 📅 {d}"));
    }
    if let Some(c) = customer.map(customer_tag).filter(|c| !c.is_empty()) {
        s.push_str(&format!(" #{c}"));
    }
    s
}

/// 줄 내용 확인용 짧은 해시 (그사이 파일이 바뀌어 줄 번호가 밀렸는지 확인).
pub fn line_key(line: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in line.trim().as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:08x}", h as u32)
}

pub fn append_task(content: &str, line: &str) -> String {
    let mut s = if content.is_empty() { NEW_FILE_HEAD.to_string() } else { content.to_string() };
    if !s.ends_with('\n') {
        s.push('\n');
    }
    s.push_str(line);
    s.push('\n');
    s
}

/// `line_no` 줄(내용 해시 `key`)의 완료 상태를 뒤집는다. 줄이 밀렸으면 같은 내용의 줄을 찾는다.
pub fn toggle_task(content: &str, line_no: usize, key: &str, today: &str) -> Result<String, String> {
    toggle_task_detail(content, line_no, key, today).map(|t| t.content)
}

/// 체크 결과: 바뀐 파일 내용과 그 줄의 바뀌기 전·후
pub struct Toggled {
    pub content: String,
    pub before: Task,
    pub after: Task,
}

pub fn toggle_task_detail(content: &str, line_no: usize, key: &str, today: &str) -> Result<Toggled, String> {
    let mut lines: Vec<String> = content.split_inclusive('\n').map(String::from).collect();
    let matches = |l: &str| line_key(l) == key && checkbox(l).is_some();
    let idx = if lines.get(line_no).is_some_and(|l| matches(l)) {
        line_no
    } else {
        let found: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| matches(l)).map(|(i, _)| i).collect();
        match found.as_slice() {
            [i] => *i,
            _ => return Err("그사이 할일.md 가 변경되어 해당 항목을 찾지 못하였습니다. 목록을 새로 고친 후 다시 시도하십시오.".into()),
        }
    };
    let line = &lines[idx];
    let (body, nl) = match line.strip_suffix("\r\n") {
        Some(b) => (b, "\r\n"),
        None => match line.strip_suffix('\n') {
            Some(b) => (b, "\n"),
            None => (line.as_str(), ""),
        },
    };
    let indent_len = body.len() - body.trim_start().len();
    let (indent, rest) = body.split_at(indent_len);
    let (bullet, rest) = rest.split_at(2); // "- " 또는 "* "
    let (done, _) = checkbox(body).ok_or("할 일 항목이 아닙니다")?;
    let rest = &rest[3..]; // "[ ]" / "[x]"
    let new = if done {
        // 완료 취소: ✅ 날짜 지우기
        let toks: Vec<&str> = rest.split(' ').collect();
        let mut out: Vec<&str> = Vec::new();
        let mut i = 0;
        while i < toks.len() {
            if toks[i] == "✅" && toks.get(i + 1).is_some_and(|d| is_date(d)) {
                i += 2;
                continue;
            }
            if toks[i].starts_with("✅") && is_date(&toks[i]["✅".len()..]) {
                i += 1;
                continue;
            }
            out.push(toks[i]);
            i += 1;
        }
        format!("{indent}{bullet}[ ]{}", out.join(" ").trim_end())
    } else {
        format!("{indent}{bullet}[x]{} ✅ {today}", rest.trim_end())
    };
    let before = parse_task(idx, body).ok_or("할 일 항목이 아닙니다")?;
    let after = parse_task(idx, &new).ok_or("할 일 항목이 아닙니다")?;
    lines[idx] = format!("{new}{nl}");
    Ok(Toggled { content: lines.concat(), before, after })
}

// ---------------------------------------------------------------------------
// 완료 기록: 체크한 날짜의 문서 `할일 완료/YYYY-MM-DD.md` 에 한 줄씩
// ---------------------------------------------------------------------------

/// 완료 기록 폴더 (할 일 원본 폴더 안)
pub const LOG_DIR: &str = "완료 기록";
pub const LOG_KIND: &str = "todo-log";

pub fn log_path(date: &str) -> String {
    format!("{LOG_DIR}/{date}.md")
}

/// 완료 기록 한 줄의 앞부분 (완료 시각 제외). 같은 할 일인지 이것으로 본다.
pub fn log_base(t: &Task) -> String {
    let mut s = format!("- [x] {}", t.text);
    if let Some(d) = &t.due {
        s.push_str(&format!(" 📅 {d}"));
    }
    for tag in &t.tags {
        s.push_str(&format!(" #{tag}"));
    }
    s
}

fn log_has(content: &str, base: &str) -> bool {
    content.lines().map(str::trim).any(|l| l == base || l.starts_with(&format!("{base} (완료")))
}

/// 그날 문서에 한 줄 덧붙이기. 문서가 없으면(빈 내용) 머리를 만들고, 이미 있으면 None.
pub fn log_add(content: &str, date: &str, base: &str, hhmm: &str) -> Option<String> {
    if log_has(content, base) {
        return None;
    }
    let mut s = if content.trim().is_empty() {
        format!("---\ndate: {date}\ntags: [할일완료]\n---\n\n# {date} 완료한 일\n\n")
    } else {
        content.to_string()
    };
    if !s.ends_with('\n') {
        s.push('\n');
    }
    s.push_str(&format!("{base} (완료 {hhmm})\n"));
    Some(s)
}

/// 그날 문서에서 그 할 일 줄 지우기 (문서는 남김). 없으면 None.
pub fn log_remove(content: &str, base: &str) -> Option<String> {
    if !log_has(content, base) {
        return None;
    }
    let out: String = content
        .split_inclusive('\n')
        .filter(|l| {
            let t = l.trim();
            !(t == base || t.starts_with(&format!("{base} (완료")))
        })
        .collect();
    Some(out)
}

/// `완료 기록/2026-12-16.md` → "2026-12-16"
fn log_date_of(rel_path: &Path) -> Option<String> {
    let mut c = rel_path.components();
    let dir = c.next()?.as_os_str().to_str()?;
    let file = c.next()?.as_os_str().to_str()?;
    if c.next().is_some() || dir != LOG_DIR {
        return None;
    }
    let date = file.strip_suffix(".md")?;
    is_date(date).then(|| date.to_string())
}

/// 완료 기록 한 줄: (할 일, 완료 시각)
pub fn parse_log_line(line: &str) -> Option<(Task, Option<String>)> {
    let l = line.trim();
    let (head, time) = match l.rsplit_once(" (완료 ") {
        Some((h, t)) if t.ends_with(')') => (h, Some(t.trim_end_matches(')').to_string())),
        _ => (l, None),
    };
    let t = parse_task(0, head)?;
    t.done.then_some((t, time))
}

fn read_log(ctx: &SourceContext, rel_path: &Path, date: &str) -> Result<Vec<Record>, AdapterError> {
    let full = ctx.root.join(rel_path);
    let content = std::fs::read_to_string(&full)?;
    let mtime = std::fs::metadata(&full)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let items: Vec<(Task, Option<String>)> = content.lines().filter_map(parse_log_line).collect();
    let path = format!("{LOG_DIR}/{date}.md");
    let mut tags: Vec<String> = vec!["할일완료".into()];
    for (t, _) in &items {
        for tag in &t.tags {
            if !tags.contains(tag) {
                tags.push(tag.clone());
            }
        }
    }
    let mut f = BTreeMap::new();
    f.insert("날짜".to_string(), date.to_string());
    f.insert("_date".to_string(), date.to_string());
    f.insert("개수".to_string(), items.len().to_string());
    // 화면에서 그날 완료한 일을 다시 보이기 위한 원래 줄들
    let lines: Vec<&str> = content.lines().filter(|l| parse_log_line(l).is_some()).map(str::trim).collect();
    f.insert("_lines".to_string(), lines.join("\u{1f}"));
    let body = items.iter().map(|(t, _)| format!("{} {}", t.text, t.tags.join(" "))).collect::<Vec<_>>().join("\n");
    Ok(vec![Record {
        uid: format!("todo-log:{path}"),
        kind: LOG_KIND.into(),
        title: format!("{date} 완료한 일"),
        body,
        tags,
        fields: f,
        links: Vec::new(),
        source: SourceRef { source_id: ctx.source_id.clone(), path, location: None },
        updated_at: mtime,
    }])
}

/// 완료 기록 보기: 날짜별 목록, `uid` 가 있으면 그날 완료한 일
struct LogPage;

impl PageProvider for LogPage {
    fn render(&self, q: &dyn Query, params: &Params) -> Result<PageView, QueryError> {
        let tabs = |on_log: bool| {
            Block::Chips(vec![
                ("할 일".into(), "/p/todo".into(), !on_log),
                ("완료 기록".into(), "/p/todo-log".into(), on_log),
            ])
        };
        if let Some(uid) = params.get("uid") {
            let Some(rec) = q.get(uid)? else {
                return Ok(PageView { title: "완료 기록".into(), blocks: vec![tabs(true), notice("warning", "해당 날짜의 기록이 없습니다.")] });
            };
            let full: Vec<Item> = log_items(&rec, today_days());
            let mut blocks = vec![tabs(true), Block::Heading(rec.title.clone())];
            if full.is_empty() {
                blocks.push(Block::Text("이 날짜에 완료한 일이 없습니다.".into()));
            } else {
                blocks.push(Block::Items(full));
            }
            blocks.push(Block::Actions(vec![("날짜 목록".into(), "/p/todo-log".into())]));
            return Ok(PageView { title: "완료 기록".into(), blocks });
        }
        let mut list = q.list(&ListFilter { kind: Some(LOG_KIND.into()), ..Default::default() }, ListOrder::Title, 5000)?;
        list.sort_by(|a, b| b.fields.get("날짜").cmp(&a.fields.get("날짜")));
        let items: Vec<Item> = list
            .iter()
            .map(|r| {
                let date = r.fields.get("날짜").cloned().unwrap_or_default();
                let wd = date_days(&date).map(|d| ["월", "화", "수", "목", "금", "토", "일"][(d + 3).rem_euclid(7) as usize]).unwrap_or("");
                Item {
                    title: format!("{date} ({wd})"),
                    subtitle: None,
                    href: Some(format!("/p/todo-log?uid={}", url_encode(&r.uid))),
                    badge: Some(format!("완료 {}개", r.fields.get("개수").cloned().unwrap_or_default())),
                }
            })
            .collect();
        let mut blocks = vec![tabs(true)];
        if items.is_empty() {
            blocks.push(Block::Text("완료 기록이 아직 없습니다. 할 일을 완료 처리하면 해당 날짜로 기록됩니다.".into()));
        } else {
            blocks.push(Block::Items(items));
        }
        blocks.push(Block::Text(format!("완료한 할 일은 할 일 폴더의 '{LOG_DIR}/날짜.md' 문서에 날짜별로 기록됩니다.")));
        Ok(PageView { title: "완료 기록".into(), blocks })
    }
}

/// 그날 문서의 줄(`_lines` 속성)을 화면 목록으로
fn log_items(rec: &Record, today: i64) -> Vec<Item> {
    rec.fields
        .get("_lines")
        .map(|s| s.split('\u{1f}').filter_map(parse_log_line).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .map(|(t, time)| {
            let mut sub = Vec::new();
            if let Some(tm) = time {
                sub.push(format!("완료 {tm}"));
            }
            if let Some(d) = &t.due {
                sub.push(format!("마감 {}", due_label(d, today)));
            }
            if let Some(c) = t.customer() {
                sub.push(c);
            }
            Item {
                title: t.text.clone(),
                subtitle: (!sub.is_empty()).then(|| sub.join(" · ")),
                href: None,
                badge: None,
            }
        })
        .collect()
}

/// 지금 시각 HH:MM (한국 시간)
pub fn now_hhmm() -> String {
    let m = (unix_now() + 9 * 3600).rem_euclid(86_400) / 60;
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// 완료 기록 문서를 읽고 고쳐 쓴다. 그사이 바뀌었으면 한 번 다시 시도.
fn edit_log(w: &dyn SourceWriter, sid: &str, date: &str, f: &dyn Fn(&str) -> Option<String>) -> Result<bool, String> {
    let path = log_path(date);
    for _ in 0..2 {
        let (content, version) = load(w, sid, &path)?;
        let Some(new) = f(&content) else { return Ok(false) };
        match w.write(sid, &path, new.as_bytes(), version.as_ref()) {
            Ok(_) => return Ok(true),
            Err(WriteError::Conflict(_)) | Err(WriteError::AlreadyExists(_)) => continue,
            Err(e) => return Err(write_err(e)),
        }
    }
    Err("완료 기록 문서가 계속 변경되어 기록하지 못하였습니다.".into())
}

/// Obsidian에서 직접 체크한 할 일도 완료 기록에 남긴다 (색인 주기마다 부름).
/// 오늘·어제 완료한 것 중 `seen`(이미 기록했거나 확인한 것)에 없는 것만 덧붙인다.
/// 돌려주는 값: 새로 덧붙인 줄 수
pub fn sync_done_log(w: &dyn SourceWriter, seen: &mut std::collections::BTreeSet<String>, today: i64) -> Result<usize, String> {
    let Some(sid) = todo_source(w) else { return Ok(0) };
    let (content, _) = load(w, &sid, FILE)?;
    let days = [ymd_of(today), ymd_of(today - 1)];
    let mut added = 0;
    for t in parse_file(&content) {
        let Some(date) = t.done_on.clone().filter(|d| t.done && days.contains(d)) else { continue };
        let base = log_base(&t);
        let key = format!("{date}|{base}");
        if seen.contains(&key) {
            continue;
        }
        if edit_log(w, &sid, &date, &|c| log_add(c, &date, &base, &now_hhmm()))? {
            added += 1;
        }
        seen.insert(key);
    }
    // 이틀 지난 기록은 잊는다
    seen.retain(|k| days.iter().any(|d| k.starts_with(&format!("{d}|"))));
    Ok(added)
}

fn ymd_of(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

// ---------------------------------------------------------------------------
// 어댑터 (색인)
// ---------------------------------------------------------------------------

pub struct TodoFactory;

impl AdapterFactory for TodoFactory {
    fn name(&self) -> &str {
        ADAPTER
    }
    fn create(&self) -> Box<dyn Adapter> {
        Box::new(TodoAdapter)
    }
}

pub struct TodoAdapter;

impl Adapter for TodoAdapter {
    fn name(&self) -> &str {
        ADAPTER
    }

    /// 원본 폴더 바로 아래의 할일.md 와 `완료 기록/날짜.md` 만 읽는다 (다른 문서의 체크 상자는 건드리지 않음).
    fn accepts(&self, rel_path: &Path) -> bool {
        rel_path == Path::new(FILE) || log_date_of(rel_path).is_some()
    }

    fn read(&self, ctx: &SourceContext, rel_path: &Path) -> Result<Vec<Record>, AdapterError> {
        if let Some(date) = log_date_of(rel_path) {
            return read_log(ctx, rel_path, &date);
        }
        let full = ctx.root.join(rel_path);
        let content = std::fs::read_to_string(&full)?;
        let mtime = std::fs::metadata(&full)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let path = rel_path.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
        let raw: Vec<&str> = content.lines().collect();
        Ok(parse_file(&content)
            .into_iter()
            .map(|t| {
                let mut f = BTreeMap::new();
                f.insert("상태".to_string(), if t.done { "완료" } else { "할 일" }.to_string());
                if let Some(d) = &t.due {
                    f.insert("마감".to_string(), d.clone());
                    f.insert("_date".to_string(), d.clone());
                }
                if let Some(d) = &t.done_on {
                    f.insert("완료일".to_string(), d.clone());
                }
                if let Some(c) = t.customer() {
                    f.insert("고객사".to_string(), c.clone());
                    f.insert("customer".to_string(), c);
                }
                f.insert("_line".to_string(), t.line.to_string());
                f.insert("_key".to_string(), line_key(raw[t.line]));
                let title = if t.text.is_empty() { t.tags.join(" ") } else { t.text.clone() };
                let body = format!("{}\n{}", title, t.customer().unwrap_or_default());
                Record {
                    uid: format!("todo:{path}:{}", t.line + 1),
                    kind: KIND.into(),
                    title,
                    body,
                    tags: t.tags.clone(),
                    fields: f,
                    links: Vec::new(),
                    source: SourceRef {
                        source_id: ctx.source_id.clone(),
                        path: path.clone(),
                        location: Some(format!("{}행", t.line + 1)),
                    },
                    updated_at: mtime,
                }
            })
            .collect())
    }
}

// ---------------------------------------------------------------------------
// 화면
// ---------------------------------------------------------------------------

fn today_days() -> i64 {
    (unix_now() + 9 * 3600).div_euclid(86_400)
}

/// 오늘 날짜 (YYYY-MM-DD). 한국 시간(UTC+9) 기준.
pub fn today() -> String {
    let (y, m, d) = civil_from_days(today_days());
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn date_days(s: &str) -> Option<i64> {
    if !is_date(s) {
        return None;
    }
    Some(days_from_civil(s[0..4].parse().ok()?, s[5..7].parse().ok()?, s[8..10].parse().ok()?))
}

/// "12/20(금)" 같은 짧은 날짜와 남은 날
pub fn due_label(due: &str, today: i64) -> String {
    let Some(d) = date_days(due) else { return due.to_string() };
    let wd = ["월", "화", "수", "목", "금", "토", "일"][(d + 3).rem_euclid(7) as usize];
    let short = format!("{}/{}({wd})", due[5..7].trim_start_matches('0'), due[8..10].trim_start_matches('0'));
    match d - today {
        0 => format!("{short} 오늘"),
        1 => format!("{short} 내일"),
        n if n < 0 => format!("{short} {}일 지남", -n),
        _ => short,
    }
}

fn rows(q: &dyn Query) -> Result<Vec<RecordSummary>, QueryError> {
    q.list(&ListFilter { kind: Some(KIND.into()), ..Default::default() }, ListOrder::Title, 5000)
}

/// 안 끝난 할 일 (마감 지난 것 → 마감 가까운 것 → 마감 없는 것). 알림에서도 쓴다.
pub fn open_todos(q: &dyn Query) -> Result<Vec<RecordSummary>, QueryError> {
    let mut v: Vec<RecordSummary> = rows(q)?.into_iter().filter(|r| !is_done(r)).collect();
    sort_open(&mut v);
    Ok(v)
}

fn is_done(r: &RecordSummary) -> bool {
    r.fields.get("상태").map(String::as_str) == Some("완료")
}

/// 미완료: 마감 지난 것 → 마감 가까운 것 → 마감 없는 것 (파일 순서)
fn sort_open(v: &mut [RecordSummary]) {
    v.sort_by_key(|r| {
        let due = r.fields.get("마감").and_then(|d| date_days(d)).unwrap_or(i64::MAX);
        let line: usize = r.fields.get("_line").and_then(|l| l.parse().ok()).unwrap_or(0);
        (due, r.source.path.clone(), line)
    });
}

/// 완료: 최근 완료한 것부터
fn sort_done(v: &mut [RecordSummary]) {
    v.sort_by(|a, b| {
        let da = a.fields.get("완료일").cloned().unwrap_or_default();
        let db = b.fields.get("완료일").cloned().unwrap_or_default();
        db.cmp(&da)
    });
}

fn check_item(r: &RecordSummary, today: i64, back: &str) -> CheckItem {
    let due = r.fields.get("마감");
    let done = is_done(r);
    let mut sub = Vec::new();
    if let Some(d) = due {
        sub.push(due_label(d, today));
    }
    if let Some(c) = r.fields.get("고객사") {
        sub.push(c.clone());
    }
    if done {
        if let Some(d) = r.fields.get("완료일") {
            sub.push(format!("완료 {d}"));
        }
    }
    CheckItem {
        title: r.title.clone(),
        subtitle: (!sub.is_empty()).then(|| sub.join(" · ")),
        done,
        alert: !done && due.and_then(|d| date_days(d)).is_some_and(|d| d < today),
        action: "/a/todo-toggle".into(),
        hidden: vec![
            ("path".into(), r.source.path.clone()),
            ("line".into(), r.fields.get("_line").cloned().unwrap_or_default()),
            ("key".into(), r.fields.get("_key").cloned().unwrap_or_default()),
            ("back".into(), back.into()),
        ],
    }
}

struct TodoCard;

impl DashboardCardProvider for TodoCard {
    fn card(&self, q: &dyn Query) -> Result<Card, QueryError> {
        let today = today_days();
        let mut open: Vec<RecordSummary> = rows(q)?.into_iter().filter(|r| !is_done(r)).collect();
        sort_open(&mut open);
        let overdue = open
            .iter()
            .filter(|r| r.fields.get("마감").and_then(|d| date_days(d)).is_some_and(|d| d < today))
            .count();
        let total = open.len();
        let items = open.iter().take(CARD_MAX).map(|r| check_item(r, today, "/")).collect();
        Ok(Card {
            title: if total == 0 { "할 일".into() } else { format!("할 일 · {total}") },
            content: CardContent::Checklist(Checklist {
                add: Some(QuickAdd {
                    action: "/a/todo-add".into(),
                    placeholder: "할 일 추가 (Enter)".into(),
                    hidden: vec![("back".into(), "/".into())],
                }),
                items,
                empty: "남은 할 일이 없습니다.".into(),
            }),
            href: Some("/p/todo".into()),
            tone: (overdue > 0).then(|| "warning".into()),
        })
    }
}

/// 고객사 입력 보기: 일정·장비·장애·할 일에 나온 고객사
fn customer_options(q: &dyn Query) -> Vec<String> {
    let mut set = std::collections::BTreeSet::new();
    for kind in ["schedule", "device", "incident", KIND] {
        if let Ok(list) = q.list(&ListFilter { kind: Some(kind.into()), ..Default::default() }, ListOrder::Title, 5000) {
            for r in list {
                if let Some(c) = r.fields.get("고객사") {
                    if !c.trim().is_empty() {
                        set.insert(c.trim().to_string());
                    }
                }
            }
        }
    }
    set.into_iter().collect()
}

fn add_form(q: &dyn Query, values: &Params, back: &str) -> Form {
    let v = |k: &str| values.get(k).cloned().unwrap_or_default();
    Form {
        action: "/a/todo-add".into(),
        fields: vec![
            FormField::new("text", "할 일", FieldKind::Text).value(v("text")).required().placeholder("예: KCB 정기점검 보고서 보내기"),
            FormField::new("due", "마감일", FieldKind::Date).value(v("due")),
            FormField::new("customer", "고객사", FieldKind::Suggest(customer_options(q)))
                .value(v("customer"))
                .help("선택하거나 직접 입력하십시오. #태그로 저장되어 검색에서 고객사로 찾을 수 있습니다."),
            FormField::new("back", "", FieldKind::Hidden).value(back),
        ],
        submit: "추가".into(),
        cancel: None,
    }
}

struct TodoPage;

impl PageProvider for TodoPage {
    fn render(&self, q: &dyn Query, params: &Params) -> Result<PageView, QueryError> {
        let today = today_days();
        let show = params.get("show").map(String::as_str).unwrap_or("open");
        let customer = params.get("customer").cloned().unwrap_or_default();
        let all = rows(q)?;
        let mut blocks = vec![
            Block::Chips(vec![("할 일".into(), "/p/todo".into(), true), ("완료 기록".into(), "/p/todo-log".into(), false)]),
            Block::Form(add_form(q, &Params::new(), "/p/todo")),
        ];

        let n_open = all.iter().filter(|r| !is_done(r)).count();
        let n_done = all.len() - n_open;
        let cust = if customer.is_empty() { String::new() } else { format!("&customer={}", url_encode(&customer)) };
        blocks.push(Block::Chips(vec![
            (format!("할 일 {n_open}"), format!("/p/todo?show=open{cust}"), show == "open"),
            (format!("완료 {n_done}"), format!("/p/todo?show=done{cust}"), show == "done"),
            (format!("전체 {}", all.len()), format!("/p/todo?show=all{cust}"), show == "all"),
        ]));

        let mut customers: BTreeMap<String, usize> = BTreeMap::new();
        for r in &all {
            if let Some(c) = r.fields.get("고객사") {
                *customers.entry(c.clone()).or_default() += 1;
            }
        }
        if !customers.is_empty() {
            let mut chips = vec![("전체".to_string(), format!("/p/todo?show={show}"), customer.is_empty())];
            for (c, n) in &customers {
                chips.push((format!("{c} {n}"), format!("/p/todo?show={show}&customer={}", url_encode(c)), *c == customer));
            }
            blocks.push(Block::Heading("고객사".into()));
            blocks.push(Block::Chips(chips));
        }

        let keep = |r: &RecordSummary| customer.is_empty() || r.fields.get("고객사") == Some(&customer);
        let mut open: Vec<RecordSummary> = all.iter().filter(|r| !is_done(r) && keep(r)).cloned().collect();
        let mut done: Vec<RecordSummary> = all.iter().filter(|r| is_done(r) && keep(r)).cloned().collect();
        sort_open(&mut open);
        sort_done(&mut done);
        let back = format!("/p/todo?show={show}{cust}");
        let list = |v: &[RecordSummary], empty: &str| {
            Block::Checklist(Checklist {
                add: None,
                items: v.iter().map(|r| check_item(r, today, &back)).collect(),
                empty: empty.into(),
            })
        };
        if show != "done" {
            if show == "all" {
                blocks.push(Block::Heading(format!("할 일 {}", open.len())));
            }
            blocks.push(list(&open, "남은 할 일이 없습니다."));
        }
        if show != "open" {
            if show == "all" {
                blocks.push(Block::Heading(format!("완료 {}", done.len())));
            }
            blocks.push(list(&done, "완료한 할 일이 없습니다."));
        }
        blocks.push(Block::Text(format!(
            "할 일은 원본 폴더의 {FILE} 에 Obsidian Tasks 형식(- [ ] 내용 📅 날짜 #고객사)으로 저장됩니다. 체크하면 완료 처리되며, 완료 목록에서 다시 누르면 완료가 취소됩니다."
        )));
        Ok(PageView { title: "할 일".into(), blocks })
    }
}

// ---------------------------------------------------------------------------
// 쓰기
// ---------------------------------------------------------------------------

fn todo_source(w: &dyn SourceWriter) -> Option<String> {
    w.sources().into_iter().find(|s| s.adapter == ADAPTER).map(|s| s.id)
}

/// 저장 뒤 돌아갈 주소 (이 서버 안의 경로만)
fn safe_back(b: Option<&String>) -> String {
    match b {
        Some(b) if b.starts_with('/') && !b.starts_with("//") && !b.contains('\\') && !b.contains("://") => b.clone(),
        _ => "/".into(),
    }
}

fn notice(tone: &str, text: impl Into<String>) -> Block {
    Block::Notice { tone: tone.into(), text: text.into() }
}

fn no_source_page() -> PageView {
    PageView {
        title: "할 일".into(),
        blocks: vec![notice(
            "critical",
            "설정 파일에 할 일 원본이 없습니다. config.toml 에 [[sources]] id = \"todo\", adapter = \"todo\", path = \"~/ewm/data/todo\" 를 추가하십시오.",
        )],
    }
}

fn write_err(e: WriteError) -> String {
    match e {
        WriteError::Conflict(_) => "그사이 다른 곳에서 할일.md 가 변경되었습니다. 다시 시도하십시오.".into(),
        WriteError::Locked(_) => "다른 곳에서 할일.md 를 사용 중입니다.".into(),
        e => e.to_string(),
    }
}

/// 파일 읽기 (없으면 빈 내용, 버전 None)
fn load(w: &dyn SourceWriter, sid: &str, path: &str) -> Result<(String, Option<FileVersion>), String> {
    match w.read(sid, path) {
        Ok((bytes, v)) => Ok((String::from_utf8_lossy(&bytes).into_owned(), Some(v))),
        Err(WriteError::NotFound(_)) => Ok((String::new(), None)),
        Err(e) => Err(write_err(e)),
    }
}

struct TodoAdd;

impl TodoAdd {
    fn page(ctx: &ActionCtx, form: &Params, msg: Option<Block>) -> PageView {
        let back = safe_back(form.get("back"));
        let mut blocks = Vec::new();
        blocks.extend(msg);
        let mut f = add_form(ctx.query, form, &back);
        f.cancel = Some(back);
        blocks.push(Block::Form(f));
        PageView { title: "할 일 추가".into(), blocks }
    }
}

impl ActionProvider for TodoAdd {
    fn render(&self, ctx: &ActionCtx, params: &Params) -> Result<PageView, QueryError> {
        if todo_source(ctx.writer).is_none() {
            return Ok(no_source_page());
        }
        Ok(Self::page(ctx, params, None))
    }

    fn submit(&self, ctx: &ActionCtx, form: &Params) -> Result<ActionResult, QueryError> {
        let Some(sid) = todo_source(ctx.writer) else { return Ok(ActionResult::Page(no_source_page())) };
        let text = form.get("text").map(|t| t.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
        // 줄 앞에 체크 상자 표시를 직접 쓴 경우 떼어 낸다
        let text = text.trim_start_matches("- [ ]").trim_start_matches("- [x]").trim().to_string();
        if text.is_empty() {
            return Ok(ActionResult::Page(Self::page(ctx, form, Some(notice("warning", "할 일을 입력하십시오.")))));
        }
        if text.chars().count() > 300 {
            return Ok(ActionResult::Page(Self::page(ctx, form, Some(notice("warning", "300자 이내로 입력하십시오.")))));
        }
        let due = form.get("due").map(|d| d.trim()).filter(|d| !d.is_empty());
        if due.is_some_and(|d| !is_date(d)) {
            return Ok(ActionResult::Page(Self::page(ctx, form, Some(notice("warning", "마감일은 YYYY-MM-DD 형식으로 입력하십시오.")))));
        }
        let customer = form.get("customer").map(|c| c.trim()).filter(|c| !c.is_empty());
        let line = format_task(&text, due, customer);
        let (content, version) = match load(ctx.writer, &sid, FILE) {
            Ok(x) => x,
            Err(e) => return Ok(ActionResult::Page(Self::page(ctx, form, Some(notice("critical", e))))),
        };
        let new = append_task(&content, &line);
        match ctx.writer.write(&sid, FILE, new.as_bytes(), version.as_ref()) {
            Ok(_) => Ok(ActionResult::Saved { redirect: safe_back(form.get("back")) }),
            Err(e) => Ok(ActionResult::Page(Self::page(ctx, form, Some(notice("critical", write_err(e)))))),
        }
    }
}

struct TodoToggle;

impl ActionProvider for TodoToggle {
    fn render(&self, _ctx: &ActionCtx, _params: &Params) -> Result<PageView, QueryError> {
        Ok(PageView {
            title: "할 일".into(),
            blocks: vec![
                notice("warning", "완료 처리는 할 일 목록에서 하십시오."),
                Block::Actions(vec![("할 일 목록".into(), "/p/todo".into())]),
            ],
        })
    }

    fn submit(&self, ctx: &ActionCtx, form: &Params) -> Result<ActionResult, QueryError> {
        let Some(sid) = todo_source(ctx.writer) else { return Ok(ActionResult::Page(no_source_page())) };
        let back = safe_back(form.get("back"));
        let fail = |msg: String| {
            Ok(ActionResult::Page(PageView {
                title: "할 일".into(),
                blocks: vec![notice("critical", msg), Block::Actions(vec![("돌아가기".into(), back.clone())])],
            }))
        };
        let path = form.get("path").cloned().unwrap_or_default();
        let line: usize = match form.get("line").and_then(|l| l.parse().ok()) {
            Some(l) => l,
            None => return fail("대상 할 일을 확인할 수 없습니다.".into()),
        };
        let key = form.get("key").cloned().unwrap_or_default();
        let (content, version) = match load(ctx.writer, &sid, &path) {
            Ok((c, Some(v))) => (c, v),
            Ok((_, None)) => return fail("할일.md 파일이 없습니다.".into()),
            Err(e) => return fail(e),
        };
        let today = today();
        let t = match toggle_task_detail(&content, line, &key, &today) {
            Ok(n) => n,
            Err(e) => return fail(e),
        };
        if let Err(e) = ctx.writer.write(&sid, &path, t.content.as_bytes(), Some(&version)) {
            return fail(write_err(e));
        }
        // 완료 기록: 체크하면 오늘 문서에 덧붙이고, 완료 취소면 그 완료 날짜 문서에서 지운다.
        let r = if t.after.done {
            let base = log_base(&t.after);
            edit_log(ctx.writer, &sid, &today, &|c| log_add(c, &today, &base, &now_hhmm()))
        } else {
            let base = log_base(&Task { done: true, ..t.before.clone() });
            let date = t.before.done_on.clone().unwrap_or(today.clone());
            edit_log(ctx.writer, &sid, &date, &|c| log_remove(c, &base))
        };
        match r {
            Ok(_) => Ok(ActionResult::Saved { redirect: back }),
            Err(e) => fail(format!("할 일은 저장하였으나 완료 기록 문서를 작성하지 못하였습니다: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_tasks() {
        let t = parse_task(3, "- [ ] KCB 보고서 보내기 📅 2026-12-20 #KCB").unwrap();
        assert_eq!((t.line, t.done, t.text.as_str()), (3, false, "KCB 보고서 보내기"));
        assert_eq!(t.due.as_deref(), Some("2026-12-20"));
        assert_eq!(t.customer().as_deref(), Some("KCB"));
        let t = parse_task(0, "  * [x] 패치 📅2026-12-01 ✅ 2026-12-02 #애큐온_저축은행").unwrap();
        assert!(t.done);
        assert_eq!(t.text, "패치");
        assert_eq!(t.done_on.as_deref(), Some("2026-12-02"));
        assert_eq!(t.customer().as_deref(), Some("애큐온 저축은행"));
        assert!(parse_task(0, "- 그냥 목록").is_none());
        assert!(parse_task(0, "- [ ]").is_none());
        assert!(parse_task(0, "- [ ]붙음").is_none());
        // 날짜가 아니면 글자로 둔다
        assert_eq!(parse_task(0, "- [ ] 📅 내일").unwrap().text, "📅 내일");
        assert!(is_date("2026-12-31") && !is_date("2026-13-01") && !is_date("2026-1-01"));
        assert!(TodoAdapter.accepts(Path::new("할일.md")));
        assert!(!TodoAdapter.accepts(Path::new("기술 문서/a.md")) && !TodoAdapter.accepts(Path::new("x/할일.md")));
    }

    #[test]
    fn format_and_append() {
        assert_eq!(format_task("  보고서   보내기 ", Some("2026-12-20"), Some("애큐온 저축은행")), "- [ ] 보고서 보내기 📅 2026-12-20 #애큐온_저축은행");
        assert_eq!(format_task("x", Some("12/20"), None), "- [ ] x");
        let c = append_task("", "- [ ] a");
        assert!(c.starts_with("# 할 일\n") && c.ends_with("- [ ] a\n"));
        assert_eq!(append_task("# t\n- [ ] a", "- [ ] b"), "# t\n- [ ] a\n- [ ] b\n");
    }

    #[test]
    fn toggle_done_and_back() {
        let c = "# 할 일\n- [ ] a 📅 2026-12-20 #KCB\n- [ ] b\n";
        let key = line_key("- [ ] b");
        let done = toggle_task(c, 2, &key, "2026-12-15").unwrap();
        assert_eq!(done, "# 할 일\n- [ ] a 📅 2026-12-20 #KCB\n- [x] b ✅ 2026-12-15\n");
        let key2 = line_key("- [x] b ✅ 2026-12-15");
        let undone = toggle_task(&done, 2, &key2, "2026-12-16").unwrap();
        assert_eq!(undone, c);
        // 줄이 밀려도 같은 내용이면 찾는다
        let shifted = format!("새 줄\n{c}");
        let r = toggle_task(&shifted, 2, &key, "2026-12-15").unwrap();
        assert!(r.contains("- [x] b ✅ 2026-12-15"));
        // 내용이 바뀌었으면 거절
        assert!(toggle_task("- [ ] c\n", 0, &key, "2026-12-15").is_err());
        // CRLF 유지
        let crlf = "- [ ] a\r\n- [ ] b\r\n";
        assert_eq!(toggle_task(crlf, 0, &line_key("- [ ] a"), "2026-12-15").unwrap(), "- [x] a ✅ 2026-12-15\r\n- [ ] b\r\n");
    }

    #[test]
    fn done_log_doc() {
        let t = parse_task(0, "- [x] 패치 📅 2026-12-20 #KCB ✅ 2026-12-16").unwrap();
        let base = log_base(&t);
        assert_eq!(base, "- [x] 패치 📅 2026-12-20 #KCB");
        let doc = log_add("", "2026-12-16", &base, "10:05").unwrap();
        assert_eq!(doc, "---\ndate: 2026-12-16\ntags: [할일완료]\n---\n\n# 2026-12-16 완료한 일\n\n- [x] 패치 📅 2026-12-20 #KCB (완료 10:05)\n");
        // 같은 할 일은 두 번 넣지 않고, 다른 할 일은 덧붙인다
        assert!(log_add(&doc, "2026-12-16", &base, "11:00").is_none());
        let doc2 = log_add(&doc, "2026-12-16", "- [x] 견적", "11:00").unwrap();
        assert!(doc2.ends_with("(완료 10:05)\n- [x] 견적 (완료 11:00)\n"));
        // 완료 취소: 그 줄만 지우고 문서는 남김
        let back = log_remove(&doc2, &base).unwrap();
        assert!(back.contains("# 2026-12-16 완료한 일") && !back.contains("패치") && back.contains("견적"));
        assert!(log_remove(&back, &base).is_none());
        assert_eq!(log_path("2026-12-16"), "완료 기록/2026-12-16.md");
        assert_eq!(log_date_of(Path::new("완료 기록/2026-12-16.md")).as_deref(), Some("2026-12-16"));
        assert!(log_date_of(Path::new("완료 기록/메모.md")).is_none() && log_date_of(Path::new("x/완료 기록/2026-12-16.md")).is_none());
        let (t, time) = parse_log_line("- [x] 패치 📅 2026-12-20 #KCB (완료 10:05)").unwrap();
        assert_eq!((t.text.as_str(), t.due.as_deref(), time.as_deref()), ("패치", Some("2026-12-20"), Some("10:05")));
        assert!(parse_log_line("# 제목").is_none());
    }

    #[test]
    fn toggle_detail_reports_before_after() {
        let c = "- [ ] a #K\n";
        let t = toggle_task_detail(c, 0, &line_key("- [ ] a #K"), "2026-12-16").unwrap();
        assert!(!t.before.done && t.after.done && t.after.done_on.as_deref() == Some("2026-12-16"));
        assert_eq!(log_base(&t.after), "- [x] a #K");
    }

    #[test]
    fn back_is_local_only() {
        assert_eq!(safe_back(Some(&"/p/todo?show=done".to_string())), "/p/todo?show=done");
        for b in ["//evil.com", "https://evil.com", "javascript:x", "/\\evil"] {
            assert_eq!(safe_back(Some(&b.to_string())), "/");
        }
    }

    #[test]
    fn due_labels() {
        let today = days_from_civil(2026, 12, 15); // 화요일
        assert_eq!(due_label("2026-12-15", today), "12/15(화) 오늘");
        assert_eq!(due_label("2026-12-16", today), "12/16(수) 내일");
        assert_eq!(due_label("2026-12-13", today), "12/13(일) 2일 지남");
        assert_eq!(due_label("2026-12-25", today), "12/25(금)");
    }
}
