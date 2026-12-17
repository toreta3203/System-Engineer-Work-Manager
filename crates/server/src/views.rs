//! 화면(HTML). 플러그인이 돌려준 화면 조각을 여기서 HTML로 바꾼다.

use ewm_core::plugins::PluginState;
use ewm_core_api::{
    relative_time, unix_now, url_encode, Block, Card, CardContent, Checklist, FieldKind, Form, FormField, Item, PageView, CORE_API_VERSION,
};
use maud::{html, Markup, PreEscaped, DOCTYPE};

use crate::app::{App, SearchParams};
use crate::markdown;

const ICON_HOME: &str = "M3 10.5 12 3l9 7.5V21h-6v-6H9v6H3z";
const ICON_SEARCH: &str = "M10.5 3a7.5 7.5 0 0 1 5.9 12.1l4.8 4.8-1.4 1.4-4.8-4.8A7.5 7.5 0 1 1 10.5 3zm0 2a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11z";
const ICON_DOC: &str = "M6 2h8l6 6v14H6zm7 1.5V9h5.5M9 13h8M9 17h8";
const ICON_SERVER: &str = "M4 4h16v6H4zm0 10h16v6H4zM7 7h.01M7 17h.01";
const ICON_CAL: &str = "M4 6h16v15H4zM4 10h16M8 3v5M16 3v5";
const ICON_ALERT: &str = "M12 3 2 20h20zM12 10v5M12 18h.01";
const ICON_TODO: &str = "M4 4h16v16H4zM8 12l3 3 5-6";
const ICON_FOLDER: &str = "M3 6h6l2 2h10v11H3zM3 10h18";
const ICON_PANEL: &str = "M3 4h18v16H3zM15 4v16";
const ICON_MORE: &str = "M4 6h16M4 12h16M4 18h16";
const ICON_GEAR: &str = "M12 8a4 4 0 1 1 0 8 4 4 0 0 1 0-8zm8.4 5.5-1.9-.3a6.6 6.6 0 0 1-.6 1.5l1.1 1.6-1.6 1.6-1.6-1.1c-.5.3-1 .5-1.5.6l-.3 1.9h-2.2l-.3-1.9a6.6 6.6 0 0 1-1.5-.6l-1.6 1.1-1.6-1.6 1.1-1.6a6.6 6.6 0 0 1-.6-1.5l-1.9-.3v-2.2l1.9-.3c.1-.5.3-1 .6-1.5L5.1 7.3l1.6-1.6 1.6 1.1c.5-.3 1-.5 1.5-.6l.3-1.9h2.2l.3 1.9c.5.1 1 .3 1.5.6l1.6-1.1 1.6 1.6-1.1 1.6c.3.5.5 1 .6 1.5l1.9.3z";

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
    let nav = nav_items(app);
    let settings_active = is_active(current, "/settings");
    html! {
        (DOCTYPE)
        @let tc = app.theme.get();
        @let th = tc.theme();
        @let ide = th.layout == "ide";
        html lang="ko" data-theme=(th.id) data-mode=(tc.mode) data-layout=(th.layout) {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover";
                @match tc.mode.as_str() {
                    "light" => meta name="theme-color" content=(th.light.nav);,
                    "dark" => meta name="theme-color" content=(th.dark.nav);,
                    _ => {
                        meta name="theme-color" media="(prefers-color-scheme: light)" content=(th.light.nav);
                        meta name="theme-color" media="(prefers-color-scheme: dark)" content=(th.dark.nav);
                    }
                }
                meta name="apple-mobile-web-app-capable" content="yes";
                meta name="mobile-web-app-capable" content="yes";
                meta name="apple-mobile-web-app-status-bar-style" content="black-translucent";
                meta name="apple-mobile-web-app-title" content="업무 관리";
                link rel="manifest" href="/manifest.webmanifest";
                link rel="apple-touch-icon" href="/apple-touch-icon.png";
                link rel="icon" href="/icons/icon-192.png";
                link rel="stylesheet" href="/static/app.css";
                link rel="stylesheet" href="/static/themes.css";
                title { (title) " · 업무 관리" }
            }
            body {
                @if ide {
                    div.shell.ide {
                        nav.rail aria-label="바로 가기" {
                            a.rail-mark href="/" title="대시보드" { "업" }
                            @for n in &nav {
                                a.rail-btn.on[is_active(current, &n.path)] href=(n.path) title=(n.title) aria-label=(n.title) { (icon(icon_for(&n.path))) }
                            }
                            span.rail-gap {}
                            a.rail-btn.on[settings_active] href="/settings" title="설정" aria-label="설정" { (icon(ICON_GEAR)) }
                        }
                        nav.side {
                            form.side-search method="get" action="/search" role="search" {
                                (icon(ICON_SEARCH))
                                input type="search" name="q" placeholder="검색" aria-label="검색";
                            }
                            div.side-label { "메뉴" }
                            @for n in &nav {
                                a.sitem.on[is_active(current, &n.path)] href=(n.path) {
                                    span.st { (n.title) }
                                    span.ss { (nav_sub(app, &n.path)) }
                                }
                            }
                            div.side-label { "관리" }
                            a.sitem.on[settings_active] href="/settings" { span.st { "설정" } span.ss { "색상 · 연결 · 색인" } }
                        }
                        div.work {
                            div.tabbar data-current=(current) data-title=(title) {
                                div.tabs-open {
                                    a.wtab.on href=(current) { span.dot {} span.tt { (title) } }
                                }
                                a.wtab-add href="/a/doc-new" title="새 기술 문서" aria-label="새 기술 문서" { "+" }
                                button.aux-toggle type="button" title="보조 패널" aria-label="보조 패널 열기·닫기" { (icon(ICON_PANEL)) }
                            }
                            div.workbody {
                                main {
                                    @if current != "/search" && current != "/" {
                                        form.prompt method="get" action="/search" role="search" {
                                            span.pr aria-hidden="true" { ">" }
                                            input type="search" name="q" placeholder="검색어를 입력하십시오" aria-label="검색";
                                        }
                                    }
                                    h1.pagetitle { (title) }
                                    (body)
                                }
                                aside.aux aria-label="보조 패널" {
                                    div.aux-head { "이 화면" }
                                    nav.aux-toc {}
                                    div.aux-head { "바로 가기" }
                                    a.aux-link href="/a/doc-new" { "새 기술 문서" }
                                    a.aux-link href="/p/todo" { "할 일" }
                                    a.aux-link href="/search" { "통합 검색" }
                                }
                            }
                            (status_bar(app, th.name))
                        }
                    }
                } @else {
                div.shell {
                    nav.side {
                        a.brand href="/" { "업무 관리" }
                        @for n in &nav {
                            a.navlink.on[is_active(current, &n.path)] href=(n.path) { (icon(icon_for(&n.path))) span { (n.title) } }
                        }
                        a.navlink.on[settings_active] href="/settings" { (icon(ICON_GEAR)) span { "설정" } }
                    }
                    main {
                        h1.pagetitle { (title) }
                        (body)
                    }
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

/// IDE 배치 사이드바 항목 아래 보조줄
fn nav_sub(app: &App, path: &str) -> String {
    let n = |k: &str| app.query().count(Some(k)).unwrap_or(0);
    match path {
        "/" => "오늘 요약".into(),
        "/search" => "문서 · 명령어 · 일정".into(),
        "/p/docs" => format!("문서 {}개", n("doc")),
        "/p/todo" => format!("할 일 {}개", n("todo")),
        "/p/t-device" => format!("장비 {}대", n("device")),
        "/p/t-schedule" => format!("일정 {}개", n("schedule")),
        "/p/t-incident" => format!("장애 {}건", n("incident")),
        "/p/org" => "OneDrive 자동 분류".into(),
        p => p.to_string(),
    }
}

/// IDE 배치 하단 상태 표시줄
fn status_bar(app: &App, theme_name: &str) -> Markup {
    let st = app.indexer.status();
    let now = unix_now();
    let ok = st.sources.iter().all(|s| s.available);
    let cal = app.calendars.ids().first().map(|id| app.calendars.status(id));
    html! {
        footer.statusbar {
            span.sb.ok[ok].bad[!ok] { span.sdot {} @if ok { "색인 정상" } @else { "원본 확인 필요" } }
            span.sb { "레코드 " (app.query().count(None).unwrap_or(0)) }
            span.sb { "색인 " @match st.last_run { Some(t) => (relative_time(t, now)), None => "아직 없음" } }
            @if let Some(c) = cal {
                span.sb { "캘린더 " @match (c.error.is_some(), c.last_ok) { (true, _) => "오류", (false, Some(t)) => (relative_time(t, now)), _ => "연결 전" } }
            }
            span.sb { "AI " @if app.ai.key().is_some() { "연결됨" } @else { "미설정" } }
            span.sb.right { (theme_name) }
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
                                    @if it.done { "✓" }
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

fn card(c: &Card) -> Markup {
    let tone = c.tone.clone().unwrap_or_default();
    // 목록이 2개 이상이면 2칸, 나머지는 1칸. 칸 폭은 모두 같다.
    let wide = matches!(&c.content, CardContent::List(l) if l.len() >= 2) || matches!(&c.content, CardContent::Checklist(_));
    // 일정은 한 줄 전체 폭 (빈 일정 카드도 같은 자리를 지키도록 '다음 주'·'작업 일정' 카드 포함)
    let full = matches!(&c.content, CardContent::Timeline(_)) || c.href.as_deref() == Some("/p/t-schedule");
    let collapsible = matches!(&c.content, CardContent::List(_) | CardContent::Timeline(_) | CardContent::Checklist(_)) || full;
    let inner = html! {
        div.card-head {
            h2.card-title { (c.title) }
            @if collapsible {
                button.fold type="button" aria-expanded="true" title="숨기기 / 보이기" { "숨기기" }
            }
        }
        @match &c.content {
            CardContent::Stat { value, label } => div.stat { strong { (value) } span { (label) } },
            CardContent::List(list) => (items(list)),
            CardContent::Text(t) => p.muted { (t) },
            CardContent::Timeline(list) => (timeline(list)),
            CardContent::Checklist(cl) => (checklist(cl)),
        }
    };
    html! {
        section class=(format!("card tone-{tone}{}{}", if wide && !full { " wide" } else { "" }, if full { " full" } else { "" })) data-card=(card_key(&c.title)) {
            @if let (Some(h), CardContent::Stat { .. }) = (&c.href, &c.content) {
                a.cardlink href=(h) { (inner) }
            } @else {
                (inner)
                @if let Some(h) = &c.href { a.more href=(h) { "더 보기 →" } }
            }
        }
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
        Block::Chips(chips) => html! {
            div.chips { @for (name, href, on) in chips { a.chip.on[*on] href=(href) { (name) } } }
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
    html! {
        form.form method="post" action=(f.action) accept-charset="utf-8" {
            @for (head, fields) in &groups {
                @match head {
                    Some(g) => {
                        @let open = matches!(g.kind, FieldKind::Group(true));
                        @let filled = fields.iter().any(|fd| fd.kind != FieldKind::Hidden && !fd.value.trim().is_empty());
                        details.fgroup open[open] {
                            summary {
                                span.fgroup-title { (g.label) }
                                @if let Some(h) = &g.help { (info_button(h)) }
                                span.filled hidden[!filled] { "작성됨" }
                                span.chev aria-hidden="true" {}
                            }
                            div.fgroup-body {
                                @if let Some(h) = &g.help { p.hint hidden { (h) } }
                                @for fd in fields { (form_field(fd)) }
                            }
                        }
                    },
                    None => { @for fd in fields { (form_field(fd)) } },
                }
            }
            div.actions.form-actions {
                // Enter 키는 첫 버튼(기본 저장)으로 간다
                button.btn.secondary[!extra.is_empty()] type="submit" { (f.submit) }
                @for b in &extra {
                    @if let FieldKind::Submit(v) = &b.kind {
                        button.btn.primary type="submit" name=(b.name) value=(v) data-busy=[b.help.as_deref()] { (b.label) }
                    }
                }
                @if let Some(c) = &f.cancel { a.btn.secondary href=(c) { "취소" } }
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
                    FieldKind::Suggest(opts) => {
                        input type="text" name=(fd.name) value=(fd.value) required[fd.required]
                            placeholder=[fd.placeholder.as_deref()] list=(format!("dl-{}", fd.name)) autocomplete="off";
                        datalist id=(format!("dl-{}", fd.name)) { @for o in opts { option value=(o) {} } }
                    },
                    FieldKind::Select(opts) => select name=(fd.name) required[fd.required] {
                        @for (v, l) in opts { option value=(v) selected[*v == fd.value] { (l) } }
                    },
                    FieldKind::Choices { options, multi } => {
                        @let id = format!("ch-{}", fd.name);
                        input type="text" name=(fd.name) value=(fd.value) required[fd.required]
                            placeholder=[fd.placeholder.as_deref()] autocomplete="off" autocapitalize="off"
                            data-choices=(id) data-multi[*multi];
                        @if !options.is_empty() {
                            div.choices id=(id) hidden {
                                @for o in options { button.chip type="button" data-v=(o) { (o) } }
                            }
                        }
                    },
                    FieldKind::Hidden | FieldKind::Checkbox | FieldKind::Group(_) | FieldKind::Submit(_) => {},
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
            input #q type="search" name="q" value=(q) placeholder="명령어, 문서, 태그 검색 (예: grub2, tag:rhel)"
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
    cards.push(index_card(app));
    let body = html! {
        (search_form("", "", false))
        div.grid { @for c in &cards { (card(c)) } }
    };
    layout(app, "/", "대시보드", body)
}

fn error_card(msg: &str) -> Card {
    Card { title: "오류".into(), content: CardContent::Text(msg.into()), href: None, tone: Some("critical".into()) }
}

fn index_card(app: &App) -> Card {
    let st = app.indexer.status();
    let now = unix_now();
    let (value, label) = match st.last_run {
        Some(t) => (relative_time(t, now), "마지막 색인".to_string()),
        None => ("대기".to_string(), "첫 색인 전".to_string()),
    };
    let warn = !st.warnings.is_empty() || st.sources.iter().any(|s| !s.available);
    Card {
        title: if warn { format!("색인 상태 · 경고 {}건", st.warnings.len()) } else { "색인 상태".into() },
        content: CardContent::Stat { value, label },
        href: Some("/settings".into()),
        tone: warn.then(|| "warning".into()),
    }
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
        div.chips.tabs-kind {
            a.chip.on[kind.is_none()] href=(format!("/search?q={qenc}")) data-kind="" { "전체 " (total) }
            @for (k, label, n) in &counts {
                a.chip.on[kind == Some(k.as_str())] href=(format!("/search?q={qenc}&kind={k}")) data-kind=(k) { (label) " " (n) }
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
    html! {
        div.help {
            h2.section { "검색 방법" }
            ul.tips {
                li { code { "grub2 mkconfig" } " 두 단어가 모두 들어간 것" }
                li { code { "\"link down\"" } " 따옴표로 묶으면 붙어 있는 구절" }
                li { code { "tag:rhel" } " 태그로 좁히기" }
                li { code { "kind:command" } " 명령어만 (doc, command)" }
                li { code { "vendor:HPE" } " 문서 속성 값으로 좁히기 (고객사도 속성으로 넣으면 같은 방식)" }
                li { "한 글자 또는 두 글자 검색어도 사용할 수 있습니다 (검색이 다소 느릴 수 있습니다)." }
            }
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
            _ => "/p/docs".into(),
        });
    match view {
        Ok(v) => {
            let body = html! { @for b in &v.blocks { (block(b)) } };
            layout(app, &current, &v.title, body)
        }
        Err(e) => layout(app, &current, "오류", html! { p.error { (e) } }),
    }
}

pub fn action_page(app: &App, view: Result<PageView, String>) -> String {
    match view {
        Ok(v) => {
            let body = html! { @for b in &v.blocks { (block(b)) } };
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
    list.push(Item { title: "새 기술 문서".into(), subtitle: Some("빠른 작성".into()), href: Some("/a/doc-new".into()), badge: None });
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

        h2.section { "색인" }
        dl.props {
            dt { "마지막 실행" }
            dd { @match st.last_run { Some(t) => { (relative_time(t, now)) " (" (st.last_duration_ms) "ms)" }, None => "아직 없음" } }
            dt { "다시 훑는 주기" } dd { (app.cfg.index.rescan_seconds) "초" }
            dt { "검색 DB" } dd.path { (app.cfg.db_path().display()) }
            dt { "레코드" } dd { (app.query().count(None).unwrap_or(0)) "개" }
        }
        div.actions {
            form method="post" action="/settings/reindex" { button.btn type="submit" { "지금 다시 훑기" } }
            form method="post" action="/settings/reindex" onsubmit="return confirm('검색 DB를 비우고 처음부터 다시 만듭니다. 원본 파일은 건드리지 않습니다.')" {
                input type="hidden" name="full" value="1";
                button.btn.secondary type="submit" { "검색 DB 다시 만들기" }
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
        p.lead { "원본 파일(Obsidian, Excel)은 읽기만 합니다. 검색 DB는 다시 만들 수 있습니다." }
    };
    layout(app, "/settings", "설정", body)
}

fn theme_section(app: &App, msg: Option<&str>) -> Markup {
    let cur = app.theme.get();
    html! {
        h2.section #theme { "화면 색상" }
        @if let Some(m) = msg { div.notice class=(if m.starts_with("오류") { "tone-critical" } else { "tone-ok" }) { (m) } }
        form.theme-picker method="post" action="/settings/theme" data-saved-theme=(cur.theme) data-saved-mode=(cur.mode) {
            div.theme-grid role="radiogroup" aria-label="색상 테마" {
                @for t in crate::theme::THEMES {
                    label.tcard {
                        input type="radio" name="theme" value=(t.id) checked[t.id == cur.theme];
                        @if t.id == cur.theme { span.saved { "사용 중" } }
                        div.tprev data-theme=(t.id) data-mode=(cur.mode) aria-hidden="true" {
                            div.tp-side { div.tp-brand {} div.tp-link.on {} div.tp-link {} div.tp-link {} }
                            div.tp-main {
                                div.tp-card { div.tp-title { "오늘 할 일" } div.tp-muted { "서버 점검 3건 · 회의 1건" } }
                                div.tp-row { span.tp-btn { "저장" } span.tp-chip { "rhel" } }
                            }
                        }
                        span.tname { (t.name) }
                        span.tdesc { (t.desc) }
                    }
                }
            }
            div.mode-row role="radiogroup" aria-label="화면 밝기" {
                span.mlabel { "밝기" }
                @for (id, label) in crate::theme::MODES {
                    label { input type="radio" name="mode" value=(id) checked[*id == cur.mode]; span.chip { (label) } }
                }
            }
            div.theme-actions {
                button.btn type="submit" { "적용" }
                button.btn.secondary type="button" data-theme-reset hidden { "되돌리기" }
                span.state data-theme-state hidden { "미리 보는 중입니다. 적용을 누르면 PC·폰 모두 바뀝니다." }
            }
        }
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

fn choices_section(app: &App, msg: Option<&str>) -> Markup {
    let map = app.choices.snapshot();
    html! {
        h2.section #choices { "선택지 관리 (문서 작성)" }
        p.lead { "문서 작성 시 입력한 글자와 일치하는 선택지가 표시됩니다. 고객사·장비·태그는 등록된 값도 함께 표시됩니다." }
        @if let Some(m) = msg { div.notice class=(if m.starts_with("오류") { "tone-critical" } else { "tone-ok" }) { (m) } }
        @for (key, label) in ewm_plugin_authoring::CHOICE_FIELDS {
            @let list = map.get(*key).cloned().unwrap_or_default();
            details.fgroup.choice-admin id=(format!("choice-{key}")) {
                summary { span.fgroup-title { (label) } span.count { (list.len()) "개" } span.chev aria-hidden="true" {} }
                div.fgroup-body {
                    @if list.is_empty() { p.muted { "직접 추가한 선택지가 없습니다." } }
                    div.choice-list {
                        @for v in &list {
                            form.chip-form method="post" action="/settings/choices" {
                                input type="hidden" name="op" value="remove";
                                input type="hidden" name="field" value=(key);
                                input type="hidden" name="value" value=(v);
                                span.chip { (v) button.chip-x type="submit" title="삭제" aria-label=(format!("{v} 삭제")) { "×" } }
                            }
                        }
                    }
                    form.inline-add method="post" action="/settings/choices" {
                        input type="hidden" name="op" value="add";
                        input type="hidden" name="field" value=(key);
                        input type="text" name="value" placeholder="추가할 선택지 (쉼표로 구분하여 여러 개)" autocomplete="off" required;
                        button.btn.secondary type="submit" { "추가" }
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
