//! 화면(HTML). 플러그인이 돌려준 화면 조각을 여기서 HTML로 바꾼다.

use ewm_core::plugins::PluginState;
use ewm_core_api::{
    relative_time, unix_now, url_encode, Block, Card, CardContent, Checklist, FieldKind, Form, FormField, Item, PageView, CORE_API_VERSION,
};
use maud::{html, Markup, PreEscaped, DOCTYPE};

use crate::app::{App, SearchParams};
use crate::markdown;

const ICON_HOME: &str = "M3.5 10.5 12 3.5l8.5 7M5.5 9v11.5h4.5v-6h4v6h4.5V9";
const ICON_SEARCH: &str = "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM20.5 20.5l-4.55-4.55";
/// Lucide clipboard-list
const ICON_HISTORY: &str = "M3.5 12a8.5 8.5 0 1 0 2.5-6M3 4v4.5h4.5M12 7.5V12l3 2";
const ICON_CLIPBOARD: &str = "M9 3h6a1 1 0 0 1 1 1v1a1 1 0 0 1-1 1H9a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1zM16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2M12 11h4M12 16h4M8 11h.01M8 16h.01";
const ICON_DOC: &str = "M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8zM14 3v5h5M9 13h6M9 17h6";
const ICON_SERVER: &str = "M5 4h14a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM5 13h14a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2zM7 7.5h.01M7 16.5h.01";
const ICON_CAL: &str = "M5 5h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2zM3 10h18M8 3v4M16 3v4";
const ICON_ALERT: &str = "M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0zM12 9v4M12 17h.01";
const ICON_TODO: &str = "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM8.5 12.2l2.4 2.4 4.6-5.1";
const ICON_FOLDER: &str = "M4 20h16a2 2 0 0 0 2-2V9a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.7-.9l-.8-1.2A2 2 0 0 0 7.9 4H4a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2z";
const ICON_MORE: &str = "M4 7h16M4 12h16M4 17h16";
const ICON_GEAR: &str = "M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z";

fn icon(d: &str) -> Markup {
    html! { svg.icon viewBox="0 0 24 24" aria-hidden="true" { path d=(d) {} } }
}

fn icon_for(path: &str) -> &'static str {
    match path {
        "/" => ICON_HOME,
        "/search" => ICON_SEARCH,
        "/settings" => ICON_GEAR,
        "/p/t-device" => ICON_SERVER,
        "/p/t-schedule" => ICON_CAL,
        "/p/t-incident" => ICON_ALERT,
        "/p/org" => ICON_FOLDER,
        "/p/todo" => ICON_TODO,
        "/p/workdocs" => ICON_CLIPBOARD,
        "/p/history" => ICON_HISTORY,
        _ => ICON_DOC,
    }
}

struct Nav {
    title: String,
    path: String,
    mobile: bool,
}

fn nav_items(app: &App) -> Vec<Nav> {
    let mut v = vec![
        Nav { title: "대시보드".into(), path: "/".into(), mobile: true },
        Nav { title: "통합 검색".into(), path: "/search".into(), mobile: true },
    ];
    for m in &app.registry.menus {
        v.push(Nav { title: m.title.clone(), path: m.path.clone(), mobile: m.mobile_tab });
    }
    v
}

fn is_active(current: &str, path: &str) -> bool {
    if path == "/" {
        current == "/"
    } else {
        current == path || current.starts_with(&format!("{path}/")) || current.starts_with(&format!("{path}?"))
    }
}

pub fn layout(app: &App, current: &str, title: &str, body: Markup) -> String {
    layout_head(app, current, title, None, None, body)
}

/// 페이지 머리: 왼쪽 제목(+ 회색 개수), 오른쪽 주요 동작 버튼.
pub fn layout_head(app: &App, current: &str, title: &str, count: Option<usize>, actions: Option<Markup>, body: Markup) -> String {
    let nav = nav_items(app);
    let settings_active = is_active(current, "/settings");
    html! {
        (DOCTYPE)
        @let tc = app.theme.get();
        @let th = tc.theme();
        html lang="ko" data-theme=(th.id) data-mode=(tc.mode) data-layout="ide" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover";
                @match tc.mode.as_str() {
                    "light" => meta name="theme-color" content=(th.light.bg);,
                    "dark" => meta name="theme-color" content=(th.dark.bg);,
                    _ => {
                        meta name="theme-color" media="(prefers-color-scheme: light)" content=(th.light.bg);
                        meta name="theme-color" media="(prefers-color-scheme: dark)" content=(th.dark.bg);
                    }
                }
                meta name="apple-mobile-web-app-capable" content="yes";
                meta name="mobile-web-app-capable" content="yes";
                meta name="apple-mobile-web-app-status-bar-style" content="black-translucent";
                meta name="apple-mobile-web-app-title" content="업무 관리";
                link rel="manifest" href="/manifest.webmanifest";
                link rel="apple-touch-icon" href="/apple-touch-icon.png";
                link rel="icon" href="/icons/icon-192.png";
                link rel="preload" href="/static/fonts/pretendard.woff2" as="font" type="font/woff2" crossorigin;
                link rel="stylesheet" href="/static/app.css";
                link rel="stylesheet" href="/static/themes.css";
                title { (title) " · 업무 관리" }
            }
            body {
                div.shell.ide {
                    nav.side aria-label="메뉴" {
                        a.appmark href="/" {
                            img src="/icons/icon-192.png" alt="" width="22" height="22";
                            span { "업무 관리" }
                        }
                        button.cmdk-open type="button" data-cmdk aria-label="검색 또는 이동 (Ctrl+K)" {
                            (icon(ICON_SEARCH)) span { "검색 또는 이동" } kbd { "Ctrl K" }
                        }
                        div.side-label { "메뉴" }
                        @for n in &nav {
                            a.sitem.on[is_active(current, &n.path)] href=(n.path) aria-current=[is_active(current, &n.path).then_some("page")] {
                                (icon(icon_for(&n.path)))
                                span.st { (n.title) }
                            }
                        }
                        div.side-label { "관리" }
                        a.sitem.on[settings_active] href="/settings" aria-current=[settings_active.then_some("page")] {
                            (icon(ICON_GEAR)) span.st { "설정" }
                        }
                    }
                    div.work {
                        div.workbody {
                            main {
                                div.pagehead {
                                    h1.pagetitle { (title) @if let Some(n) = count { span.pcount { (n) } } }
                                    @if let Some(a) = &actions { div.pageacts { (a) } }
                                }
                                (body)
                            }
                        }
                        (status_bar(app))
                    }
                }
                nav.tabs {
                    @for n in nav.iter().filter(|n| n.mobile) {
                        a.tab.on[is_active(current, &n.path)] href=(n.path) { (icon(icon_for(&n.path))) span { (n.title) } }
                    }
                    a.tab.on[current == "/menu" || settings_active] href="/menu" { (icon(ICON_MORE)) span { "더보기" } }
                }
                script src="/static/app.js" defer {}
            }
        }
    }
    .into_string()
}

/// 상태 표시줄용 영문 상대 시각 (just now, 5 min ago, 3 h ago, 2 days ago …)
fn relative_time_en(ts: i64, now: i64) -> String {
    let d = (now - ts).max(0);
    match d {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", d / 60),
        3600..=86_399 => format!("{} h ago", d / 3600),
        86_400..=172_799 => "1 day ago".into(),
        _ => format!("{} days ago", d / 86_400),
    }
}

/// IDE 배치 하단 상태 표시줄
fn status_bar(app: &App) -> Markup {
    let st = app.indexer.status();
    let now = unix_now();
    let ok = st.sources.iter().all(|s| s.available);
    let cal = app.calendars.ids().first().map(|id| app.calendars.status(id));
    html! {
        footer.statusbar {
            @if ok {
                span.sb.ok title="원본 폴더를 모두 읽고 있습니다." { span.sdot {} "Indexing : OK" }
            } @else {
                span.sb.bad title="원본 폴더 중 일부를 읽지 못했습니다. OneDrive 동기화와 폴더 이름을 확인하십시오." { span.sdot {} "Indexing : Check source" }
            }
            span.sb { "Records : " (app.query().count(None).unwrap_or(0)) }
            span.sb { "Last indexed : " @match st.last_run { Some(t) => (relative_time_en(t, now)), None => "never" } }
            @if let Some(c) = cal {
                span.sb { "Calendar : " @match (c.error.is_some(), c.last_ok) { (true, _) => "Error", (false, Some(t)) => (relative_time_en(t, now)), _ => "Not connected" } }
            }
            span.sb { "AI : " @if app.ai.key().is_some() { "Connected" } @else { "Not set" } }
        }
    }
}

// ---------------------------------------------------------------------------
// 공통 조각
// ---------------------------------------------------------------------------

fn items(list: &[Item]) -> Markup {
    html! {
        ul.items {
            @for it in list {
                li {
                    @match &it.href {
                        Some(h) => a.item href=(h) { (item_inner(it)) },
                        None => div.item { (item_inner(it)) },
                    }
                }
            }
        }
    }
}

/// 일정 목록: 한 줄에 날짜 · 내용 · 상태
fn timeline(list: &[Item]) -> Markup {
    let row = |it: &Item| html! {
        span.when { (it.subtitle.clone().unwrap_or_default()) }
        span.what { (it.title) }
        @if let Some(b) = &it.badge { span.state { (b) } }
    };
    html! {
        ul.items.timeline {
            @for it in list {
                li {
                    @match &it.href {
                        Some(h) => a.item href=(h) { (row(it)) },
                        None => div.item { (row(it)) },
                    }
                }
            }
        }
    }
}

/// 체크 목록: 한 줄 추가 칸 + 체크 버튼 (자바스크립트 없이도 동작하는 POST 양식)
fn checklist(c: &Checklist) -> Markup {
    html! {
        div.checklist {
            @if let Some(a) = &c.add {
                form.quickadd method="post" action=(a.action) accept-charset="utf-8" {
                    @for (k, v) in &a.hidden { input type="hidden" name=(k) value=(v); }
                    input type="text" name="text" placeholder=(a.placeholder) required maxlength="300" autocomplete="off" aria-label=(a.placeholder);
                    button.btn type="submit" { "추가" }
                }
            }
            @if c.items.is_empty() {
                p.muted { (c.empty) }
            } @else {
                ul.checks {
                    @for it in &c.items {
                        li.check.done[it.done].alert[it.alert] {
                            form method="post" action=(it.action) {
                                @for (k, v) in &it.hidden { input type="hidden" name=(k) value=(v); }
                                button.tick type="submit" aria-pressed=(if it.done { "true" } else { "false" })
                                    title=(if it.done { "완료 취소" } else { "완료" }) aria-label=(format!("{} {}", it.title, if it.done { "완료 취소" } else { "완료" })) {
                                    svg.tick-mark viewBox="0 0 16 16" aria-hidden="true" { path d="M4 8.4l2.6 2.6L12 5.4" {} }
                                }
                            }
                            span.check-main {
                                span.check-title { (it.title) }
                                @if let Some(s) = &it.subtitle { span.check-sub { (s) } }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn item_inner(it: &Item) -> Markup {
    html! {
        span.item-main {
            span.item-title { (it.title) }
            @if let Some(s) = &it.subtitle { span.item-sub { (s) } }
        }
        @if let Some(b) = &it.badge { span.badge { (b) } }
    }
}

/// 대시보드 카드의 자리. 통계(숫자 하나)는 위 '통계 줄'에, 나머지는 12열 그리드에.
#[derive(Clone, Copy, PartialEq)]
enum Span {
    Stat,
    Half,
    Full,
}

fn span_of(c: &Card) -> Span {
    match &c.content {
        // 최근 장애는 장애가 없을 때(안내 글)도 목록 카드 자리에 둔다
        CardContent::Text(_) if c.href.as_deref() == Some(INCIDENT_HREF) => Span::Half,
        CardContent::Stat { .. } | CardContent::Text(_) => Span::Stat,
        CardContent::Timeline(_) => Span::Full,
        _ if c.href.as_deref() == Some("/p/t-schedule") => Span::Full,
        _ => Span::Half,
    }
}

const INCIDENT_HREF: &str = "/p/t-incident";

/// 목록형 카드에서 보여 줄 최대 항목 수. 같은 줄 카드의 높이를 맞춘다.
const CARD_LIST_MAX: usize = 5;

fn card(c: &Card, span: &str) -> Markup {
    let tone = c.tone.clone().unwrap_or_default();
    let collapsible = matches!(&c.content, CardContent::List(_) | CardContent::Timeline(_) | CardContent::Checklist(_));
    let inner = html! {
        div.card-head {
            h2.card-title { (c.title) }
            @if collapsible {
                button.fold type="button" aria-expanded="true" title="숨기기 / 보이기" { "숨기기" }
            }
        }
        @match &c.content {
            CardContent::Stat { value, label } => div.stat { strong { (value) } span { (label) } },
            CardContent::List(list) if list.is_empty() => p.card-empty { "표시할 항목이 없습니다." },
            CardContent::List(list) => (items(&list[..list.len().min(CARD_LIST_MAX)])),
            CardContent::Text(t) => p.muted { (t) },
            CardContent::Timeline(list) => (timeline(list)),
            CardContent::Checklist(cl) => (checklist(cl)),
        }
    };
    html! {
        section class=(format!("card tone-{tone} {span}")) data-card=(card_key(&c.title)) {
            @if let (Some(h), CardContent::Stat { .. }) = (&c.href, &c.content) {
                a.cardlink href=(h) { (inner) }
            } @else {
                (inner)
                @if let Some(h) = &c.href { a.more href=(h) { "더 보기" } }
            }
        }
    }
}

/// 대시보드 카드 배치: 통계 줄 + 12열 그리드(반 폭 카드는 둘씩 짝, 짝이 없으면 한 줄 전체).
fn dashboard_cards(cards: &[Card]) -> Markup {
    let stats: Vec<&Card> = cards.iter().filter(|c| span_of(c) == Span::Stat).collect();
    let mut main: Vec<&Card> = cards.iter().filter(|c| span_of(c) != Span::Stat).collect();
    // 최근 장애는 문서 작성·할 일 아래로: 끝의 반 폭 카드(최근 바뀐 문서)와 짝을 이루는 자리
    if let Some(pos) = main.iter().position(|c| c.href.as_deref() == Some(INCIDENT_HREF)) {
        let inc = main.remove(pos);
        let at = if main.last().is_some_and(|c| span_of(c) == Span::Half) { main.len() - 1 } else { main.len() };
        main.insert(at, inc);
    }
    let mut classes = vec!["s12"; main.len()];
    let mut i = 0;
    while i < main.len() {
        if span_of(main[i]) == Span::Full {
            i += 1;
            continue;
        }
        let start = i;
        while i < main.len() && span_of(main[i]) == Span::Half {
            i += 1;
        }
        let n = i - start;
        for (k, slot) in classes[start..i].iter_mut().enumerate() {
            *slot = if n % 2 == 1 && k == n - 1 { "s12" } else { "s6" };
        }
    }
    html! {
        @if !stats.is_empty() {
            div.statrow { @for c in &stats { (card(c, "sm")) } }
        }
        div.grid.dash { @for (c, cls) in main.iter().zip(classes) { (card(c, cls)) } }
    }
}

/// 카드 숨김 상태를 기억할 이름 (제목의 앞부분, 숫자 제외).
fn card_key(title: &str) -> String {
    title.split('·').next().unwrap_or(title).trim().chars().filter(|c| !c.is_ascii_digit()).collect::<String>().trim().to_string()
}

fn block(b: &Block) -> Markup {
    match b {
        Block::Heading(t) => html! { h2.section { (t) } },
        Block::Text(t) => html! { p.muted { (t) } },
        Block::Items(list) => items(list),
        Block::Chips(chips) => match chip_kind(chips) {
            ChipKind::Tabs => utabs(chips),
            ChipKind::Segment => segment(chips),
            ChipKind::Filter => filter_bar(&[FilterPart::Filter(filter_label(None, chips), chips)], None),
        },
        Block::Markdown(md) => html! { div.md data-sections { (PreEscaped(markdown::render(md))) } },
        Block::Actions(list) => html! {
            div.actions { @for (name, href) in list { a.btn href=(href) { (name) } } }
        },
        Block::Properties(props) => html! {
            dl.props { @for (k, v) in props { dt { (k) } dd { (v) } } }
        },
        Block::Notice { tone, text } => html! { div.notice class=(format!("tone-{tone}")) { (text) } },
        Block::Form(f) => form(f),
        Block::Calendar(c) => calendar(c),
        Block::Checklist(c) => checklist(c),
        Block::Grid(list) => html! {
            div.item-grid {
                @for it in list {
                    @let inner = html! {
                        span.gc-title { (it.title) }
                        @if let Some(s) = &it.subtitle { span.gc-sub { (s) } }
                        @if let Some(b) = &it.badge { span.gc-meta { (b) } }
                    };
                    @match &it.href {
                        Some(h) => a.grid-card href=(h) data-filter-text=(it.title) { (inner) },
                        None => div.grid-card { (inner) },
                    }
                }
            }
        },
    }
}

/// 화면 안 칩 묶음의 쓰임새. 플러그인은 `Block::Chips` 하나만 주므로 모양으로 가린다.
#[derive(PartialEq, Clone, Copy)]
enum ChipKind {
    /// 첫 칸이 '전체'인 좁히기 (고객사, 분류, 폴더, 태그 …)
    Filter,
    /// 화면 전환 (OneDrive 정리 탭, 할 일/완료 기록 …): 밑줄 탭
    Tabs,
    /// 2~3개짜리 보기 전환 (월간/목록, 정렬): 세그먼트 컨트롤
    Segment,
}

type Chips = [(String, String, bool)];

fn chip_kind(chips: &Chips) -> ChipKind {
    let path = |h: &str| h.split('?').next().unwrap_or("").to_string();
    if chips.first().map(|c| c.0.as_str()) == Some("전체") {
        ChipKind::Filter
    } else if chips.len() >= 4 || chips.iter().any(|c| path(&c.1) != path(&chips[0].1)) {
        ChipKind::Tabs
    } else {
        ChipKind::Segment
    }
}

/// "KCB 12" → ("KCB", Some(12))
fn split_count(label: &str) -> (&str, Option<usize>) {
    match label.rsplit_once(' ') {
        Some((name, n)) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => (name, n.parse().ok()),
        _ => (label, None),
    }
}

fn filter_label(heading: Option<&str>, chips: &Chips) -> String {
    match heading {
        Some(h) => h.to_string(),
        None if chips.iter().any(|c| c.0.starts_with('#')) => "태그".into(),
        None => "필터".into(),
    }
}

enum FilterPart<'a> {
    Filter(String, &'a Chips),
    Segment(&'a Chips),
}

struct PageHead {
    blocks: Vec<Block>,
    count: Option<usize>,
    actions: Option<Markup>,
    /// 툴바 검색 칸이 Enter 로 넘어갈 통합 검색 주소 (있으면 툴바에 검색 칸을 둔다)
    search: Option<String>,
    /// 지운 목록 제목이 있던 자리 (툴바는 이 앞에 둔다)
    list_at: Option<usize>,
}

fn is_primary_action(label: &str) -> bool {
    label.starts_with("새 ") || label.ends_with(" 추가") || label.ends_with(" 작성")
}

/// 목록 화면 공통 머리: 첫 동작 줄은 머리 오른쪽(주요 동작 하나)으로, '검색' 동작은 툴바 검색 칸으로,
/// 'XX N개' 목록 제목이 하나뿐이면 지우고 개수를 제목 옆에.
fn page_head(title: &str, blocks: &[Block]) -> PageHead {
    let mut rest: Vec<Block> = blocks.to_vec();
    let mut actions = None;
    let mut search = None;
    if let Some(Block::Actions(list)) = rest.first() {
        let list = list.clone();
        rest.remove(0);
        let mut primary = Vec::new();
        let mut other = Vec::new();
        for (l, h) in list {
            if l.contains("검색") {
                search = Some(h);
            } else if is_primary_action(&l) {
                primary.push((l, h));
            } else {
                other.push((l, h));
            }
        }
        if !primary.is_empty() || !other.is_empty() {
            actions = Some(html! {
                // '수정'은 폰에서도 보이게 (다른 보조 동작은 폰에서 숨김)
                @for (l, h) in &other { a.btn.plain.edit[l == "수정"] href=(h) { (l) } }
                @for (l, h) in &primary {
                    a.btn.primary href=(h) { svg.ico viewBox="0 0 16 16" aria-hidden="true" { path d="M8 3.5v9M3.5 8h9" {} } (l) }
                }
            });
        }
    }
    let count_of = |b: &Block| match b {
        // 제목과 같은 것을 세는 목록 제목만 ('문서 3개' ↔ '기술 문서', '장비 3개' ↔ '장비')
        Block::Heading(t) => t
            .strip_suffix('개')
            .and_then(|x| x.rsplit_once(' '))
            .filter(|(what, _)| title.ends_with(what))
            .and_then(|(_, n)| n.parse::<usize>().ok()),
        _ => None,
    };
    let counted: Vec<usize> = rest.iter().enumerate().filter(|(_, b)| count_of(b).is_some()).map(|(i, _)| i).collect();
    let mut count = None;
    let mut list_at = None;
    if counted.len() == 1 {
        count = count_of(&rest[counted[0]]);
        rest.remove(counted[0]);
        list_at = Some(counted[0]);
    }
    PageHead { blocks: rest, count, actions, search, list_at }
}

fn render_blocks(blocks: &[Block]) -> Markup {
    render_blocks_with(blocks, None, None)
}

/// 플러그인 블록을 그린다. 이어진 '제목 + 좁히기 칩'과 보기 전환은 한 줄 툴바로 묶는다.
/// `search` 가 있으면 툴바 맨 앞에 이 화면 범위의 검색 칸을 둔다.
fn render_blocks_with(blocks: &[Block], search: Option<&str>, list_at: Option<usize>) -> Markup {
    let mut out: Vec<Markup> = Vec::new();
    let mut run: Vec<FilterPart> = Vec::new();
    let mut search = search.map(str::to_string);
    let mut flush = |run: &mut Vec<FilterPart>, out: &mut Vec<Markup>, force: bool| {
        if run.is_empty() && !(force && search.is_some()) {
            return;
        }
        if search.is_some() || run.iter().any(|p| matches!(p, FilterPart::Filter(..))) {
            out.push(filter_bar(run, search.take().as_deref()));
        } else {
            for p in run.iter() {
                if let FilterPart::Segment(c) = p {
                    out.push(segment(c));
                }
            }
        }
        run.clear();
    };
    let mut i = 0;
    while i < blocks.len() {
        match (&blocks[i], blocks.get(i + 1)) {
            (Block::Heading(h), Some(Block::Chips(c))) if chip_kind(c) == ChipKind::Filter => {
                run.push(FilterPart::Filter(filter_label(Some(h), c), c));
                i += 2;
                continue;
            }
            (Block::Chips(c), _) if chip_kind(c) == ChipKind::Filter => run.push(FilterPart::Filter(filter_label(None, c), c)),
            (Block::Chips(c), _) if chip_kind(c) == ChipKind::Segment => run.push(FilterPart::Segment(c)),
            // 화면 전환 탭은 툴바보다 위에 그대로 둔다
            (b @ Block::Chips(_), _) => {
                flush(&mut run, &mut out, false);
                out.push(block(b));
            }
            (b, _) => {
                // 목록이 시작되기 전에 검색 칸이 아직 없으면 툴바를 만든다
                let listy = list_at == Some(i) || matches!(b, Block::Items(_) | Block::Grid(_) | Block::Calendar(_) | Block::Checklist(_) | Block::Heading(_));
                flush(&mut run, &mut out, listy);
                out.push(block(b));
            }
        }
        i += 1;
    }
    flush(&mut run, &mut out, true);
    html! { @for m in &out { (m) } }
}

const ICON_CHEVRON: &str = "M4 6l4 4 4-4";

/// 밑줄 탭 (화면 전환). 선택 표시줄은 app.js 가 부드럽게 옮긴다.
fn utabs(chips: &Chips) -> Markup {
    html! {
        div.utabs-wrap {
            nav.utabs role="tablist" {
                @for (label, href, on) in chips {
                    @let (name, n) = split_count(label);
                    a.utab.on[*on] href=(href) role="tab" aria-selected=(if *on { "true" } else { "false" }) {
                        (name) @if let Some(n) = n { span.cnt { (n) } }
                    }
                }
                span.uind aria-hidden="true" {}
            }
        }
    }
}

/// iOS 세그먼트 컨트롤 (2~3개 보기 전환)
fn segment(chips: &Chips) -> Markup {
    html! {
        div.segctl role="group" {
            @for (label, href, on) in chips {
                @let (name, n) = split_count(label);
                a.seg.on[*on] href=(href) aria-current=[on.then_some("true")] {
                    (name) @if let Some(n) = n { span.cnt { (n) } }
                }
            }
        }
    }
}

/// 좁히기 칩이 이만큼을 넘으면 검색되는 드롭다운으로 바꾼다 ('전체' 제외).
const FILTER_CHIP_MAX: usize = 0;

/// 고객사·분류 등 좁히기 + 보기 전환을 한 줄로.
fn filter_bar(parts: &[FilterPart], search: Option<&str>) -> Markup {
    let filters: Vec<(&String, &Chips)> = parts
        .iter()
        .filter_map(|p| if let FilterPart::Filter(l, c) = p { Some((l, *c)) } else { None })
        .collect();
    let segs: Vec<&Chips> = parts.iter().filter_map(|p| if let FilterPart::Segment(c) = p { Some(*c) } else { None }).collect();
    let active = filters.iter().any(|(_, c)| c.iter().skip(1).any(|x| x.2));
    // 초기화: 경로 + 보기 전환(view·sort·show)만 남긴다
    let reset = active.then(|| {
        let first = &filters[0].1[0].1;
        let path = first.split('?').next().unwrap_or("/").to_string();
        let keep: Vec<&str> = segs
            .iter()
            .flat_map(|c| c.iter().filter(|x| x.2))
            .filter_map(|x| x.1.split_once('?').map(|(_, q)| q))
            .flat_map(|q| q.split('&'))
            .filter(|kv| ["view=", "sort=", "show="].iter().any(|k| kv.starts_with(k)))
            .collect();
        if keep.is_empty() { path } else { format!("{path}?{}", keep.join("&")) }
    });
    html! {
        div.ftoolbar {
            div.fleft {
                @if let Some(href) = search {
                    label.tsearch {
                        svg.ico viewBox="0 0 24 24" aria-hidden="true" { path d=(ICON_SEARCH) {} }
                        input type="search" placeholder="제목·내용 검색" autocomplete="off" data-href=(href) aria-label="이 목록에서 검색";
                    }
                }
                @for (label, chips) in &filters {
                    @if chips.len() - 1 > FILTER_CHIP_MAX { (filter_drop(label, chips)) } @else { (filter_chips(label, chips)) }
                }
                @if let Some(r) = &reset { a.freset href=(r) { "필터 초기화" } }
            }
            @if !segs.is_empty() {
                div.fright { @for c in &segs { (segment(c)) } }
            }
        }
    }
}

fn filter_chips(label: &str, chips: &Chips) -> Markup {
    html! {
        div.fltgroup role="group" aria-label=(label) {
            span.flabel { (label) }
            div.fchips {
                @for (l, href, on) in chips {
                    @let (name, n) = split_count(l);
                    a.fchip.on[*on] href=(href) aria-current=[on.then_some("true")] {
                        (name) @if let Some(n) = n { span.cnt { (n) } }
                    }
                }
            }
        }
    }
}

fn filter_drop(label: &str, chips: &Chips) -> Markup {
    let all = &chips[0];
    let selected = chips.iter().skip(1).find(|c| c.2);
    let mut rest: Vec<&(String, String, bool)> = chips.iter().skip(1).collect();
    rest.sort_by_key(|c| std::cmp::Reverse(split_count(&c.0).1.unwrap_or(0)));
    let total: usize = rest.iter().filter_map(|c| split_count(&c.0).1).sum();
    html! {
        div.fdrop data-key=(label) {
            details {
                summary.fbtn.on[selected.is_some()] aria-haspopup="listbox" {
                    span.fk { (label) }
                    span.fv { (selected.map(|c| split_count(&c.0).0).unwrap_or("전체")) }
                    svg.fchev viewBox="0 0 16 16" aria-hidden="true" { path d=(ICON_CHEVRON) {} }
                }
                div.fpop {
                    div.fpop-head {
                        span.fpop-title { (label) " 선택" }
                    }
                    input.fsearch type="search" placeholder=(format!("{label} 검색 (초성 가능)")) autocomplete="off" aria-label=(format!("{label} 검색"));
                    ul.flist role="listbox" {
                        li { a.fopt.on[selected.is_none()] href=(all.1) data-name="" { span.fname { "전체" } span.cnt { (total) } } }
                        @for (l, href, on) in &rest {
                            @let (name, n) = split_count(l);
                            li { a.fopt.on[*on] href=(href) data-name=(name) { span.fname { (name) } @if let Some(n) = n { span.cnt { (n) } } } }
                        }
                    }
                    p.fnone hidden { "일치하는 항목이 없습니다." }
                }
            }
            @if selected.is_some() {
                a.fclear href=(all.1) aria-label=(format!("{label} 선택 해제")) title="선택 해제" { "✕" }
            }
        }
    }
}

/// 월 달력. 한 칸에 일정이 많으면 앞의 몇 개만 보이고 '+N'.
fn calendar(c: &ewm_core_api::CalendarView) -> Markup {
    const SHOW: usize = 6;
    html! {
        div.cal {
            div.cal-bar {
                a.btn.secondary href=(c.today_href) { "오늘" }
                a.cal-nav href=(c.prev_href) aria-label="이전 달" { "‹" }
                a.cal-nav href=(c.next_href) aria-label="다음 달" { "›" }
                strong.cal-title { (c.title) }
            }
            div.cal-grid {
                @for (i, w) in ["일", "월", "화", "수", "목", "금", "토"].iter().enumerate() {
                    div.cal-wd.sun[i == 0].sat[i == 6] { (w) }
                }
                @for (i, d) in c.days.iter().enumerate() {
                    div.cal-day.out[!d.in_month].today[d.today].sun[i % 7 == 0].sat[i % 7 == 6] {
                        div.cal-num { span { (d.day) } }
                        @for e in d.events.iter().take(SHOW) {
                            @let inner = html! {
                                @if let Some(t) = &e.time { span.cal-time { (t) } " " }
                                (e.title)
                            };
                            @match &e.href {
                                Some(h) => a.cal-ev.allday[e.time.is_none()].past[e.past] href=(h) title=(e.title) { (inner) },
                                None => div.cal-ev.allday[e.time.is_none()].past[e.past] title=(e.title) { (inner) },
                            }
                        }
                        @if d.events.len() > SHOW {
                            div.cal-more { "+" (d.events.len() - SHOW) }
                        }
                    }
                }
            }
        }
    }
}

fn form(f: &Form) -> Markup {
    // 묶음(FieldKind::Group)마다 칸을 나눈다. 첫 묶음 앞의 칸은 묶지 않는다.
    let mut groups: Vec<(Option<&FormField>, Vec<&FormField>)> = vec![(None, Vec::new())];
    let extra: Vec<&FormField> = f.fields.iter().filter(|fd| matches!(fd.kind, FieldKind::Submit(_))).collect();
    for fd in f.fields.iter().filter(|fd| !matches!(fd.kind, FieldKind::Submit(_))) {
        if matches!(fd.kind, FieldKind::Group(_)) {
            groups.push((Some(fd), Vec::new()));
        } else {
            groups.last_mut().unwrap().1.push(fd);
        }
    }
    // 긴 양식(묶음·여러 줄 칸·입력 칸 6개 이상)만 저장 버튼 줄을 아래에 고정한다.
    let visible: Vec<&FormField> = f.fields.iter().filter(|fd| !matches!(fd.kind, FieldKind::Hidden | FieldKind::Submit(_) | FieldKind::Group(_) | FieldKind::SubGroup(_))).collect();
    let long = groups.len() > 1
        || !extra.is_empty()
        || visible.len() >= 6
        || visible.iter().any(|fd| matches!(fd.kind, FieldKind::TextArea(_) | FieldKind::Code(_)));
    // 짧은 양식(칸 3개 이하, 체크 상자 없음)은 PC 에서 버튼까지 한 줄로
    let inline = !long && f.cancel.is_none() && visible.len() <= 3 && visible.iter().all(|fd| fd.kind != FieldKind::Checkbox);
    html! {
        form.form.long[long].inline[inline] method="post" action=(f.action) accept-charset="utf-8" {
            @for (head, fields) in &groups {
                @match head {
                    Some(g) => {
                        @let open = matches!(g.kind, FieldKind::Group(true));
                        @let filled = fields.iter().any(|fd| fd.kind != FieldKind::Hidden && !fd.name.ends_with("_format") && !fd.value.trim().is_empty());
                        details.fgroup open[open] {
                            summary {
                                span.fgroup-title { (g.label) }
                                @if let Some(h) = &g.help { (info_button(h)) }
                                span.filled hidden[!filled] { "작성됨" }
                                span.chev aria-hidden="true" {}
                            }
                            div.fgroup-body {
                                @if let Some(h) = &g.help { p.hint hidden { (h) } }
                                (group_fields(fields))
                            }
                        }
                    },
                    None => { (group_fields(fields)) },
                }
            }
            div.actions.form-actions.sticky[long] {
                // Enter 키는 첫 버튼(기본 저장)으로 간다
                button.btn.secondary[!extra.is_empty()] type="submit" { (f.submit) }
                @for b in &extra {
                    @if let FieldKind::Submit(v) = &b.kind {
                        @if b.name == "stay" {
                            // 저장 후 계속 작성: 화면 이동 없이 저장한다 (app.js)
                            button.btn.secondary.stay type="submit" name=(b.name) value=(v) data-stay="1" data-busy=[b.help.as_deref()] { (b.label) }
                        } @else {
                            button.btn.primary type="submit" name=(b.name) value=(v) data-busy=[b.help.as_deref()] { (b.label) }
                        }
                    }
                }
                @if let Some(c) = &f.cancel { a.btn.secondary href=(c) { "취소" } }
                @if extra.iter().any(|b| b.name == "stay") { span.save-status role="status" aria-live="polite" {} }
            }
        }
    }
}

/// 묶음 안의 칸: `SubGroup` 부터 다음 `SubGroup` 전까지를 안쪽 토글로 묶는다.
fn group_fields(fields: &[&FormField]) -> Markup {
    let mut parts: Vec<(Option<&FormField>, Vec<&FormField>)> = vec![(None, Vec::new())];
    for fd in fields {
        if matches!(fd.kind, FieldKind::SubGroup(_)) {
            parts.push((Some(fd), Vec::new()));
        } else {
            parts.last_mut().unwrap().1.push(fd);
        }
    }
    html! {
        @for (head, list) in &parts {
            @match head {
                Some(g) => {
                    @let open = matches!(g.kind, FieldKind::SubGroup(true));
                    @let filled = list.iter().any(|fd| fd.kind != FieldKind::Hidden && !fd.name.ends_with("_format") && !fd.value.trim().is_empty());
                    details.fgroup.fsub open[open] {
                        summary {
                            span.fgroup-title { (g.label) }
                            @if let Some(h) = &g.help { (info_button(h)) }
                            span.filled hidden[!filled] { "작성됨" }
                            span.chev aria-hidden="true" {}
                        }
                        div.fgroup-body {
                            @if let Some(h) = &g.help { p.hint hidden { (h) } }
                            @for fd in list { (form_field(fd)) }
                        }
                    }
                },
                None => { @for fd in list { (form_field(fd)) } },
            }
        }
    }
}

/// 설명은 늘 보이지 않고 ⓘ 를 눌렀을 때만 펼친다 (화면을 깔끔하게).
fn label_info(label: &str, help: &str) -> Markup {
    html! { span.label-row { span.label { (label) } (info_button(help)) } }
}

fn info_button(help: &str) -> Markup {
    html! { button.info type="button" title=(help) aria-label="설명 보기" aria-expanded="false" { "i" } }
}

/// 선택지 자동완성 칸 (Suggest·Choices 공통). 치면 맞는 선택지가 아래 목록에 걸러지고,
/// Tab/↓ 로 후보로 옮겨 Enter 로 넣는다. 동작은 app.js 의 combobox.
fn combo(fd: &FormField, options: &[String], multi: bool) -> Markup {
    let id = format!("ch-{}", fd.name);
    // 프로젝트명처럼 "값\u{1f}고객사" 로 온 선택지는 고객사 칸에 따라 걸러 보인다
    let mark = ewm_plugin_authoring::PROJECT_MARK;
    let paired = options.iter().any(|o| o.contains(mark));
    html! {
        span.combo {
            input type="text" name=(fd.name) value=(fd.value) required[fd.required]
                placeholder=[fd.placeholder.as_deref()] autocomplete="off" autocapitalize="off" spellcheck="false"
                role="combobox" aria-autocomplete="list" aria-expanded="false" aria-controls=(id)
                data-choices=(id) data-multi[multi] data-depends=[paired.then_some("prop_customer")];
            @if !options.is_empty() {
                ul.combo-list id=(id) role="listbox" hidden {
                    @for (i, o) in options.iter().enumerate() {
                        @let (v, c) = o.split_once(mark).unwrap_or((o.as_str(), ""));
                        li role="option" id=(format!("{id}-{i}")) tabindex="-1" data-v=(v) data-c=[paired.then_some(c)] {
                            (v)
                            @if !c.is_empty() { span.combo-sub { (c) } }
                        }
                    }
                }
            }
        }
    }
}

fn form_field(fd: &FormField) -> Markup {
    html! {
        @if fd.kind == FieldKind::Hidden {
            input type="hidden" name=(fd.name) value=(fd.value);
        } @else if fd.kind == FieldKind::Checkbox {
            label.field.check {
                input type="checkbox" name=(fd.name) value="1" checked[fd.value == "1"];
                span { (fd.label) @if let Some(h) = &fd.help { (info_button(h)) span.hint hidden { (h) } } }
            }
        } @else {
            label.field {
                @if !fd.label.is_empty() {
                    span.label-row {
                        span.label { (fd.label) @if fd.required { em.req { " *" } } }
                        @if let Some(h) = &fd.help { (info_button(h)) }
                    }
                }
                @match &fd.kind {
                    FieldKind::Text => input type="text" name=(fd.name) value=(fd.value) required[fd.required]
                        placeholder=[fd.placeholder.as_deref()] autocomplete="off";,
                    FieldKind::Date => input type="date" name=(fd.name) value=(fd.value) required[fd.required] data-today[fd.name == "date"];,
                    // 줄바꿈으로 시작하는 값은 브라우저가 첫 줄바꿈을 버리므로 하나 더 넣는다
                    FieldKind::TextArea(rows) => textarea name=(fd.name) rows=(rows) required[fd.required]
                        placeholder=[fd.placeholder.as_deref()] { (if fd.value.starts_with('\n') { "\n" } else { "" }) (fd.value) },
                    FieldKind::Code(rows) => textarea.code name=(fd.name) rows=(rows) required[fd.required]
                        placeholder=[fd.placeholder.as_deref()]
                        spellcheck="false" autocapitalize="off" autocorrect="off" { (if fd.value.starts_with('\n') { "\n" } else { "" }) (fd.value) },
                    FieldKind::Suggest(opts) => (combo(fd, opts, false)),
                    FieldKind::Select(opts) => select name=(fd.name) required[fd.required] {
                        @for (v, l) in opts { option value=(v) selected[*v == fd.value] { (l) } }
                    },
                    FieldKind::Choices { options, multi } => (combo(fd, options, *multi)),
                    FieldKind::Hidden | FieldKind::Checkbox | FieldKind::Group(_) | FieldKind::SubGroup(_) | FieldKind::Submit(_) => {},
                }
                @if let Some(h) = &fd.help {
                    // 제목이 없는 칸(본문 섹션 등)은 설명을 숨기지 않고 짧게 보인다
                    @if fd.label.is_empty() { span.help { (h) } } @else { span.hint hidden { (h) } }
                }
            }
        }
    }
}

/// `\u{1}`…`\u{2}` 로 표시된 강조 구간을 `<mark>` 로 바꾼다.
fn highlight(s: &str) -> Markup {
    let mut out = String::new();
    for ch in s.chars() {
        match ch {
            '\u{1}' => out.push_str("<mark>"),
            '\u{2}' => out.push_str("</mark>"),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    // 짝이 맞지 않는 강조 닫기
    let opens = out.matches("<mark>").count();
    let closes = out.matches("</mark>").count();
    for _ in closes..opens {
        out.push_str("</mark>");
    }
    PreEscaped(out)
}

fn search_form(q: &str, kind: &str, autofocus: bool) -> Markup {
    html! {
        form.searchbar action="/search" method="get" role="search" {
            input #q type="search" name="q" value=(q) placeholder="명령어, 문서, 태그를 입력하십시오"
                autocomplete="off" autocapitalize="off" spellcheck="false" autofocus[autofocus];
            @if !kind.is_empty() { input type="hidden" name="kind" value=(kind); }
            button type="submit" { "검색" }
        }
    }
}

// ---------------------------------------------------------------------------
// 화면
// ---------------------------------------------------------------------------

pub fn dashboard(app: &App) -> String {
    let q = app.query();
    let mut cards = Vec::new();
    for (_, provider) in &app.registry.dashboard_cards {
        let c = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| provider.card(q))) {
            Ok(Ok(c)) => c,
            Ok(Err(e)) => error_card(&e.to_string()),
            Err(_) => error_card("카드를 만드는 중 오류"),
        };
        cards.push(c);
    }
    let body = html! {
        (search_form("", "", false))
        (dashboard_cards(&cards))
    };
    layout(app, "/", "대시보드", body)
}

fn error_card(msg: &str) -> Card {
    Card { title: "오류".into(), content: CardContent::Text(msg.into()), href: None, tone: Some("critical".into()) }
}

pub fn search_page(app: &App, p: &SearchParams) -> String {
    let body = html! {
        (search_form(&p.q, &p.kind, true))
        div #results { (search_results(app, p)) }
    };
    let title = if p.q.is_empty() { "통합 검색".to_string() } else { format!("{} - 검색", p.q) };
    layout(app, "/search", &title, body)
}

pub fn search_results(app: &App, p: &SearchParams) -> Markup {
    let q = p.q.trim();
    if q.is_empty() {
        return search_help();
    }
    let tabs: Vec<_> = app.registry.kinds.iter().filter(|k| k.search_tab).collect();
    let kind = (!p.kind.is_empty()).then_some(p.kind.as_str());
    let hits = match crate::app::search(app, q, kind, 100) {
        Ok(h) => h,
        Err(e) => return html! { p.error { "검색 오류: " (e) } },
    };
    let counts: Vec<(String, String, usize)> = tabs
        .iter()
        .map(|k| {
            let n = crate::app::search(app, q, Some(&k.kind), 200).map(|h| h.len()).unwrap_or(0);
            (k.kind.clone(), k.label.clone(), n)
        })
        .collect();
    let total: usize = counts.iter().map(|c| c.2).sum();
    let qenc = url_encode(q);
    html! {
        div.utabs-wrap {
            nav.utabs.tabs-kind role="tablist" {
                a.utab.on[kind.is_none()] href=(format!("/search?q={qenc}")) data-kind="" { "전체" span.cnt { (total) } }
                @for (k, label, n) in &counts {
                    a.utab.on[kind == Some(k.as_str())] href=(format!("/search?q={qenc}&kind={k}")) data-kind=(k) { (label) span.cnt { (n) } }
                }
                span.uind aria-hidden="true" {}
            }
        }
        @if hits.is_empty() {
            p.muted { "검색 결과가 없습니다. 검색어를 줄이거나 다른 표현으로 검색하십시오." }
        }
        ul.hits {
            @for h in &hits {
                @let info = app.registry.kind(&h.record.kind);
                @let href = info.map(|i| i.detail_href.replace("{uid}", &url_encode(&h.record.uid)));
                @let label = info.map(|i| i.label.clone()).unwrap_or_else(|| h.record.kind.clone());
                li.hit {
                    a href=(href.unwrap_or_else(|| "#".into())) {
                        div.hit-head {
                            span.kind class=(format!("k-{}", h.record.kind)) { (label) }
                            span.hit-title { (h.record.title) }
                        }
                        @if h.record.kind == "command" {
                            pre.snippet { code { (highlight(&h.snippet)) } }
                        } @else {
                            p.snippet { (highlight(&h.snippet)) }
                        }
                        div.hit-meta {
                            @if let Some(t) = h.record.fields.get("doc_title") { span { (t) } }
                            span { (h.record.source.path) }
                            @for t in h.record.tags.iter().take(4) { span.tag { "#" (t) } }
                        }
                    }
                }
            }
        }
    }
}

fn search_help() -> Markup {
    const TIPS: &[(&str, &str)] = &[
        ("grub2 mkconfig", "입력한 단어를 모두 포함하는 항목을 검색합니다."),
        ("\"link down\"", "큰따옴표로 묶은 구문과 정확히 일치하는 항목을 검색합니다."),
        ("tag:rhel", "지정한 태그가 설정된 항목으로 검색 범위를 한정합니다."),
        ("kind:command", "지정한 유형(doc, command)의 항목만 검색합니다."),
        ("vendor:HPE", "문서 속성 값으로 검색 범위를 한정합니다. 고객사 등 다른 속성도 동일한 방식으로 지정할 수 있습니다."),
    ];
    html! {
        div.help {
            h2.section { "검색 방법 안내" }
            dl.tips {
                @for (code, desc) in TIPS { dt { code { (code) } } dd { (desc) } }
            }
            p.tips-note { "한 글자 또는 두 글자 검색어도 사용할 수 있습니다. 단, 검색 속도가 다소 저하될 수 있습니다." }
        }
    }
}

pub fn plugin_page(app: &App, page: &str, row_kind: Option<&str>, view: Result<PageView, String>) -> String {
    let current = app
        .registry
        .menus
        .iter()
        .find(|m| m.path == format!("/p/{page}"))
        .map(|m| m.path.clone())
        .unwrap_or_else(|| match (page, row_kind) {
            // 표의 행은 그 표 메뉴에, 문서·명령어 상세는 기술 문서 메뉴에 속한다.
            ("row", Some(k)) => format!("/p/t-{k}"),
            ("todo-log", _) => "/p/todo".into(),
            ("doc", Some("workdoc")) => "/p/workdocs".into(),
            _ => "/p/docs".into(),
        });
    match view {
        Ok(v) => {
            let h = page_head(&v.title, &v.blocks);
            let body = render_blocks_with(&h.blocks, h.search.as_deref(), h.list_at);
            layout_head(app, &current, &v.title, h.count, h.actions, body)
        }
        Err(e) => layout(app, &current, "오류", html! { p.error { (e) } }),
    }
}

pub fn action_page(app: &App, view: Result<PageView, String>) -> String {
    match view {
        Ok(v) => {
            let body = render_blocks(&v.blocks);
            layout(app, "", &v.title, body)
        }
        Err(e) => layout(app, "", "오류", html! { p.error { (e) } }),
    }
}

/// 휴대폰용 전체 메뉴.
pub fn menu(app: &App) -> String {
    let mut list: Vec<Item> = nav_items(app)
        .into_iter()
        .map(|n| Item { title: n.title, subtitle: None, href: Some(n.path), badge: None })
        .collect();
    list.push(Item { title: "설정".into(), subtitle: None, href: Some("/settings".into()), badge: None });
    layout(app, "/menu", "메뉴", items(&list))
}

pub fn not_found(app: &App) -> String {
    layout(app, "", "페이지 없음", html! { p.muted { "주소를 확인하십시오." } a.btn href="/" { "대시보드로" } })
}

pub fn settings(
    app: &App,
    cal_msg: Option<&str>,
    slack_msg: Option<&str>,
    choice_msg: Option<&str>,
    ai_msg: Option<&str>,
    theme_msg: Option<&str>,
) -> String {
    let st = app.indexer.status();
    let now = unix_now();
    let body = html! {
        (theme_section(app, theme_msg))
        h2.section { "원본 폴더" }
        @if app.cfg.sources.is_empty() {
            p.error { "설정 파일에 원본(sources)이 없습니다." }
        }
        div.table-wrap {
            table {
                thead { tr { th { "ID" } th { "어댑터" } th { "경로" } th { "상태" } th { "파일" } } }
                tbody {
                    @for s in &app.cfg.sources {
                        @let ss = st.sources.iter().find(|x| x.id == s.id);
                        tr {
                            td { (s.id) }
                            td { (s.adapter) }
                            td.path { (s.path.display()) }
                            td {
                                @match ss {
                                    Some(x) if x.available => span.ok { "정상" },
                                    Some(_) => span.bad { "폴더 없음" },
                                    None => span.muted { "확인 전" },
                                }
                            }
                            td { (ss.map(|x| x.files).unwrap_or(0)) }
                        }
                    }
                }
            }
        }

        @if !app.calendars.ids().is_empty() {
            h2.section #calendar { "구글 캘린더 (작업 일정)" }
            @if let Some(m) = cal_msg { div.notice class=(if m.starts_with("오류") { "tone-critical" } else { "tone-ok" }) { (m) } }
            @for id in app.calendars.ids() {
                @let st = app.calendars.status(&id);
                @let url = app.calendars.url(&id);
                div.form {
                    dl.props {
                        dt { "연결" }
                        dd {
                            @if let Some(u) = &url {
                                span.ok { "연결됨" } " " span.path { (crate::calendar::mask(u)) }
                            } @else {
                                span.muted { "주소 없음" }
                            }
                        }
                        dt { "마지막 가져오기" }
                        dd { @match st.last_ok { Some(t) => (relative_time(t, now)), None => "아직 없음" } }
                        @if let Some(e) = &st.error { dt { "오류" } dd.bad { (e) } }
                        dt { "일정" } dd { (app.query().count(Some("schedule")).unwrap_or(0)) "개 (반복 일정은 날짜마다)" }
                    }
                    form method="post" action="/settings/calendar" {
                        input type="hidden" name="id" value=(id);
                        input type="hidden" name="op" value="save";
                        label.field {
                            (label_info("iCal 형식의 비공개 주소", "구글 캘린더 → 설정 → 해당 캘린더 → 캘린더 통합 → 'iCal 형식의 비공개 주소'. 이 Mac mini에만 저장됩니다."))
                            input type="password" name="url" placeholder="https://calendar.google.com/calendar/ical/…/private-…/basic.ics" autocomplete="off" required;
                            span.hint hidden { "구글 캘린더 → 설정 → 해당 캘린더 → 캘린더 통합 → 'iCal 형식의 비공개 주소'. 이 Mac mini에만 저장됩니다." }
                        }
                        div.actions { button.btn type="submit" { "저장하고 가져오기" } }
                    }
                    @if url.is_some() {
                        div.actions {
                            form method="post" action="/settings/calendar" {
                                input type="hidden" name="id" value=(id); input type="hidden" name="op" value="fetch";
                                button.btn.secondary type="submit" { "지금 가져오기" }
                            }
                            form method="post" action="/settings/calendar" onsubmit="return confirm('캘린더 연결을 해제하시겠습니까? 저장된 주소가 삭제됩니다.')" {
                                input type="hidden" name="id" value=(id); input type="hidden" name="op" value="remove";
                                button.btn.secondary type="submit" { "연결 해제" }
                            }
                        }
                    }
                }
            }
        }

        (slack_section(app, slack_msg, now))
        (ai_section(app, ai_msg))
        (choices_section(app, choice_msg))

        h2.section { "Indexing" }
        dl.props {
            dt { "최근 실행" }
            dd { @match st.last_run { Some(t) => { (relative_time(t, now)) " (" (st.last_duration_ms) "ms)" }, None => "실행 이력 없음" } }
            dt { "자동 갱신 주기" } dd { (app.cfg.index.rescan_seconds) "초" }
            dt { "검색 데이터베이스" } dd.path { (app.cfg.db_path().display()) }
            dt { "레코드 수" } dd { (app.query().count(None).unwrap_or(0)) "개" }
        }
        div.actions {
            form method="post" action="/settings/reindex" { button.btn type="submit" { "즉시 갱신" } }
            form method="post" action="/settings/reindex" onsubmit="return confirm('검색 데이터베이스를 처음부터 다시 생성합니다. 원본 파일은 변경되지 않습니다.')" {
                input type="hidden" name="full" value="1";
                button.btn.secondary type="submit" { "검색 데이터베이스 재구축" }
            }
        }
        @if !st.warnings.is_empty() {
            h3 { "경고 " (st.warnings.len()) "건" }
            ul.warnings { @for w in &st.warnings { li { (w) } } }
        }

        h2.section { "플러그인" }
        div.table-wrap {
            table {
                thead { tr { th { "ID" } th { "이름" } th { "버전" } th { "필요 API" } th { "상태" } } }
                tbody {
                    @for p in &app.plugins {
                        tr {
                            td { (p.id) } td { (p.name) } td { (p.version) } td { (p.requires_api) }
                            td {
                                @match &p.state {
                                    PluginState::Enabled => span.ok { "켜짐" },
                                    PluginState::Disabled => span.muted { "꺼짐 (설정)" },
                                    PluginState::Incompatible => span.bad { "버전 안 맞음" },
                                    PluginState::Failed(e) => span.bad { "오류: " (e) },
                                }
                            }
                        }
                    }
                }
            }
        }

        h2.section { "정보" }
        dl.props {
            dt { "프로그램 버전" } dd { (env!("CARGO_PKG_VERSION")) }
            dt { "코어 API" } dd { (CORE_API_VERSION) }
            dt { "설정 파일" } dd.path { (app.config_path.display()) }
            dt { "서버 주소" } dd { (app.cfg.server.bind) ":" (app.cfg.server.port) }
        }
        p.lead { "원본 파일(Obsidian, Excel)은 읽기만 합니다. 검색 데이터베이스는 언제든 재구축할 수 있습니다." }
    };
    layout(app, "/settings", "설정", body)
}

fn theme_section(app: &App, msg: Option<&str>) -> Markup {
    let cur = app.theme.get();
    html! {
        div.mode-line #theme {
            span.mode-title { "화면 모드" }
            form.mode-form method="post" action="/settings/theme" {
                div.segctl.seg-radio role="radiogroup" aria-label="화면 모드" {
                    @for (id, label) in crate::theme::MODES {
                        label.seg.on[*id == cur.mode] { input type="radio" name="mode" value=(id) checked[*id == cur.mode]; (label) }
                    }
                }
                noscript { button.btn.secondary type="submit" { "적용" } }
            }
        }
        @if let Some(m) = msg { div.notice class=(if m.starts_with("오류") { "tone-critical" } else { "tone-ok" }) { (m) } }
    }
}

fn ai_section(app: &App, msg: Option<&str>) -> Markup {
    let key = app.ai.key();
    let model = app.ai.model();
    html! {
        h2.section #ai { "AI 정리 (OpenAI)" }
        p.lead { "'AI 정리 요청'을 누를 때에만 문서 본문을 OpenAI로 전송합니다. 사용량에 따라 요금이 부과됩니다." }
        @if let Some(m) = msg { div.notice class=(if m.starts_with("오류") { "tone-critical" } else { "tone-ok" }) { (m) } }
        div.form {
            dl.props {
                dt { "API 키" }
                dd { @match &key { Some(k) => { span.ok { "저장됨" } " " span.path { (crate::ai::mask(k)) } }, None => span.muted { "없음" } } }
                dt { "모델" } dd { span.path { (model) } }
            }
            form method="post" action="/settings/ai" {
                input type="hidden" name="op" value="key";
                label.field {
                    (label_info("OpenAI API 키", "platform.openai.com → API keys 에서 발급한 키를 입력하십시오. 이 Mac mini에만 저장됩니다."))
                    input type="password" name="key" placeholder="sk-…" autocomplete="off" required;
                    span.hint hidden { "platform.openai.com → API keys 에서 발급한 키를 입력하십시오. 이 Mac mini에만 저장됩니다." }
                }
                div.actions { button.btn type="submit" { "키 저장" } }
            }
            form method="post" action="/settings/ai" {
                input type="hidden" name="op" value="model";
                label.field {
                    (label_info("모델", "연결 테스트에서 사용 가능한 모델 목록을 확인할 수 있습니다."))
                    input type="text" name="model" value=(model) autocomplete="off" autocapitalize="off" required;
                    span.hint hidden { "연결 테스트에서 사용 가능한 모델 목록을 확인할 수 있습니다." }
                }
                div.actions { button.btn.secondary type="submit" { "모델 저장" } }
            }
            @if key.is_some() {
                div.actions {
                    form method="post" action="/settings/ai" {
                        input type="hidden" name="op" value="test";
                        button.btn.secondary type="submit" { "연결 테스트" }
                    }
                    form method="post" action="/settings/ai" onsubmit="return confirm('저장된 OpenAI API 키를 삭제하시겠습니까?')" {
                        input type="hidden" name="op" value="remove";
                        button.btn.secondary type="submit" { "키 삭제" }
                    }
                }
            }
        }
    }
}

/// 설정 화면이 fetch 로 보낸 선택지 요청의 응답: 선택지 관리 부분만
pub fn choices_fragment(app: &App, msg: &str) -> String {
    choices_section(app, Some(msg)).into_string()
}

fn choices_section(app: &App, msg: Option<&str>) -> Markup {
    use crate::choices::{product_rows, SORT_MODES, TABLE_FIELDS};
    let map = app.sorted_choices();
    let remove_form = |key: &str, v: &str, shown: &str| -> Markup {
        html! {
            form.chip-form method="post" action="/settings/choices" {
                input type="hidden" name="op" value="remove";
                input type="hidden" name="field" value=(key);
                input type="hidden" name="value" value=(v);
                span.chip data-v=(v) tabindex="0" {
                    (shown)
                    button.chip-x type="submit" title="삭제" aria-label=(format!("{v} 삭제")) { "×" }
                }
            }
        }
    };
    html! {
        h2.section #choices { "선택지 관리 (문서 작성)" }
        p.lead { "문서 작성 시 입력한 글자와 일치하는 선택지가 아래 순서대로 표시됩니다. 고객사·장비·태그는 등록된 값도 함께 표시됩니다." }
        @if let Some(m) = msg { div.notice.choice-msg class=(if m.starts_with("오류") { "tone-critical" } else { "tone-ok" }) { (m) } }
        @for (key, label) in ewm_plugin_authoring::CHOICE_FIELDS {
            @let list = map.get(*key).cloned().unwrap_or_default();
            @let mode = app.choices.sort_mode(key);
            @let manual = mode == "manual";
            @let table = TABLE_FIELDS.contains(key);
            @let proj = *key == "project";
            @let (row_word, item_word) = if proj { ("고객사", "프로젝트") } else { ("제품 이름", "버전") };
            details.fgroup.choice-admin id=(format!("choice-{key}")) data-field=(key) data-sort=(mode) {
                summary { span.fgroup-title { (label) } span.count { (list.len()) "개" } span.chev aria-hidden="true" {} }
                div.fgroup-body {
                    form.choice-sort method="post" action="/settings/choices" {
                        input type="hidden" name="op" value="sort";
                        input type="hidden" name="field" value=(key);
                        span.choice-sort-label { "정렬" }
                        div.segctl role="group" aria-label="정렬 방식" {
                            @for (m, n) in SORT_MODES {
                                button.seg.on[mode == *m] type="submit" name="mode" value=(m) aria-pressed=(if mode == *m { "true" } else { "false" }) { (n) }
                            }
                        }
                        @if manual { span.choice-sort-hint { "⋮⋮ 를 끌거나 Alt+↑↓ 로 순서를 바꿉니다." } }
                        @else if mode == "usage" { span.choice-sort-hint { "문서·표·일정에 사용된 횟수가 많은 순서입니다." } }
                        @else if proj { span.choice-sort-hint { "고객사 이름순, 프로젝트 이름순입니다. 고객사를 고르면 작성 화면에 그 고객사의 프로젝트만 표시됩니다." } }
                        @else if table { span.choice-sort-hint { "제품 이름순, 버전은 최신 버전 먼저입니다." } }
                    }
                    @if list.is_empty() { p.muted { "직접 추가한 선택지가 없습니다." } }
                    @if table {
                        div.pv-table {
                            @for (product, vers) in product_rows(key, &list) {
                                @let shown = if product.is_empty() { "고객사 미지정".to_string() } else { product.clone() };
                                div.pv-row data-product=(product) tabindex=[manual.then_some("0")] {
                                    @if manual { span.pv-handle aria-hidden="true" title="끌어서 순서 변경" { "⋮⋮" } }
                                    span.pv-name.muted[product.is_empty()] { (shown) }
                                    div.pv-vers {
                                        @for (ver, full) in &vers {
                                            (remove_form(key, full, ver.as_deref().unwrap_or("(버전 없음)")))
                                        }
                                        form.pv-add method="post" action="/settings/choices" {
                                            input type="hidden" name="op" value="add";
                                            input type="hidden" name="field" value=(key);
                                            input type="hidden" name="product" value=(product);
                                            input.pv-add-input type="text" name="version" placeholder=(item_word) autocomplete="off" required aria-label=(format!("{shown} {item_word} 추가"));
                                            button.pv-plus type="button" title=(format!("{shown}에 {item_word} 추가")) aria-label=(format!("{shown}에 {item_word} 추가")) { "+" }
                                        }
                                    }
                                }
                            }
                        }
                        form.inline-add.pv-new.proj[proj] method="post" action="/settings/choices" {
                            input type="hidden" name="op" value="add";
                            input type="hidden" name="field" value=(key);
                            input type="text" name="product" placeholder=(row_word) autocomplete="off" required[!proj];
                            input type="text" name="version" placeholder=(item_word) autocomplete="off" required[proj];
                            button.btn.secondary type="submit" { "추가" }
                        }
                    } @else {
                        div.choice-list {
                            @for v in &list { (remove_form(key, v, v)) }
                        }
                        form.inline-add method="post" action="/settings/choices" {
                            input type="hidden" name="op" value="add";
                            input type="hidden" name="field" value=(key);
                            input type="text" name="value" placeholder="추가할 선택지 (쉼표로 구분하여 여러 개)" autocomplete="off" required;
                            button.btn.secondary type="submit" { "추가" }
                        }
                    }
                    form method="post" action="/settings/choices" onsubmit="return confirm('이 항목의 선택지를 기본값으로 복원하시겠습니까?')" {
                        input type="hidden" name="op" value="reset";
                        input type="hidden" name="field" value=(key);
                        button.linkish type="submit" { "기본값으로 복원" }
                    }
                }
            }
        }
    }
}

fn slack_section(app: &App, msg: Option<&str>, now: i64) -> Markup {
    let url = app.slack.url();
    let s = app.slack.settings();
    let st = app.slack.status();
    let open = ewm_plugin_todo::open_todos(app.query()).map(|v| v.len()).unwrap_or(0);
    html! {
        h2.section #slack { "Slack 알림 (할 일)" }
        @if let Some(m) = msg { div.notice class=(if m.starts_with("오류") { "tone-critical" } else { "tone-ok" }) { (m) } }
        div.form {
            dl.props {
                dt { "연결" }
                dd {
                    @if let Some(u) = &url { span.ok { "연결됨" } " " span.path { (crate::notify::mask(u)) } }
                    @else { span.muted { "주소 없음" } }
                }
                dt { "보내는 때" } dd { (if s.daily { "매일" } else { "평일(월~금)" }) " " (s.time_str()) " (한국 시간)" }
                dt { "지금 안 끝난 할 일" } dd { (open) "개" @if open == 0 { span.muted { " (0건이면 발송하지 않습니다)" } } }
                dt { "마지막으로 보냄" } dd { @match s.last_sent { Some(t) => (relative_time(t, now)), None => "아직 없음" } }
                @if let Some(n) = &st.note { dt { "최근 결과" } dd { (n) } }
                @if let Some(e) = &st.error { dt { "오류" } dd.bad { (e) } }
            }
            form method="post" action="/settings/slack" {
                input type="hidden" name="op" value="url";
                label.field {
                    (label_info("Slack Incoming Webhook 주소", "Slack → 앱 'Incoming Webhooks' → 채널을 선택하여 생성한 웹후크 주소. 이 Mac mini에만 저장됩니다."))
                    input type="password" name="url" placeholder="https://hooks.slack.com/services/…" autocomplete="off" required;
                    span.hint hidden { "Slack → 앱 'Incoming Webhooks' → 채널을 선택하여 생성한 웹후크 주소. 이 Mac mini에만 저장됩니다." }
                }
                div.actions { button.btn type="submit" { "주소 저장" } }
            }
            form method="post" action="/settings/slack" {
                input type="hidden" name="op" value="schedule";
                label.field {
                    (label_info("보내는 시각", "메시지 끝의 'EWM 할 일 열기' 링크. 비워 두면 링크를 포함하지 않습니다."))
                    input type="time" name="time" value=(s.time_str()) required;
                }
                label.field {
                    span.label { "요일" }
                    select name="days" {
                        option value="weekdays" selected[!s.daily] { "평일(월~금)" }
                        option value="daily" selected[s.daily] { "매일" }
                    }
                }
                label.field {
                    span.label { "메시지 속 링크 주소" }
                    input type="text" name="link" value=(s.link) placeholder="https://<기기 이름>.ts.net" autocomplete="off";
                    span.hint hidden { "메시지 끝의 'EWM 할 일 열기' 링크. 비워 두면 링크를 포함하지 않습니다." }
                }
                div.actions { button.btn.secondary type="submit" { "시각 저장" } }
            }
            @if url.is_some() {
                div.actions {
                    form method="post" action="/settings/slack" {
                        input type="hidden" name="op" value="test";
                        button.btn.secondary type="submit" { "테스트 보내기" }
                    }
                    form method="post" action="/settings/slack" onsubmit="return confirm('Slack 연결을 해제하시겠습니까? 저장된 웹후크 주소가 삭제됩니다.')" {
                        input type="hidden" name="op" value="remove";
                        button.btn.secondary type="submit" { "연결 해제" }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_escapes_and_marks() {
        let m = highlight("a <b> \u{1}grub\u{2} & \u{1}open");
        assert_eq!(m.into_string(), "a &lt;b&gt; <mark>grub</mark> &amp; <mark>open</mark>");
    }
}
