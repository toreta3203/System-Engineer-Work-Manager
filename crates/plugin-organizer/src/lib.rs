//! OneDrive 정리 플러그인.
//!
//! 메뉴 "OneDrive 정리" (`/p/org?tab=…`)
//! - 현황, 승인 대기, 검토함, 전체 미리보기, 이력, 로그(OneDrive 98_Logs 의 Markdown), 규칙, 설정
//!
//! 입력 화면 (`/a/org-…`)
//! - preview, approve, review, ignore, recover, settings
//! - customer, tech, techopts, doctypes, protected, advanced (규칙 편집: 확인 → 저장)
//!
//! 화면을 여는 것(GET)은 OneDrive 를 바꾸지 않는다. 옮기기·폴더 만들기·규칙 저장은 모두 POST 이다.

use std::collections::BTreeMap;
use std::sync::Arc;

use ewm_core_api::*;
use ewm_organizer::Rules;
use ewm_organizer::classify::normalize;
use ewm_organizer::config::{KeywordRule, Layout, RulesFile};
use ewm_organizer::plan::{Action, MoveLine, Plan};
use ewm_organizer::service::{Mode, RunRecord, Service, Settings, unix_now};

pub const ID: &str = "organizer";
const PAGE: &str = "/p/org";

pub struct OrganizerPlugin {
    svc: Option<Arc<Service>>,
}

impl OrganizerPlugin {
    /// `svc` 가 없으면 설정 안내만 보여준다.
    pub fn new(svc: Option<Arc<Service>>) -> Self {
        Self { svc }
    }
}

impl Plugin for OrganizerPlugin {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: ID.into(),
            name: "OneDrive 정리".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            requires_api: ApiVersion { major: 1, minor: 2 },
        }
    }

    fn register(&self, reg: &mut Registry) {
        reg.add_menu(MenuItem { title: "OneDrive 정리".into(), path: PAGE.into(), order: 70, mobile_tab: false });
        reg.add_page("org", Box::new(OrgPage { svc: self.svc.clone() }));
        if let Some(svc) = &self.svc {
            reg.add_dashboard_card(25, Box::new(OrgCard { svc: svc.clone() }));
            for kind in [
                "preview", "approve", "review", "ignore", "recover", "settings", "customer", "tech", "techopts",
                "doctypes", "protected", "advanced",
            ] {
                reg.add_action(format!("org-{kind}"), Box::new(OrgAction { svc: svc.clone(), kind }));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 공통

fn q(e: impl std::fmt::Display) -> QueryError {
    QueryError(format!("{e:#}"))
}

fn notice(tone: &str, text: impl Into<String>) -> Block {
    Block::Notice { tone: tone.into(), text: text.into() }
}

fn item(title: impl Into<String>, subtitle: Option<String>, href: Option<String>, badge: Option<&str>) -> Item {
    Item { title: title.into(), subtitle, href, badge: badge.map(String::from) }
}

fn ago(ts: i64) -> String {
    if ts <= 0 { "없음".into() } else { relative_time(ts, unix_now()) }
}

fn until(ts: i64) -> String {
    let d = ts - unix_now();
    match d {
        i64::MIN..=59 => "곧".into(),
        60..=3599 => format!("{}분 후", d / 60),
        3600..=86_399 => format!("{}시간 {}분 후", d / 3600, d % 3600 / 60),
        _ => format!("{}일 후", d / 86_400),
    }
}

fn file_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

fn tab_href(tab: &str) -> String {
    format!("{PAGE}?tab={tab}")
}

fn with_msg(href: &str, msg: &str) -> String {
    let sep = if href.contains('?') { '&' } else { '?' };
    format!("{href}{sep}msg={}", url_encode(msg))
}

const TABS: &[(&str, &str)] = &[
    ("status", "현황"),
    ("approve", "승인 대기"),
    ("review", "검토함"),
    ("preview", "전체 미리보기"),
    ("history", "이력"),
    ("log", "로그"),
    ("rules", "규칙"),
    ("settings", "설정"),
];

/// 탭 줄. 처리할 항목이 있는 탭(승인 대기·검토함)은 이름 옆에 개수를 붙인다 (0이면 숨김).
fn nav(svc: &Service, current: &str) -> Block {
    let (moves, review, _) = svc.latest_plan().map(|p| p.plan.count()).unwrap_or_default();
    Block::Chips(
        TABS.iter()
            .map(|(k, l)| {
                let n = match *k {
                    "approve" => moves,
                    "review" => review,
                    _ => 0,
                };
                let label = if n > 0 { format!("{l} {n}") } else { l.to_string() };
                (label, tab_href(k), *k == current)
            })
            .collect(),
    )
}

fn hidden(name: &str, value: impl Into<String>) -> FormField {
    FormField::new(name, "", FieldKind::Hidden).value(value)
}

/// 버튼 하나짜리 POST 양식.
fn button(action: &str, label: &str, fields: Vec<FormField>) -> Block {
    Block::Form(Form { action: format!("/a/{action}"), fields, submit: label.into(), cancel: None })
}

fn parse_list(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in s.split(['\n', ',']).map(str::trim).filter(|w| !w.is_empty()) {
        if !out.iter().any(|o| normalize(o) == normalize(w)) {
            out.push(w.to_string());
        }
    }
    out
}

fn mode_options() -> Vec<(String, String)> {
    [Mode::Manual, Mode::Mixed, Mode::Auto].iter().map(|m| (m.key().into(), m.label().into())).collect()
}

fn trigger_label(t: &str) -> &'static str {
    match t {
        "schedule" => "주기 실행",
        "approve" => "승인 이동",
        "review" => "검토함 이동",
        "recover" => "복구",
        "delete" => "삭제(휴지통)",
        _ => "실행",
    }
}

fn run_summary(r: &RunRecord) -> String {
    let mut parts = vec![];
    if !r.report.moved.is_empty() {
        let label = if r.trigger == "delete" { "삭제" } else { "이동" };
        parts.push(format!("{label} {}건", r.report.moved.len()));
    }
    if !r.report.changed.is_empty() {
        parts.push(format!("바뀌어 보류 {}건", r.report.changed.len()));
    }
    if !r.report.failed.is_empty() {
        parts.push(format!("실패 {}건", r.report.failed.len()));
    }
    if !r.recover.recovered.is_empty() {
        parts.push(format!("복구 {}건", r.recover.recovered.len()));
    }
    if parts.is_empty() {
        if r.trigger == "schedule" {
            parts.push(format!("미리보기: 이동 예정 {} · 검토 {}", r.planned.0, r.planned.1));
        } else {
            parts.push("옮긴 항목 없음".into());
        }
    }
    parts.join(" · ")
}

// ---------------------------------------------------------------------------
// 대시보드 카드

struct OrgCard {
    svc: Arc<Service>,
}

impl DashboardCardProvider for OrgCard {
    fn card(&self, _q: &dyn Query) -> Result<Card, QueryError> {
        let pending = self.svc.pending_count();
        let plan = self.svc.latest_plan();
        let (moves, review, _) = plan.as_ref().map(|p| p.plan.count()).unwrap_or_default();
        let last_failed = self.svc.runs(1).first().is_some_and(|r| !r.ok());
        let label = if pending > 0 {
            format!("중단된 이동 {pending}건 · 복구 필요")
        } else {
            format!("승인 대기 · 검토 {review}")
        };
        Ok(Card {
            title: "OneDrive 정리".into(),
            content: CardContent::Stat { value: moves.to_string(), label },
            href: Some(if pending > 0 || moves == 0 { PAGE.into() } else { tab_href("approve") }),
            tone: if pending > 0 || last_failed {
                Some("critical".into())
            } else if review > 0 {
                Some("warning".into())
            } else {
                None
            },
        })
    }
}

// ---------------------------------------------------------------------------
// 화면

struct OrgPage {
    svc: Option<Arc<Service>>,
}

impl PageProvider for OrgPage {
    fn render(&self, _q: &dyn Query, params: &Params) -> Result<PageView, QueryError> {
        let Some(svc) = &self.svc else {
            return Ok(PageView {
                title: "OneDrive 정리".into(),
                blocks: vec![
                    notice("warning", "OneDrive 정리가 아직 설정되지 않았습니다."),
                    Block::Text("config.toml 에 아래 항목을 추가한 후 서버를 다시 시작하십시오.".into()),
                    Block::Markdown(
                        "```toml\n[organizer]\nroot = \"~/Library/CloudStorage/OneDrive-회사이름\"\n# rules = \"…/Powershell/OneDrive_Organizer_Rules.json\"  (기본값)\n```".into(),
                    ),
                ],
            });
        };
        let tab = params.get("tab").map(String::as_str).unwrap_or("status");
        let mut blocks = vec![nav(svc, tab)];
        if let Some(m) = params.get("msg").filter(|m| !m.is_empty()) {
            blocks.push(notice("ok", m.clone()));
        }
        let title = TABS.iter().find(|(k, _)| *k == tab).map(|(_, l)| *l).unwrap_or("실행 기록");
        match tab {
            "approve" => approve_tab(svc, &mut blocks),
            "review" => review_tab(svc, &mut blocks),
            "preview" => preview_tab(svc, &mut blocks),
            "history" => history_tab(svc, &mut blocks),
            "log" => log_tab(svc, params.get("month").map(String::as_str), &mut blocks),
            "run" => run_tab(svc, params.get("id").map(String::as_str).unwrap_or(""), &mut blocks),
            "rules" => rules_tab(svc, &mut blocks),
            "settings" => blocks.push(Block::Form(settings_form(&svc.settings()))),
            _ => status_tab(svc, &mut blocks),
        }
        Ok(PageView { title: format!("OneDrive 정리 · {title}"), blocks })
    }
}

fn status_tab(svc: &Service, b: &mut Vec<Block>) {
    let cfg = svc.config();
    let pending = svc.pending_count();
    if pending > 0 {
        b.push(notice(
            "critical",
            format!("중단된 이동이 {pending}건 있습니다. 복구를 먼저 실행해야 다음 이동이 진행됩니다."),
        ));
        b.push(button("org-recover", "지금 복구", vec![]));
    }
    if let Err(e) = svc.root() {
        b.push(notice("critical", format!("{e:#}")));
    }
    let rules = svc.load_rules_doc();
    match &rules {
        Err(e) => b.push(notice("critical", format!("규칙 파일을 읽을 수 없습니다: {e:#}"))),
        Ok(doc) => {
            if let Err(e) = Rules::from_file(&doc.file) {
                b.push(notice("critical", format!("규칙 파일 내용 오류: {e:#}")));
            }
        }
    }
    let s = svc.settings();
    let plan = svc.latest_plan();
    let (moves, review, skip) = plan.as_ref().map(|p| p.plan.count()).unwrap_or_default();
    let schedule = if s.schedule_enabled {
        let next = svc.next_scheduled().map(until).unwrap_or_default();
        format!("{}분마다 · 다음 실행 {next}", s.interval_minutes)
    } else {
        "꺼짐 (직접 미리보기·승인)".into()
    };
    b.push(Block::Properties(vec![
        ("승인 방식".into(), s.mode.label().into()),
        ("주기 실행".into(), schedule),
        ("대기 시간".into(), format!("마지막 수정 후 {}시간", s.min_age_hours)),
        ("정리 범위".into(), if s.include_root { "Inbox + OneDrive 최상위".into() } else { "Inbox".into() }),
        ("마지막 미리보기".into(), plan.as_ref().map(|p| ago(p.created_at)).unwrap_or_else(|| "없음".into())),
        ("미리보기 결과".into(), format!("이동 예정 {moves} · 검토 {review} · 보류 {skip}")),
        ("OneDrive".into(), cfg.root.display().to_string()),
        (
            "규칙 파일".into(),
            match &rules {
                Ok(d) => format!("{} (수정 {})", cfg.rules_path.display(), ago(d.modified)),
                Err(_) => cfg.rules_path.display().to_string(),
            },
        ),
    ]));
    b.push(button("org-preview", "미리보기 새로 만들기", vec![]));
    b.push(Block::Text(
        "미리보기는 OneDrive 를 바꾸지 않습니다. 파일 상태를 기록해 두었다가, 승인할 때 그 사이 바뀐 파일은 옮기지 않습니다.".into(),
    ));
    if let Some(r) = svc.runs(1).first() {
        b.push(Block::Heading("최근 실행".into()));
        b.push(Block::Items(vec![run_item(r)]));
    }
}

fn run_item(r: &RunRecord) -> Item {
    item(
        format!("{} · {}", trigger_label(&r.trigger), run_summary(r)),
        Some(format!("{} · {}", ago(r.started_at), Mode::from_key(&r.mode).map(Mode::label).unwrap_or(""))),
        Some(format!("{PAGE}?tab=run&id={}", r.id)),
        Some(if r.ok() { "완료" } else { "오류" }),
    )
}

fn no_plan(b: &mut Vec<Block>) {
    b.push(notice("warning", "아직 미리보기가 없습니다."));
    b.push(button("org-preview", "미리보기 만들기", vec![]));
}

fn approve_tab(svc: &Service, b: &mut Vec<Block>) {
    let Some(saved) = svc.latest_plan() else { return no_plan(b) };
    let moves: Vec<_> = saved
        .plan
        .entries
        .iter()
        .filter_map(|e| match &e.action {
            Action::Move { destination, reason, stamp, .. } => Some((e, destination, reason, stamp.directory)),
            _ => None,
        })
        .collect();
    b.push(Block::Text(format!(
        "미리보기 {} 기준 · 승인 방식: {}",
        ago(saved.created_at),
        svc.settings().mode.label()
    )));
    if moves.is_empty() {
        b.push(notice("ok", "승인을 기다리는 항목이 없습니다."));
        b.push(button("org-preview", "미리보기 새로 만들기", vec![]));
        return;
    }
    let mut fields = vec![hidden("plan", &saved.id)];
    for (i, (e, dest, reason, dir)) in moves.iter().enumerate() {
        fields.push(
            FormField::new(
                &format!("pick_{i}"),
                &format!("{}{}", if *dir { "📁 " } else { "" }, e.source.display()),
                FieldKind::Checkbox,
            )
            .help(format!("→ {} · {reason}", dest.display())),
        );
    }
    b.push(Block::Form(Form { action: "/a/org-approve".into(), fields, submit: "고른 항목 옮기기".into(), cancel: None }));
    b.push(button(
        "org-approve",
        &format!("{}건 모두 옮기기", moves.len()),
        vec![hidden("plan", &saved.id), hidden("all", "1")],
    ));
    b.push(Block::Heading("옮기지 않을 항목".into()));
    b.push(Block::Items(
        moves
            .iter()
            .map(|(e, ..)| {
                let src = e.source.display().to_string();
                item(
                    format!("{} 그대로 두기", file_name(&src)),
                    None,
                    Some(format!("/a/org-ignore?src={}&on=1", url_encode(&src))),
                    None,
                )
            })
            .collect(),
    ));
}

fn review_tab(svc: &Service, b: &mut Vec<Block>) {
    let Some(saved) = svc.latest_plan() else { return no_plan(b) };
    let items: Vec<Item> = saved
        .plan
        .entries
        .iter()
        .filter_map(|e| match &e.action {
            Action::Review { reason, hint } => {
                let src = e.source.display().to_string();
                Some(item(
                    src.clone(),
                    Some(reason.clone()),
                    Some(format!("/a/org-review?src={}", url_encode(&src))),
                    hint.as_ref().map(|_| "고객사 후보"),
                ))
            }
            _ => None,
        })
        .collect();
    b.push(Block::Text(format!(
        "규칙으로 정할 수 없는 항목입니다. 옮길 폴더를 고르거나 그대로 둘 수 있습니다. (미리보기 {} 기준)",
        ago(saved.created_at)
    )));
    if items.is_empty() {
        b.push(notice("ok", "검토할 항목이 없습니다."));
    } else {
        b.push(Block::Items(items));
    }
    let ignored = svc.ignored();
    if !ignored.is_empty() {
        b.push(Block::Heading(format!("그대로 두기로 한 항목 ({})", ignored.len())));
        b.push(Block::Items(
            ignored
                .iter()
                .map(|s| {
                    item(s.clone(), Some("눌러서 되돌리기".into()), Some(format!("/a/org-ignore?src={}&on=0", url_encode(s))), None)
                })
                .collect(),
        ));
    }
}

fn preview_tab(svc: &Service, b: &mut Vec<Block>) {
    let Some(saved) = svc.latest_plan() else { return no_plan(b) };
    let (m, r, s) = saved.plan.count();
    b.push(Block::Text(format!("미리보기 {} · 이동 예정 {m} · 검토 {r} · 보류 {s}", ago(saved.created_at))));
    plan_items(&saved.plan, b);
    b.push(button("org-preview", "미리보기 새로 만들기", vec![]));
}

fn plan_items(plan: &Plan, b: &mut Vec<Block>) {
    let mut moves = vec![];
    let mut reviews = vec![];
    let mut skips = vec![];
    for e in &plan.entries {
        let src = e.source.display().to_string();
        match &e.action {
            Action::Move { destination, reason, .. } => {
                moves.push(item(src, Some(format!("→ {} · {reason}", destination.display())), None, Some("이동")))
            }
            Action::Review { reason, .. } => reviews.push(item(
                src.clone(),
                Some(reason.clone()),
                Some(format!("/a/org-review?src={}", url_encode(&src))),
                Some("검토"),
            )),
            Action::Skip { reason } => skips.push(item(src, Some(reason.clone()), None, Some("보류"))),
        }
    }
    for (title, list) in [("이동 예정", moves), ("검토", reviews), ("보류", skips)] {
        if !list.is_empty() {
            b.push(Block::Heading(format!("{title} ({})", list.len())));
            b.push(Block::Items(list));
        }
    }
}

fn history_tab(svc: &Service, b: &mut Vec<Block>) {
    let runs = svc.runs(100);
    if runs.is_empty() {
        b.push(Block::Text("아직 실행 이력이 없습니다.".into()));
        return;
    }
    b.push(Block::Items(runs.iter().map(run_item).collect()));
}

fn log_tab(svc: &Service, month: Option<&str>, b: &mut Vec<Block>) {
    let Some(dir) = svc.log_dir() else {
        b.push(notice("warning", "OneDrive 폴더를 찾을 수 없어 로그를 읽지 못했습니다."));
        return;
    };
    let rel = ewm_organizer::runlog::LOG_DIR;
    b.push(Block::Text(format!(
        "옮기기·복구·오류가 있을 때마다 OneDrive `{rel}/YYYY-MM.md` 파일에 남깁니다. 옮길 것 없는 주기 미리보기는 남기지 않습니다."
    )));
    let months = svc.log_months();
    let Some(current) = month.filter(|m| months.iter().any(|x| x == m)).or(months.first().map(String::as_str)) else {
        b.push(Block::Text("아직 남은 로그가 없습니다.".into()));
        return;
    };
    b.push(Block::Chips(
        months.iter().map(|m| (m.clone(), format!("{}&month={m}", tab_href("log")), m == current)).collect(),
    ));
    b.push(Block::Properties(vec![("파일".into(), dir.join(format!("{current}.md")).display().to_string())]));
    match svc.log_text(current) {
        Some(text) => b.push(Block::Markdown(ewm_organizer::runlog::newest_first(&text))),
        None => b.push(notice("warning", "로그 파일을 읽지 못했습니다.")),
    }
}

fn run_tab(svc: &Service, id: &str, b: &mut Vec<Block>) {
    match svc.run(id) {
        Some(r) => run_detail(&r, b),
        None => b.push(notice("warning", "실행 기록을 찾을 수 없습니다.")),
    }
}

fn run_detail(r: &RunRecord, b: &mut Vec<Block>) {
    if let Some(e) = &r.error {
        b.push(notice("critical", e.clone()));
    } else if r.ok() {
        b.push(notice("ok", run_summary(r)));
    }
    b.push(Block::Properties(vec![
        ("종류".into(), trigger_label(&r.trigger).into()),
        ("시작".into(), ago(r.started_at)),
        ("걸린 시간".into(), format!("{}초", (r.finished_at - r.started_at).max(0))),
        ("승인 방식".into(), Mode::from_key(&r.mode).map(Mode::label).unwrap_or("").into()),
        ("미리보기".into(), format!("이동 예정 {} · 검토 {} · 보류 {}", r.planned.0, r.planned.1, r.planned.2)),
    ]));
    if !r.note.is_empty() {
        b.push(Block::Text(r.note.clone()));
    }
    let lines = |list: &[MoveLine]| -> Vec<Item> {
        list.iter()
            .map(|l| {
                let sub = if l.message.is_empty() {
                    format!("→ {}", l.destination)
                } else {
                    format!("→ {} · {}", l.destination, l.message)
                };
                item(l.source.clone(), Some(sub), None, None)
            })
            .collect()
    };
    for (title, list) in [
        (if r.trigger == "delete" { "휴지통으로 보냄" } else { "옮김" }, lines(&r.report.moved)),
        ("이미 옮겨져 있음", lines(&r.report.already)),
        ("미리보기 이후 바뀌어 보류 (다음 미리보기에서 다시 계획)", lines(&r.report.changed)),
        ("실패", lines(&r.report.failed)),
    ] {
        if !list.is_empty() {
            b.push(Block::Heading(format!("{title} ({})", list.len())));
            b.push(Block::Items(list));
        }
    }
    for (title, list) in [("복구함", &r.recover.recovered), ("복구 확인 필요", &r.recover.failed)] {
        if !list.is_empty() {
            b.push(Block::Heading(format!("{title} ({})", list.len())));
            b.push(Block::Items(list.iter().map(|m| item(m.clone(), None, None, None)).collect()));
        }
    }
}

fn rules_tab(svc: &Service, b: &mut Vec<Block>) {
    let doc = match svc.load_rules_doc() {
        Ok(d) => d,
        Err(e) => {
            b.push(notice("critical", format!("규칙 파일을 읽을 수 없습니다: {e:#}")));
            return;
        }
    };
    if doc.file.organizer.is_none() {
        b.push(notice(
            "warning",
            "규칙 파일에 아직 정리기 설정(Organizer)이 없어 코드의 기본값을 쓰고 있습니다. 처음 저장할 때 코드에 있던 보정 규칙(Dell, Sangfor HCI, 애큐온저축은행 등)과 기본 설정이 규칙 파일에 기록되고, 그 뒤로는 모두 여기서 고칠 수 있습니다.",
        ));
    }
    let rules = match Rules::from_file(&doc.file) {
        Ok(r) => r,
        Err(e) => {
            b.push(notice("critical", format!("규칙 파일 내용 오류: {e:#}")));
            b.push(Block::Actions(vec![("고급 편집".into(), "/a/org-advanced".into())]));
            return;
        }
    };
    b.push(Block::Text(
        "고객사·기술·유지보수 규칙은 Windows PowerShell 정리 스크립트와 같은 파일을 씁니다. 저장할 때마다 원래 파일을 백업하고, 편집하는 사이 다른 곳에서 바뀌었으면 저장하지 않습니다.".into(),
    ));
    let l = &rules.layout;
    b.push(Block::Heading(format!("고객사 ({})", rules.file.customer_rules.len())));
    b.push(Block::Actions(vec![("고객사 추가".into(), "/a/org-customer".into())]));
    b.push(Block::Items(
        rules
            .file
            .customer_rules
            .iter()
            .map(|r| {
                item(
                    r.name.clone(),
                    Some(r.keywords.join(", ")),
                    Some(format!("/a/org-customer?name={}", url_encode(&r.name))),
                    None,
                )
            })
            .collect(),
    ));
    b.push(Block::Heading(format!("기술 분류 ({})", rules.file.technology_rules.len())));
    b.push(Block::Actions(vec![
        ("기술 분류 추가".into(), "/a/org-tech".into()),
        ("약한·제외 키워드".into(), "/a/org-techopts".into()),
    ]));
    b.push(Block::Items(
        rules
            .file
            .technology_rules
            .iter()
            .map(|r| {
                let vendor = l.vendor_tech_rules.iter().any(|v| v.eq_ignore_ascii_case(&r.name));
                item(
                    r.name.clone(),
                    Some(r.keywords.join(", ")),
                    Some(format!("/a/org-tech?name={}", url_encode(&r.name))),
                    vendor.then_some("벤더 우선"),
                )
            })
            .collect(),
    ));
    b.push(Block::Heading("고객사 문서 유형 · 유지보수".into()));
    let mut props: Vec<(String, String)> = l
        .customer_doc_types
        .iter()
        .map(|d| {
            let mut v = d.keywords.join(", ");
            if d.use_maintenance_rules {
                if !v.is_empty() {
                    v.push_str(", ");
                }
                v.push_str("(유지보수 키워드)");
            }
            (d.name.clone(), v)
        })
        .collect();
    props.push((l.customer_default_doc_type.clone(), "어디에도 맞지 않는 고객사 파일".into()));
    props.push((l.customer_folder_doc_type.clone(), "고객사 폴더".into()));
    props.push((
        "유지보수 키워드".into(),
        rules.file.maintenance_rules.iter().flat_map(|r| r.keywords.clone()).collect::<Vec<_>>().join(", "),
    ));
    b.push(Block::Properties(props));
    b.push(Block::Actions(vec![("수정".into(), "/a/org-doctypes".into())]));
    b.push(Block::Heading("고정 폴더 (옮기지 않음)".into()));
    b.push(Block::Text(l.protected_roots.join(", ")));
    b.push(Block::Actions(vec![("수정".into(), "/a/org-protected".into())]));
    b.push(Block::Heading(format!(
        "폴더 유형 규칙 ({}) · 검토 규칙 ({})",
        l.route_rules.len(),
        l.review_rules.len()
    )));
    let mut list: Vec<Item> =
        l.route_rules.iter().map(|r| item(r.name.clone(), Some(format!("→ {}", r.folder)), None, None)).collect();
    list.extend(l.review_rules.iter().map(|r| item(r.name.clone(), Some(r.reason.clone()), None, Some("검토"))));
    b.push(Block::Items(list));
    b.push(Block::Actions(vec![("폴더 구조·폴더 유형·검토 규칙 고급 편집".into(), "/a/org-advanced".into())]));
    let backups = svc.rule_backups();
    if !backups.is_empty() {
        b.push(Block::Heading("규칙 백업 (최근 5개)".into()));
        b.push(Block::Items(
            backups
                .iter()
                .take(5)
                .map(|p| item(p.file_name().unwrap_or_default().to_string_lossy(), Some(p.display().to_string()), None, None))
                .collect(),
        ));
    }
}

fn settings_form(s: &Settings) -> Form {
    let check = |name: &str, label: &str, on: bool, help: &str| {
        let f = FormField::new(name, label, FieldKind::Checkbox).value(if on { "1" } else { "" });
        if help.is_empty() { f } else { f.help(help) }
    };
    Form {
        action: "/a/org-settings".into(),
        fields: vec![
            FormField::new("mode", "승인 방식", FieldKind::Select(mode_options()))
                .value(s.mode.key())
                .help("수동: 승인한 항목만 옮김 · 혼합: 아래에서 고른 종류만 바로 옮김 · 자동: 확실한 항목은 모두 바로 옮김. 검토 항목은 어느 방식이든 옮기지 않습니다."),
            check("schedule_enabled", "주기 실행", s.schedule_enabled, "켜면 정해진 주기마다 미리보기를 만들고, 승인 방식에 따라 옮깁니다."),
            FormField::new("interval_minutes", "실행 주기 (분)", FieldKind::Text).value(s.interval_minutes.to_string()).required(),
            FormField::new("min_age_hours", "대기 시간 (시간)", FieldKind::Text)
                .value(s.min_age_hours.to_string())
                .required()
                .help("마지막으로 고친 뒤 이 시간이 지난 파일만 옮깁니다. 작업 중인 파일이 옮겨지지 않게 합니다."),
            check(
                "include_root",
                "OneDrive 최상위도 정리",
                s.include_root,
                "끄면 00_Inbox 만 정리합니다. 고정 폴더와 분류 폴더는 어느 쪽이든 옮기지 않습니다.",
            ),
            check("auto_customer", "혼합: 고객사 문서 바로 옮기기", s.auto_customer, ""),
            check("auto_tech", "혼합: 기술 문서 바로 옮기기", s.auto_tech, ""),
            check("auto_install", "혼합: 설치 파일·스크립트 바로 옮기기", s.auto_install, ""),
            check("auto_other", "혼합: 그 밖의 분류 바로 옮기기", s.auto_other, "사내업무, 표준양식, 교육, 자산관리 등"),
            check("auto_folders", "자동·혼합: 폴더도 바로 옮기기", s.auto_folders, "끄면 폴더는 항상 승인 대기로 남습니다."),
        ],
        submit: "저장".into(),
        cancel: None,
    }
}

// ---------------------------------------------------------------------------
// 입력 화면

struct OrgAction {
    svc: Arc<Service>,
    kind: &'static str,
}

fn page(title: &str, blocks: Vec<Block>) -> PageView {
    PageView { title: title.into(), blocks }
}

impl ActionProvider for OrgAction {
    fn render(&self, _ctx: &ActionCtx, p: &Params) -> Result<PageView, QueryError> {
        let svc = &self.svc;
        let get = |k: &str| p.get(k).cloned().unwrap_or_default();
        Ok(match self.kind {
            "preview" => page(
                "미리보기 새로 만들기",
                vec![
                    Block::Text("지금 OneDrive 상태로 분류 결과를 만듭니다. 파일은 옮기지 않습니다.".into()),
                    button("org-preview", "미리보기 만들기", vec![]),
                ],
            ),
            "approve" => {
                let mut b = vec![];
                approve_tab(svc, &mut b);
                page("승인 대기", b)
            }
            "recover" => page(
                "중단된 이동 복구",
                vec![
                    Block::Text(format!(
                        "중단된 이동 {}건을 확인합니다. 원본만 있으면 이어서 옮기고, 이미 옮겨졌으면 기록만 마칩니다. 원본과 목적지가 모두 있으면 아무것도 바꾸지 않고 알려 줍니다.",
                        svc.pending_count()
                    )),
                    button("org-recover", "복구 실행", vec![]),
                ],
            ),
            "ignore" => {
                let src = get("src");
                let on = get("on") != "0";
                page(
                    if on { "그대로 두기" } else { "그대로 두기 취소" },
                    vec![
                        Block::Properties(vec![("항목".into(), src.clone())]),
                        Block::Text(if on {
                            "이 항목은 승인 대기·검토함에 나오지 않고, 자동 승인으로도 옮기지 않습니다. 검토함 아래에서 되돌릴 수 있습니다.".into()
                        } else {
                            "다시 분류 대상에 넣습니다.".into()
                        }),
                        Block::Form(Form {
                            action: "/a/org-ignore".into(),
                            fields: vec![hidden("src", src), hidden("on", if on { "1" } else { "0" })],
                            submit: if on { "그대로 두기".into() } else { "되돌리기".into() },
                            cancel: Some(tab_href(if on { "approve" } else { "review" })),
                        }),
                    ],
                )
            }
            "review" => review_form(svc, &get("src"))?,
            "settings" => page("설정", vec![Block::Form(settings_form(&svc.settings()))]),
            _ => rule_form(svc, self.kind, p, None)?,
        })
    }

    fn submit(&self, _ctx: &ActionCtx, f: &Params) -> Result<ActionResult, QueryError> {
        let svc = &self.svc;
        let get = |k: &str| f.get(k).cloned().unwrap_or_default();
        match self.kind {
            "preview" => {
                let saved = svc.preview("manual").map_err(q)?;
                let (m, r, _) = saved.plan.count();
                Ok(ActionResult::Saved {
                    redirect: with_msg(
                        &tab_href(if m > 0 { "approve" } else { "status" }),
                        &format!("미리보기를 만들었습니다: 이동 예정 {m} · 검토 {r}"),
                    ),
                })
            }
            "approve" => {
                let plan_id = get("plan");
                let saved = svc.plan(&plan_id).ok_or_else(|| q("미리보기를 찾을 수 없습니다. 미리보기를 다시 생성하십시오."))?;
                let moves: Vec<String> = saved
                    .plan
                    .entries
                    .iter()
                    .filter(|e| matches!(e.action, Action::Move { .. }))
                    .map(|e| e.source.display().to_string())
                    .collect();
                let picked: Vec<String> = if get("all") == "1" {
                    moves
                } else {
                    moves.into_iter().enumerate().filter(|(i, _)| get(&format!("pick_{i}")) == "1").map(|(_, s)| s).collect()
                };
                if picked.is_empty() {
                    let mut b = vec![notice("warning", "이동할 항목을 선택하십시오.")];
                    approve_tab(svc, &mut b);
                    return Ok(ActionResult::Page(page("승인 대기", b)));
                }
                Ok(run_result(svc.approve(&plan_id, &picked)))
            }
            "review" => {
                let src = get("src");
                if get("op") == "ignore" {
                    svc.set_ignored(&src, true).map_err(q)?;
                    return Ok(ActionResult::Saved {
                        redirect: with_msg(&tab_href("review"), &format!("그대로 둡니다: {src}")),
                    });
                }
                if get("op") == "delete" {
                    if get("confirm") != "1" {
                        return Ok(ActionResult::Page(page(
                            "삭제 확인",
                            vec![
                                Block::Properties(vec![("항목".into(), src.clone())]),
                                notice("warning", "이 항목을 휴지통으로 보냅니다. Mac 휴지통이나 OneDrive 웹의 휴지통에서 되살릴 수 있습니다."),
                                Block::Form(Form {
                                    action: "/a/org-review".into(),
                                    fields: vec![hidden("src", src), hidden("op", "delete"), hidden("confirm", "1")],
                                    submit: "삭제".into(),
                                    cancel: Some(tab_href("review")),
                                }),
                            ],
                        )));
                    }
                    return Ok(run_result(svc.trash(&src)));
                }
                let folder = get("folder");
                if folder.trim().is_empty() {
                    let mut v = review_form(svc, &src)?;
                    v.blocks.insert(0, notice("warning", "이동할 폴더를 선택하십시오."));
                    return Ok(ActionResult::Page(v));
                }
                Ok(run_result(svc.move_to(&src, &folder)))
            }
            "ignore" => {
                let src = get("src");
                let on = get("on") != "0";
                svc.set_ignored(&src, on).map_err(q)?;
                Ok(ActionResult::Saved {
                    redirect: with_msg(
                        &tab_href(if on { "approve" } else { "review" }),
                        &if on { format!("그대로 둡니다: {src}") } else { format!("다시 분류합니다: {src} (다음 미리보기부터)") },
                    ),
                })
            }
            "recover" => Ok(run_result(svc.recover())),
            "settings" => {
                let on = |k: &str| get(k) == "1";
                let num = |k: &str| get(k).trim().parse::<u64>();
                let s = match (num("interval_minutes"), num("min_age_hours")) {
                    (Ok(interval), Ok(age)) => Settings {
                        mode: Mode::from_key(&get("mode")).unwrap_or_default(),
                        schedule_enabled: on("schedule_enabled"),
                        interval_minutes: interval,
                        min_age_hours: age,
                        include_root: on("include_root"),
                        auto_customer: on("auto_customer"),
                        auto_tech: on("auto_tech"),
                        auto_install: on("auto_install"),
                        auto_other: on("auto_other"),
                        auto_folders: on("auto_folders"),
                    },
                    _ => {
                        return Ok(ActionResult::Page(page(
                            "설정",
                            vec![notice("critical", "주기와 대기 시간은 숫자로 입력하십시오."), Block::Form(settings_form(&svc.settings()))],
                        )));
                    }
                };
                if let Err(e) = svc.save_settings(&s) {
                    return Ok(ActionResult::Page(page(
                        "설정",
                        vec![notice("critical", format!("{e:#}")), Block::Form(settings_form(&s))],
                    )));
                }
                Ok(ActionResult::Saved { redirect: with_msg(&tab_href("settings"), "설정을 저장했습니다.") })
            }
            kind => rule_submit(svc, kind, f),
        }
    }
}

fn run_result(run: RunRecord) -> ActionResult {
    let mut b = vec![];
    run_detail(&run, &mut b);
    b.push(Block::Actions(vec![
        ("승인 대기".into(), tab_href("approve")),
        ("검토함".into(), tab_href("review")),
        ("현황".into(), tab_href("status")),
    ]));
    ActionResult::Page(page(trigger_label(&run.trigger), b))
}

fn review_form(svc: &Service, src: &str) -> Result<PageView, QueryError> {
    let rules = svc.rules().map_err(q)?;
    let entry = svc
        .latest_plan()
        .and_then(|s| s.plan.entries.into_iter().find(|e| normalize(&e.source.to_string_lossy()) == normalize(src)));
    let mut b = vec![Block::Properties(vec![("항목".into(), src.to_string())])];
    if let Some(Action::Review { reason, hint }) = entry.as_ref().map(|e| &e.action) {
        b.push(notice("warning", reason.clone()));
        if let Some(h) = hint {
            b.push(Block::Text(
                "등록되지 않은 고객사는 먼저 고객사로 추가하십시오. 그다음 미리보기부터 자동으로 분류됩니다.".into(),
            ));
            b.push(Block::Actions(vec![(
                format!("고객사 '{h}' 추가"),
                format!("/a/org-customer?new_name={}", url_encode(h)),
            )]));
        }
    }
    b.push(Block::Form(Form {
        action: "/a/org-review".into(),
        fields: vec![
            hidden("src", src),
            FormField::new("folder", "옮길 폴더", FieldKind::Suggest(svc.destination_folders(&rules)))
                .placeholder("옮길 폴더를 선택하거나 입력하십시오")
                .help("목록에서 선택하거나 분류 폴더 아래 경로를 입력하십시오. 없는 하위 폴더는 만들어집니다. 같은 이름이 있으면 _1 을 붙여 둘 다 보존합니다."),
            FormField::new(
                "op",
                "할 일",
                FieldKind::Select(vec![
                    ("move".into(), "이 폴더로 옮기기".into()),
                    ("ignore".into(), "옮기지 않고 그대로 두기".into()),
                    ("delete".into(), "파일 삭제 (휴지통으로)".into()),
                ]),
            )
            .value("move"),
        ],
        submit: "실행".into(),
        cancel: Some(tab_href("review")),
    }));
    Ok(page("검토", b))
}

// ---------------------------------------------------------------------------
// 규칙 편집: 입력 → 확인(지금 정리 대상의 분류가 어떻게 바뀌는지) → 저장

fn rule_title(kind: &str) -> &'static str {
    match kind {
        "customer" => "고객사",
        "tech" => "기술 분류",
        "techopts" => "기술 분류: 약한·제외 키워드",
        "doctypes" => "고객사 문서 유형 · 유지보수",
        "protected" => "고정 폴더",
        "advanced" => "고급 편집",
        _ => "규칙",
    }
}

fn rule_form(svc: &Service, kind: &str, p: &Params, error: Option<String>) -> Result<PageView, QueryError> {
    let doc = svc.load_rules_doc().map_err(q)?;
    let base = doc.file.migrated();
    let layout = base.organizer.clone().unwrap_or_default();
    let get = |k: &str| p.get(k).cloned();
    let mut b = vec![];
    if let Some(e) = error {
        b.push(notice("critical", e));
    }
    let mut fields = vec![hidden("version", get("version").unwrap_or(doc.version.clone())), hidden("op", "check")];
    let mut delete = None;
    match kind {
        "customer" | "tech" => {
            let list = if kind == "customer" { &base.customer_rules } else { &base.technology_rules };
            let orig = get("orig").filter(|o| !o.is_empty()).or_else(|| get("name")).unwrap_or_default();
            let existing = list.iter().find(|r| r.name == orig);
            let name = get("new_name").or_else(|| existing.map(|r| r.name.clone())).unwrap_or_default();
            let kw = get("keywords").unwrap_or_else(|| match existing {
                Some(r) => r.keywords.join("\n"),
                None => name.clone(),
            });
            fields.push(hidden("orig", existing.map(|r| r.name.clone()).unwrap_or_default()));
            fields.push(
                FormField::new(
                    "new_name",
                    if kind == "customer" { "고객사 이름" } else { "기술 분류 이름" },
                    FieldKind::Text,
                )
                .value(name)
                .required()
                .help(if kind == "customer" {
                    "폴더 이름으로도 쓰입니다: 01_고객사/<이름>/작업 계획서 …"
                } else {
                    "폴더 이름으로도 쓰입니다: 02_기술문서/<이름>"
                }),
            );
            fields.push(
                FormField::new("keywords", "키워드", FieldKind::TextArea(6))
                    .value(kw)
                    .required()
                    .help("한 줄에 하나 (쉼표로 구분할 수도 있습니다). 영문 약어는 다른 단어 안에서는 잡히지 않습니다 (SOOP ≠ SOOPERS)."),
            );
            if kind == "tech" {
                let vendor = get("vendor").unwrap_or_else(|| {
                    let on = existing.is_some_and(|r| layout.vendor_tech_rules.iter().any(|v| v.eq_ignore_ascii_case(&r.name)));
                    if on { "1".into() } else { String::new() }
                });
                fields.push(
                    FormField::new("vendor", "벤더·제품 우선", FieldKind::Checkbox)
                        .value(vendor)
                        .help("사용으로 설정하면 키워드가 하나만 일치하여도 다른 기술 분류보다 우선하여 이 분류로 지정합니다 (예시: Dell, Sangfor HCI)."),
                );
            }
            if let Some(r) = existing {
                b.push(Block::Text("이름을 바꾸면 새 이름 폴더가 만들어집니다. 기존 폴더와 파일은 그대로 남습니다.".into()));
                delete = Some(r.name.clone());
            }
        }
        "techopts" => {
            fields.push(
                FormField::new("weak", "약한 키워드", FieldKind::TextArea(4))
                    .value(get("weak").unwrap_or_else(|| layout.tech_weak_keywords.join("\n")))
                    .help("여러 분야에 나오는 일반 용어. 점수를 낮게 부여하여 제품명 키워드가 우선하도록 합니다 (예시: NIC)."),
            );
            fields.push(
                FormField::new("ignored", "제외 키워드", FieldKind::TextArea(4))
                    .value(get("ignored").unwrap_or_else(|| layout.tech_ignored_keywords.join("\n")))
                    .help("기술 분류 점수 계산에서 제외할 키워드입니다 (예시: SUM은 summary 등의 단어와 혼동될 수 있음)."),
            );
            fields.push(
                FormField::new("margin", "점수 차이", FieldKind::Text)
                    .value(get("margin").unwrap_or_else(|| layout.tech_margin.to_string()))
                    .help("1등과 2등 점수가 이만큼 차이 나면 1등으로 분류하고, 아니면 검토함으로 보냅니다."),
            );
        }
        "doctypes" => {
            let text = layout
                .customer_doc_types
                .iter()
                .map(|d| {
                    let mut kws = d.keywords.clone();
                    if d.use_maintenance_rules {
                        kws.push("@유지보수".into());
                    }
                    format!("{} = {}", d.name, kws.join(", "))
                })
                .collect::<Vec<_>>()
                .join("\n");
            fields.push(
                FormField::new("types", "문서 유형", FieldKind::Code(6))
                    .value(get("types").unwrap_or(text))
                    .help("한 줄에 '유형 이름 = 키워드, 키워드'. 위에서부터 먼저 맞는 유형으로 갑니다. @유지보수 는 아래 유지보수 키워드 전체를 뜻합니다. 유형마다 고객사 폴더 아래에 폴더가 만들어집니다."),
            );
            fields.push(
                FormField::new("default_type", "어디에도 맞지 않는 파일", FieldKind::Text)
                    .value(get("default_type").unwrap_or(layout.customer_default_doc_type.clone()))
                    .required(),
            );
            fields.push(
                FormField::new("folder_type", "고객사 폴더(디렉터리)", FieldKind::Text)
                    .value(get("folder_type").unwrap_or(layout.customer_folder_doc_type.clone()))
                    .required(),
            );
            fields.push(
                FormField::new("maintenance", "유지보수 키워드", FieldKind::TextArea(6))
                    .value(get("maintenance").unwrap_or_else(|| {
                        base.maintenance_rules.iter().flat_map(|r| r.keywords.clone()).collect::<Vec<_>>().join("\n")
                    }))
                    .required()
                    .help("PowerShell 스크립트와 같이 씁니다."),
            );
        }
        "protected" => {
            fields.push(
                FormField::new("protected", "고정 폴더", FieldKind::TextArea(8))
                    .value(get("protected").unwrap_or_else(|| layout.protected_roots.join("\n")))
                    .help("OneDrive 최상위에서 절대 옮기지 않을 폴더·파일 이름. 한 줄에 하나. 분류 폴더(00_Inbox ~ 99_미분류)는 따로 적지 않아도 옮기지 않습니다."),
            );
        }
        "advanced" => {
            let text = serde_json::to_string_pretty(&layout).map_err(q)?;
            b.push(Block::Text(
                "정리기 설정(Organizer) 전체입니다: 폴더 구조(Folders), 고정 폴더, 문서 유형, 폴더 유형 규칙(RouteRules: 조건이 맞으면 Folder 로), 검토 규칙(ReviewRules: 조건이 맞으면 검토함으로). 규칙은 위에서부터 먼저 맞는 것이 적용됩니다. 저장 전에 지금 정리 대상의 분류가 어떻게 바뀌는지 보여 드립니다.".into(),
            ));
            b.push(Block::Markdown(
                "조건 항목: `Keywords`(하나라도), `AlsoKeywords`(함께 하나라도), `Extensions`(확장자, 점 없이), `Names`(이름 전체), `Target`(`Any`/`File`/`Folder`), `Customer`(`Any`/`None`=고객사 없을 때만/`Required`), `RootOnly`(최상위만). 검토 규칙 `Stage`: `BeforeRoutes` 또는 `AfterCustomer`.".into(),
            ));
            fields.push(FormField::new("layout", "Organizer", FieldKind::Code(30)).value(get("layout").unwrap_or(text)).required());
        }
        _ => return Err(q("알 수 없는 화면")),
    }
    let title = format!(
        "{}{}",
        rule_title(kind),
        match (kind, &delete) {
            ("customer" | "tech", Some(n)) => format!(" · {n}"),
            ("customer" | "tech", None) => " 추가".into(),
            _ => String::new(),
        }
    );
    b.push(Block::Form(Form { action: format!("/a/org-{kind}"), fields, submit: "확인".into(), cancel: Some(tab_href("rules")) }));
    if let Some(name) = delete {
        b.push(Block::Heading("삭제".into()));
        b.push(Block::Text("규칙에서만 빠집니다. OneDrive 의 폴더와 파일은 지우지 않습니다.".into()));
        b.push(button(
            &format!("org-{kind}"),
            &format!("'{name}' 규칙 삭제"),
            vec![hidden("version", doc.version.clone()), hidden("orig", name), hidden("op", "check"), hidden("delete", "1")],
        ));
    }
    Ok(page(&title, b))
}

/// 입력값을 규칙 파일에 반영한다. 돌려주는 문자열은 저장 뒤 보일 안내.
fn apply_edit(kind: &str, f: &Params, file: &mut RulesFile) -> Result<String, String> {
    let get = |k: &str| f.get(k).cloned().unwrap_or_default();
    let layout = file.organizer.get_or_insert_with(Layout::default);
    match kind {
        "customer" | "tech" => {
            let orig = get("orig");
            let delete = get("delete") == "1";
            let name = get("new_name").trim().to_string();
            let keywords = parse_list(&get("keywords"));
            let is_tech = kind == "tech";
            if is_tech {
                layout.vendor_tech_rules.retain(|v| !v.eq_ignore_ascii_case(&orig) && !v.eq_ignore_ascii_case(&name));
                if !delete && get("vendor") == "1" {
                    layout.vendor_tech_rules.push(name.clone());
                }
            }
            let list = if is_tech { &mut file.technology_rules } else { &mut file.customer_rules };
            if delete {
                let before = list.len();
                list.retain(|r| r.name != orig);
                if list.len() == before {
                    return Err(format!("'{orig}' 규칙이 없습니다."));
                }
                return Ok(format!("'{orig}' 규칙 삭제 (폴더와 파일은 그대로)"));
            }
            if name.is_empty() {
                return Err("이름을 입력하십시오.".into());
            }
            if keywords.is_empty() {
                return Err("키워드를 하나 이상 입력하십시오.".into());
            }
            if list.iter().any(|r| r.name != orig && normalize(&r.name) == normalize(&name)) {
                return Err(format!("'{name}' 은(는) 이미 있습니다."));
            }
            match list.iter_mut().find(|r| !orig.is_empty() && r.name == orig) {
                Some(r) => {
                    r.name = name.clone();
                    r.keywords = keywords;
                }
                None => list.push(KeywordRule { name: name.clone(), keywords, extra: Default::default() }),
            }
            Ok(if orig.is_empty() {
                format!("'{name}' 추가 · 폴더 만들기")
            } else {
                format!("'{name}' 수정")
            })
        }
        "techopts" => {
            layout.tech_weak_keywords = parse_list(&get("weak"));
            layout.tech_ignored_keywords = parse_list(&get("ignored"));
            layout.tech_margin = get("margin").trim().parse().map_err(|_| "점수 차이는 숫자로 입력하십시오.".to_string())?;
            Ok("약한·제외 키워드와 점수 차이 바꾸기".into())
        }
        "doctypes" => {
            let mut types = vec![];
            for line in get("types").lines().map(str::trim).filter(|l| !l.is_empty()) {
                let (name, rest) =
                    line.split_once('=').ok_or_else(|| format!("'유형 이름 = 키워드' 형식이 아닙니다: {line}"))?;
                let mut kws = parse_list(rest);
                let maint = kws.iter().any(|k| k == "@유지보수");
                kws.retain(|k| k != "@유지보수");
                if kws.is_empty() && !maint {
                    return Err(format!("키워드가 없습니다: {line}"));
                }
                types.push(ewm_organizer::config::DocType {
                    name: name.trim().to_string(),
                    keywords: kws,
                    use_maintenance_rules: maint,
                });
            }
            layout.customer_doc_types = types;
            layout.customer_default_doc_type = get("default_type").trim().to_string();
            layout.customer_folder_doc_type = get("folder_type").trim().to_string();
            let maint = parse_list(&get("maintenance"));
            match file.maintenance_rules.first_mut() {
                Some(r) => r.keywords = maint,
                None => file.maintenance_rules.push(KeywordRule {
                    name: "MAINTENANCE".into(),
                    keywords: maint,
                    extra: Default::default(),
                }),
            }
            file.maintenance_rules.truncate(1);
            Ok("문서 유형 바꾸기 · 고객사마다 유형 폴더 만들기".into())
        }
        "protected" => {
            layout.protected_roots = parse_list(&get("protected"));
            Ok("고정 폴더 바꾸기".into())
        }
        "advanced" => {
            let parsed: Layout = serde_json::from_str(&get("layout")).map_err(|e| format!("JSON 형식 오류: {e}"))?;
            *layout = parsed;
            Ok("정리기 설정 바꾸기".into())
        }
        _ => Err("알 수 없는 화면".into()),
    }
}

fn decision_text(a: &Action) -> String {
    match a {
        Action::Move { destination, .. } => {
            let d = destination.display().to_string();
            format!("→ {}", d.rsplit_once('/').map(|(dir, _)| dir.to_string()).unwrap_or(d))
        }
        Action::Review { reason, .. } => format!("검토 ({reason})"),
        Action::Skip { reason } => format!("보류 ({reason})"),
    }
}

fn rule_submit(svc: &Service, kind: &str, f: &Params) -> Result<ActionResult, QueryError> {
    let doc = svc.load_rules_doc().map_err(q)?;
    let version = f.get("version").cloned().unwrap_or_default();
    let mut new = doc.file.migrated();
    let back = |e: String| -> Result<ActionResult, QueryError> {
        let mut p = f.clone();
        p.remove("op");
        // 삭제 확인에서 난 오류는 원래 편집 화면으로
        if p.remove("delete").is_some() {
            p.insert("name".into(), p.get("orig").cloned().unwrap_or_default());
        }
        Ok(ActionResult::Page(rule_form(svc, kind, &p, Some(e))?))
    };
    if f.get("op").map(String::as_str) == Some("save") && version != doc.version {
        return back(
            "편집하는 사이 규칙 파일이 다른 곳에서 바뀌었습니다. 다시 열어 수정하십시오. (입력하신 내용은 저장되지 않았습니다)".into(),
        );
    }
    let summary = match apply_edit(kind, f, &mut new) {
        Ok(s) => s,
        Err(e) => return back(e),
    };
    let rules_new = match Rules::from_file(&new) {
        Ok(r) => r,
        Err(e) => return back(format!("{e:#}")),
    };
    if f.get("op").map(String::as_str) == Some("save") {
        return match svc.save_rules(&new, &version) {
            Ok(_) => Ok(ActionResult::Saved { redirect: with_msg(&tab_href("rules"), &format!("저장했습니다: {summary}")) }),
            Err(e) => back(format!("{e:#}")),
        };
    }
    // 확인 화면
    let mut b = vec![];
    if version != doc.version {
        b.push(notice("critical", "편집하는 사이 규칙 파일이 다른 곳에서 바뀌었습니다. 다시 열어 수정하십시오."));
    }
    b.push(notice("ok", format!("저장하면: {summary}")));
    if doc.file.organizer.is_none() {
        b.push(notice("warning", "처음 저장이라 코드에 있던 보정 규칙과 기본 설정도 규칙 파일에 함께 기록됩니다."));
    }
    match (Rules::from_file(&doc.file), svc.simulate(&rules_new)) {
        (Ok(rules_old), Ok(after)) => {
            let before: BTreeMap<String, String> = svc
                .simulate(&rules_old)
                .map(|p| p.entries.iter().map(|e| (e.source.display().to_string(), decision_text(&e.action))).collect())
                .unwrap_or_default();
            let mut changed = vec![];
            for e in &after.entries {
                let src = e.source.display().to_string();
                let now = decision_text(&e.action);
                let old = before.get(&src).cloned().unwrap_or_default();
                if old != now {
                    changed.push(item(src, Some(format!("{old}  ⇒  {now}")), None, None));
                }
            }
            b.push(Block::Heading("지금 정리 대상의 분류 변화".into()));
            if changed.is_empty() {
                b.push(Block::Text(format!("바뀌는 항목이 없습니다. (정리 대상 {}건)", after.entries.len())));
            } else {
                b.push(Block::Items(changed));
            }
        }
        (_, Err(e)) => b.push(notice("warning", format!("분류 변화를 계산하지 못했습니다: {e:#}"))),
        (Err(_), _) => {}
    }
    let mut fields: Vec<FormField> =
        f.iter().filter(|(k, _)| k.as_str() != "op").map(|(k, v)| hidden(k, v.clone())).collect();
    fields.push(hidden("op", "save"));
    b.push(Block::Form(Form { action: format!("/a/org-{kind}"), fields, submit: "저장".into(), cancel: Some(tab_href("rules")) }));
    Ok(ActionResult::Page(page(&format!("{} · 저장 전 확인", rule_title(kind)), b)))
}

#[cfg(test)]
mod tests;
