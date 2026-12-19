//! 기술 문서 플러그인.
//!
//! 코어 API(`ewm-core-api`)에만 의존한다. HTML을 모르고 화면 조각(`PageView`, `Card`)만 돌려준다.
//! 메뉴: 기술 문서 (`/p/docs`), 작업 문서 (`/p/workdocs`), 명령어 모아보기 (`/p/commands`), 문서 보기 (`/p/doc?uid=`).

use ewm_core_api::*;

pub struct KnowledgePlugin;

pub const ID: &str = "knowledge";

impl Plugin for KnowledgePlugin {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: ID.into(),
            name: "기술 문서".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            requires_api: ApiVersion { major: 1, minor: 0 },
        }
    }

    fn register(&self, reg: &mut Registry) {
        reg.add_menu(MenuItem { title: "기술 문서".into(), path: "/p/docs".into(), order: 20, mobile_tab: true });
        reg.add_kind(KindInfo {
            kind: "doc".into(),
            label: "문서".into(),
            detail_href: "/p/doc?uid={uid}".into(),
            search_tab: true,
        });
        reg.add_menu(MenuItem { title: "작업 문서".into(), path: "/p/workdocs".into(), order: 21, mobile_tab: true });
        reg.add_kind(KindInfo {
            kind: "workdoc".into(),
            label: "작업 문서".into(),
            detail_href: "/p/doc?uid={uid}".into(),
            search_tab: true,
        });
        reg.add_kind(KindInfo {
            kind: "command".into(),
            label: "명령어".into(),
            detail_href: "/p/command?uid={uid}".into(),
            search_tab: true,
        });
        reg.add_page("docs", Box::new(DocsPage));
        reg.add_page("doc", Box::new(DocPage));
        reg.add_page("workdocs", Box::new(WorkDocsPage));
        reg.add_page("command", Box::new(CommandPage));
        reg.add_page("commands", Box::new(CommandsPage));
        reg.add_dashboard_card(10, Box::new(DocCountCard));
        reg.add_dashboard_card(11, Box::new(CommandCountCard));
        reg.add_dashboard_card(12, Box::new(WorkDocCountCard));
        reg.add_dashboard_card(30, Box::new(RecentDocsCard));
    }
}

fn doc_href(uid: &str) -> String {
    format!("/p/doc?uid={}", url_encode(uid))
}

fn doc_item(r: &RecordSummary, now: i64) -> Item {
    let folder = r.fields.get("folder").filter(|f| !f.is_empty()).cloned().unwrap_or_else(|| "(최상위)".into());
    Item {
        title: r.title.clone(),
        subtitle: Some(format!("{folder} · {}", relative_time(r.updated_at, now))),
        href: Some(doc_href(&r.uid)),
        badge: r.tags.first().cloned(),
    }
}

/// 기술 문서 목록 줄: 오른쪽에 상태, 첫 태그는 아랫줄로.
fn doc_list_item(r: &RecordSummary, now: i64) -> Item {
    let mut it = doc_item(r, now);
    if let Some(t) = r.tags.first() {
        it.subtitle = Some(format!("{} · #{t}", it.subtitle.unwrap_or_default()));
    }
    it.badge = Some(doc_status(&r.fields));
    it
}

/// 코드 안에 들어 있는 것보다 긴 울타리(```)를 만든다.
fn fence_for(code: &str) -> String {
    let mut max = 0;
    let mut cur = 0;
    for c in code.chars() {
        if c == '`' {
            cur += 1;
            max = max.max(cur);
        } else {
            cur = 0;
        }
    }
    "`".repeat((max + 1).max(3))
}

fn code_block(lang: &str, code: &str) -> String {
    let f = fence_for(code);
    format!("{f}{lang}\n{code}\n{f}\n")
}

/// 기술 문서 상태. 상태 속성이 없는 예전 문서는 '완료'로 본다 (파일은 고치지 않는다).
pub const DOC_STATUSES: &[&str] = &["작성 중", "완료"];

pub fn doc_status(fields: &std::collections::BTreeMap<String, String>) -> String {
    fields.get("status").map(|s| s.trim()).filter(|s| !s.is_empty()).unwrap_or("완료").to_string()
}

fn chip_href(base: &str, params: &[(&str, &str)]) -> String {
    let q: Vec<String> = params
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| format!("{k}={}", url_encode(v)))
        .collect();
    if q.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{}", q.join("&"))
    }
}

// ---------------------------------------------------------------------------

struct DocsPage;

impl PageProvider for DocsPage {
    fn render(&self, q: &dyn Query, params: &Params) -> Result<PageView, QueryError> {
        let folder = params.get("folder").map(String::as_str).unwrap_or("");
        let tag = params.get("tag").map(String::as_str).unwrap_or("");
        let sort = params.get("sort").map(String::as_str).unwrap_or("recent");
        let status = params.get("status").map(String::as_str).unwrap_or("");
        let now = unix_now();

        let new_href = if folder.is_empty() { "/a/doc-new".to_string() } else { format!("/a/doc-new?folder={}", url_encode(folder)) };
        let mut blocks = vec![
            Block::Actions(vec![("기술 문서 작성".into(), new_href), ("문서 검색".into(), "/search?kind=doc".into())]),
            docs_tabs(false),
        ];

        let folders = q.folders("doc")?;
        if !folders.is_empty() {
            let mut chips = vec![("전체".to_string(), chip_href("/p/docs", &[("tag", tag), ("status", status), ("sort", sort)]), folder.is_empty())];
            for (f, n) in folders {
                let href = chip_href("/p/docs", &[("folder", &f), ("tag", tag), ("status", status), ("sort", sort)]);
                let sel = f == folder;
                chips.push((format!("{f} {n}"), href, sel));
            }
            blocks.push(Block::Heading("폴더".into()));
            blocks.push(Block::Chips(chips));
        }

        let tags = q.tags("doc")?;
        if !tags.is_empty() {
            let mut chips = vec![("전체".to_string(), chip_href("/p/docs", &[("folder", folder), ("status", status), ("sort", sort)]), tag.is_empty())];
            for (t, n) in tags.into_iter().take(40) {
                let href = chip_href("/p/docs", &[("folder", folder), ("tag", &t), ("status", status), ("sort", sort)]);
                let sel = t.eq_ignore_ascii_case(tag);
                chips.push((format!("#{t} {n}"), href, sel));
            }
            blocks.push(Block::Heading("태그".into()));
            blocks.push(Block::Chips(chips));
        }

        let filter = ListFilter {
            kind: Some("doc".into()),
            tag: (!tag.is_empty()).then(|| tag.to_string()),
            path_prefix: (!folder.is_empty()).then(|| format!("{folder}/")),
            text: None,
        };
        let order = if sort == "title" { ListOrder::Title } else { ListOrder::RecentlyUpdated };
        let all = q.list(&filter, order, 2000)?;
        // 상태: 작성 중 / 완료 (상태가 없는 예전 문서는 완료)
        let mut chips = vec![("전체".to_string(), chip_href("/p/docs", &[("folder", folder), ("tag", tag), ("sort", sort)]), status.is_empty())];
        for st in DOC_STATUSES {
            let n = all.iter().filter(|d| doc_status(&d.fields) == *st).count();
            chips.push((format!("{st} {n}"), chip_href("/p/docs", &[("folder", folder), ("tag", tag), ("status", st), ("sort", sort)]), status == *st));
        }
        blocks.push(Block::Heading("상태".into()));
        blocks.push(Block::Chips(chips));
        let docs: Vec<&RecordSummary> = all.iter().filter(|d| status.is_empty() || doc_status(&d.fields) == status).take(500).collect();
        blocks.push(Block::Chips(vec![
            ("최근 수정순".into(), chip_href("/p/docs", &[("folder", folder), ("tag", tag), ("status", status)]), sort != "title"),
            ("폴더·이름순".into(), chip_href("/p/docs", &[("folder", folder), ("tag", tag), ("status", status), ("sort", "title")]), sort == "title"),
        ]));
        blocks.push(Block::Heading(format!("문서 {}개", docs.len())));
        if docs.is_empty() {
            blocks.push(Block::Text("조건에 맞는 문서가 없습니다.".into()));
        } else {
            blocks.push(Block::Items(docs.iter().map(|d| doc_list_item(d, now)).collect()));
        }
        Ok(PageView { title: "기술 문서".into(), blocks })
    }
}

/// 체크 항목 진행 (완료, 전체). 체크 항목이 없으면 None.
fn task_progress(fields: &std::collections::BTreeMap<String, String>) -> Option<(usize, usize)> {
    let total: usize = fields.get("_tasks_total")?.parse().ok()?;
    let done: usize = fields.get("_tasks_done").and_then(|d| d.parse().ok()).unwrap_or(0);
    (total > 0).then_some((done, total))
}

fn work_item(r: &RecordSummary) -> Item {
    let f = &r.fields;
    let mut sub: Vec<String> = Vec::new();
    for k in ["work_date", "customer", "project", "target"] {
        if let Some(v) = f.get(k).filter(|v| !v.trim().is_empty()) {
            sub.push(v.trim().to_string());
        }
    }
    if let Some((d, t)) = task_progress(f) {
        sub.push(format!("체크 {d}/{t}"));
    }
    Item {
        title: r.title.clone(),
        subtitle: (!sub.is_empty()).then(|| sub.join(" · ")),
        href: Some(doc_href(&r.uid)),
        badge: f.get("status").filter(|s| !s.trim().is_empty()).cloned(),
    }
}

/// 작업 문서 목록: 작업 문서 폴더의 문서만 (고객사·상태 거르기, 작업일순/최근 수정순).
struct WorkDocsPage;

impl PageProvider for WorkDocsPage {
    fn render(&self, q: &dyn Query, params: &Params) -> Result<PageView, QueryError> {
        let customer = params.get("customer").map(String::as_str).unwrap_or("");
        let status = params.get("status").map(String::as_str).unwrap_or("");
        let sort = params.get("sort").map(String::as_str).unwrap_or("date");
        let base = "/p/workdocs";
        let all = q.list(&ListFilter { kind: Some("workdoc".into()), ..Default::default() }, ListOrder::RecentlyUpdated, 2000)?;

        let mut blocks = vec![Block::Actions(vec![
            ("작업 문서 작성".into(), "/a/work-new".into()),
            ("작업 문서 검색".into(), "/search?kind=workdoc".into()),
        ])];

        let count_by = |key: &str| {
            let mut m: std::collections::BTreeMap<String, usize> = Default::default();
            for r in &all {
                if let Some(v) = r.fields.get(key).map(|v| v.trim()).filter(|v| !v.is_empty()) {
                    *m.entry(v.to_string()).or_default() += 1;
                }
            }
            m
        };
        let customers = count_by("customer");
        if !customers.is_empty() {
            let mut chips = vec![("전체".to_string(), chip_href(base, &[("status", status), ("sort", sort)]), customer.is_empty())];
            for (c, n) in customers {
                let href = chip_href(base, &[("customer", &c), ("status", status), ("sort", sort)]);
                chips.push((format!("{c} {n}"), href, c == customer));
            }
            blocks.push(Block::Heading("고객사".into()));
            blocks.push(Block::Chips(chips));
        }
        let statuses = count_by("status");
        if !statuses.is_empty() {
            let order = ["계획", "진행 중", "완료", "취소"];
            let mut list: Vec<(String, usize)> = statuses.into_iter().collect();
            list.sort_by_key(|(s, _)| order.iter().position(|o| o == s).unwrap_or(order.len()));
            let mut chips = vec![("전체".to_string(), chip_href(base, &[("customer", customer), ("sort", sort)]), status.is_empty())];
            for (st, n) in list {
                let href = chip_href(base, &[("customer", customer), ("status", &st), ("sort", sort)]);
                chips.push((format!("{st} {n}"), href, st == status));
            }
            blocks.push(Block::Heading("상태".into()));
            blocks.push(Block::Chips(chips));
        }
        blocks.push(Block::Chips(vec![
            ("작업일순".into(), chip_href(base, &[("customer", customer), ("status", status)]), sort != "recent"),
            ("최근 수정순".into(), chip_href(base, &[("customer", customer), ("status", status), ("sort", "recent")]), sort == "recent"),
        ]));

        let mut docs: Vec<&RecordSummary> = all
            .iter()
            .filter(|r| customer.is_empty() || r.fields.get("customer").is_some_and(|c| c.trim() == customer))
            .filter(|r| status.is_empty() || r.fields.get("status").is_some_and(|s| s.trim() == status))
            .collect();
        if sort != "recent" {
            // 작업일 최신순 (작업일이 없으면 뒤로), 같으면 최근 수정순
            docs.sort_by(|a, b| {
                let d = |r: &RecordSummary| r.fields.get("work_date").cloned().unwrap_or_default();
                d(b).cmp(&d(a)).then(b.updated_at.cmp(&a.updated_at))
            });
        }
        blocks.push(Block::Heading(format!("작업 문서 {}개", docs.len())));
        if docs.is_empty() {
            blocks.push(Block::Text(if all.is_empty() {
                "아직 작업 문서가 없습니다. '작업 문서 작성'으로 첫 문서를 작성하십시오.".into()
            } else {
                "조건에 맞는 작업 문서가 없습니다.".into()
            }));
        } else {
            blocks.push(Block::Items(docs.into_iter().map(work_item).collect()));
        }
        Ok(PageView { title: "작업 문서".into(), blocks })
    }
}

struct DocPage;

const HIDDEN_FIELDS: &[&str] = &["open_url", "folder", "properties_error", "plan_format", "log_format"];

/// 문서 속성의 화면 이름 (저장 키는 그대로). 설정 doc_properties 의 `키=이름` 이 있으면 그것이 먼저.
const PROPERTY_LABELS: &[(&str, &str)] = &[
    ("category", "분류"),
    ("customer", "고객사"),
    ("project", "프로젝트"),
    ("vendor", "제조사"),
    ("model", "모델"),
    ("serial", "시리얼"),
    ("os", "OS / 버전"),
    ("created", "작성일"),
    ("updated", "수정일"),
    ("date", "작업일"),
    ("work_date", "작업일"),
    ("status", "상태"),
    ("target", "대상"),
    ("title", "제목"),
    ("version", "버전"),
];

pub fn property_label(key: &str, configured: Option<&str>) -> String {
    if let Some(list) = configured {
        for part in list.split(',') {
            if let Some((k, l)) = part.split_once('=') {
                if k.trim() == key && !l.trim().is_empty() {
                    return l.trim().to_string();
                }
            }
        }
    }
    PROPERTY_LABELS.iter().find(|(k, _)| *k == key).map(|(_, l)| l.to_string()).unwrap_or_else(|| key.to_string())
}

impl PageProvider for DocPage {
    fn render(&self, q: &dyn Query, params: &Params) -> Result<PageView, QueryError> {
        let uid = params.get("uid").cloned().unwrap_or_default();
        let Some(doc) = q.get(&uid)? else {
            return Ok(PageView {
                title: "문서를 찾을 수 없음".into(),
                blocks: vec![
                    Block::Text("원본에서 지워졌거나 이름이 바뀌었을 수 있습니다.".into()),
                    Block::Actions(vec![("기술 문서 목록".into(), "/p/docs".into())]),
                ],
            });
        };
        let now = unix_now();
        let mut blocks = Vec::new();
        let mut actions = Vec::new();
        if let Some(url) = doc.fields.get("open_url") {
            actions.push(("Obsidian에서 열기".to_string(), url.clone()));
        }
        actions.push(("수정".into(), format!("/a/doc-edit?uid={}", url_encode(&doc.uid))));
        let work = doc.kind == "workdoc";
        actions.push(("목록으로".into(), if work { "/p/workdocs".into() } else { "/p/docs".into() }));
        // 이 고객사(·프로젝트)의 작업 이력
        if let Some(c) = doc.fields.get("customer").map(|c| c.trim()).filter(|c| !c.is_empty() && !c.contains(',')) {
            let mut href = format!("/p/history?customer={}", url_encode(c));
            if let Some(p) = doc.fields.get("project").map(|p| p.trim()).filter(|p| !p.is_empty()) {
                href.push_str(&format!("&project={}", url_encode(p)));
            }
            actions.push(("작업 이력".into(), href));
        }
        blocks.push(Block::Actions(actions));
        if let Some(m) = params.get("msg").filter(|m| !m.is_empty()) {
            blocks.push(Block::Notice { tone: "warning".into(), text: m.clone() });
        }

        let mut props = vec![("위치".to_string(), doc.source.path.clone())];
        props.push(("수정".into(), relative_time(doc.updated_at, now)));
        if !doc.tags.is_empty() {
            props.push(("태그".into(), doc.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" ")));
        }
        let labels = doc.fields.get("_labels").map(String::as_str);
        for (k, v) in &doc.fields {
            if !HIDDEN_FIELDS.contains(&k.as_str()) && !k.starts_with('_') {
                props.push((property_label(k, labels), v.clone()));
            }
        }
        if !work && !doc.fields.contains_key("status") {
            props.push(("상태".into(), "완료".into()));
        }
        if let Some((d, t)) = task_progress(&doc.fields) {
            props.insert(1, ("진행".into(), format!("체크 {d}/{t} ({}%)", d * 100 / t)));
            let status = doc.fields.get("status").map(|s| s.trim()).unwrap_or("");
            if work && status == "계획" && d > 0 {
                blocks.push(Block::Notice {
                    tone: "info".into(),
                    text: "체크가 시작되었습니다. 상태를 '진행 중'으로 바꾸려면 '수정'을 누르십시오.".into(),
                });
            }
        }
        if let Some(err) = doc.fields.get("properties_error") {
            props.push(("⚠ 속성 오류".into(), err.clone()));
        }
        blocks.push(Block::Properties(props));
        // 본문 첫 줄이 제목과 같은 H1이면 화면 제목과 겹치므로 뺀다.
        let body = match doc.body.split_once('\n') {
            Some((first, rest)) if first.trim_start_matches('#').trim() == doc.title && first.starts_with("# ") => rest,
            _ => doc.body.as_str(),
        };
        blocks.push(Block::Markdown(body.to_string()));

        let linked: Vec<Item> = q
            .linked(&doc.uid)?
            .iter()
            .filter(|r| r.kind == "doc" || r.kind == "workdoc")
            .map(|r| doc_item(r, now))
            .collect();
        if !linked.is_empty() {
            blocks.push(Block::Heading("연결된 문서".into()));
            blocks.push(Block::Items(linked));
        }
        Ok(PageView { title: doc.title, blocks })
    }
}

struct CommandPage;

impl PageProvider for CommandPage {
    fn render(&self, q: &dyn Query, params: &Params) -> Result<PageView, QueryError> {
        let uid = params.get("uid").cloned().unwrap_or_default();
        let Some(cmd) = q.get(&uid)? else {
            return Ok(PageView {
                title: "명령어를 찾을 수 없음".into(),
                blocks: vec![Block::Actions(vec![("명령어 모아보기".into(), "/p/commands".into())])],
            });
        };
        let lang = cmd.fields.get("lang").cloned().unwrap_or_default();
        let doc_uid = cmd.fields.get("doc_uid").cloned().unwrap_or_default();
        let doc_title = cmd.fields.get("doc_title").cloned().unwrap_or_default();
        let mut props = vec![("문서".to_string(), doc_title.clone())];
        if let Some(s) = cmd.fields.get("section") {
            props.push(("단락".into(), s.clone()));
        }
        if !lang.is_empty() {
            props.push(("언어".into(), lang.clone()));
        }
        Ok(PageView {
            title: cmd.title.clone(),
            blocks: vec![
                Block::Markdown(code_block(&lang, &cmd.body)),
                Block::Properties(props),
                Block::Actions(vec![
                    ("문서 전체 보기".into(), doc_href(&doc_uid)),
                    ("명령어 모아보기".into(), "/p/commands".into()),
                ]),
            ],
        })
    }
}

/// 기술 문서 화면 위의 보기 전환 탭: 문서 | 명령어
fn docs_tabs(commands: bool) -> Block {
    Block::Chips(vec![("문서".into(), "/p/docs".into(), !commands), ("명령어".into(), "/p/commands".into(), commands)])
}

struct CommandsPage;

impl PageProvider for CommandsPage {
    fn render(&self, q: &dyn Query, params: &Params) -> Result<PageView, QueryError> {
        let tag = params.get("tag").map(String::as_str).unwrap_or("");
        let mut blocks = vec![
            Block::Actions(vec![("기술 문서 작성".into(), "/a/doc-new".into()), ("명령어 검색".into(), "/search?kind=command".into())]),
            docs_tabs(true),
        ];
        let tags = q.tags("command")?;
        if !tags.is_empty() {
            let mut chips = vec![("전체".to_string(), "/p/commands".to_string(), tag.is_empty())];
            for (t, n) in tags.into_iter().take(40) {
                let sel = t.eq_ignore_ascii_case(tag);
                chips.push((format!("#{t} {n}"), chip_href("/p/commands", &[("tag", &t)]), sel));
            }
            blocks.push(Block::Chips(chips));
        }
        let filter = ListFilter {
            kind: Some("command".into()),
            tag: (!tag.is_empty()).then(|| tag.to_string()),
            ..Default::default()
        };
        let cmds = q.list(&filter, ListOrder::Title, 300)?;
        blocks.push(Block::Heading(format!("명령어 {}개", cmds.len())));

        // 문서별로 묶어서 보여준다 (목록이 경로순이므로 같은 문서는 붙어 있다).
        let mut groups: Vec<(String, String, Vec<String>)> = Vec::new(); // (doc_uid, doc_title, 블록들)
        for c in &cmds {
            let Some(full) = q.get(&c.uid)? else { continue };
            let doc_uid = c.fields.get("doc_uid").cloned().unwrap_or_default();
            let lang = c.fields.get("lang").cloned().unwrap_or_default();
            let mut md = String::new();
            if let Some(s) = c.fields.get("section") {
                md.push_str(&format!("**{s}**\n\n"));
            }
            md.push_str(&code_block(&lang, &full.body));
            match groups.last_mut() {
                Some(g) if g.0 == doc_uid => g.2.push(md),
                _ => {
                    let title = c.fields.get("doc_title").cloned().unwrap_or_else(|| c.source.path.clone());
                    groups.push((doc_uid, title, vec![md]));
                }
            }
        }
        for (doc_uid, title, parts) in groups {
            blocks.push(Block::Items(vec![Item {
                title,
                subtitle: None,
                href: Some(doc_href(&doc_uid)),
                badge: Some(format!("{}개", parts.len())),
            }]));
            blocks.push(Block::Markdown(parts.join("\n")));
        }
        Ok(PageView { title: "기술 문서".into(), blocks })
    }
}

// ---------------------------------------------------------------------------

struct DocCountCard;
impl DashboardCardProvider for DocCountCard {
    fn card(&self, q: &dyn Query) -> Result<Card, QueryError> {
        Ok(Card {
            title: "기술 문서".into(),
            content: {
                let all = q.list(&ListFilter { kind: Some("doc".into()), ..Default::default() }, ListOrder::RecentlyUpdated, 5000)?;
                let writing = all.iter().filter(|r| doc_status(&r.fields) == "작성 중").count();
                let label = if writing > 0 { format!("개 문서 · 작성 중 {writing}") } else { "개 문서".into() };
                CardContent::Stat { value: all.len().to_string(), label }
            },
            href: Some("/p/docs".into()),
            tone: None,
        })
    }
}

/// 작업 문서 개수 (진행 중인 문서가 있으면 함께)
struct WorkDocCountCard;
impl DashboardCardProvider for WorkDocCountCard {
    fn card(&self, q: &dyn Query) -> Result<Card, QueryError> {
        let all = q.list(&ListFilter { kind: Some("workdoc".into()), ..Default::default() }, ListOrder::RecentlyUpdated, 5000)?;
        Ok(Card {
            title: "작업 문서".into(),
            content: CardContent::Stat { value: all.len().to_string(), label: work_count_label(&all) },
            href: Some("/p/workdocs".into()),
            tone: None,
        })
    }
}

fn work_count_label(all: &[RecordSummary]) -> String {
    let doing = all.iter().filter(|r| r.fields.get("status").is_some_and(|s| s.trim() == "진행 중")).count();
    if doing > 0 { format!("개 문서 · 진행 중 {doing}") } else { "개 문서".into() }
}

struct CommandCountCard;
impl DashboardCardProvider for CommandCountCard {
    fn card(&self, q: &dyn Query) -> Result<Card, QueryError> {
        Ok(Card {
            title: "명령어".into(),
            content: CardContent::Stat { value: q.count(Some("command"))?.to_string(), label: "개 코드 블록".into() },
            href: Some("/p/commands".into()),
            tone: None,
        })
    }
}

struct RecentDocsCard;
impl DashboardCardProvider for RecentDocsCard {
    fn card(&self, q: &dyn Query) -> Result<Card, QueryError> {
        let now = unix_now();
        let filter = ListFilter { kind: Some("doc".into()), ..Default::default() };
        let items: Vec<Item> = q.list(&filter, ListOrder::RecentlyUpdated, 6)?.iter().map(|d| doc_item(d, now)).collect();
        Ok(Card {
            title: "최근 바뀐 문서".into(),
            content: if items.is_empty() {
                CardContent::Text("아직 Indexing 된 문서가 없습니다. 설정에서 원본 폴더를 확인하십시오.".into())
            } else {
                CardContent::List(items)
            },
            href: Some("/p/docs".into()),
            tone: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn property_labels() {
        assert_eq!(property_label("customer", None), "고객사");
        assert_eq!(property_label("category", None), "분류");
        assert_eq!(property_label("created", None), "작성일");
        assert_eq!(property_label("serial", Some("customer=고객사, serial=시리얼 넘버")), "시리얼 넘버");
        assert_eq!(property_label("ticket", Some("ticket")), "ticket");
    }

    #[test]
    fn fence_longer_than_content() {
        assert_eq!(fence_for("echo hi"), "```");
        assert_eq!(fence_for("a ``` b"), "````");
    }

    #[test]
    fn work_count_label_shows_in_progress() {
        let rec = |st: &str| RecordSummary {
            uid: "u".into(),
            kind: "workdoc".into(),
            title: "t".into(),
            tags: vec![],
            fields: [("status".to_string(), st.to_string())].into_iter().collect(),
            source: SourceRef { source_id: "v".into(), path: "a.md".into(), location: None },
            updated_at: 0,
        };
        assert_eq!(work_count_label(&[rec("계획"), rec("완료")]), "개 문서");
        assert_eq!(work_count_label(&[rec("진행 중"), rec("계획"), rec(" 진행 중 ")]), "개 문서 · 진행 중 2");
    }

    #[test]
    fn registers_menu_pages_and_kinds() {
        let mut reg = Registry::default();
        KnowledgePlugin.register(&mut reg);
        assert_eq!(reg.menus[0].path, "/p/docs");
        assert!(reg.pages.contains_key("doc"));
        assert!(reg.pages.contains_key("commands"));
        assert_eq!(reg.kind("doc").unwrap().detail_href, "/p/doc?uid={uid}");
        assert_eq!(reg.dashboard_cards.len(), 4);
        assert_eq!(reg.menus[1].path, "/p/workdocs");
        assert!(reg.pages.contains_key("workdocs"));
        assert_eq!(reg.kind("workdoc").unwrap().label, "작업 문서");
    }

    #[test]
    fn chip_href_skips_empty() {
        assert_eq!(chip_href("/p/docs", &[("folder", ""), ("tag", "rhel 9")]), "/p/docs?tag=rhel%209");
    }
}
