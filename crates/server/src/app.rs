//! 앱 상태 만들기와 웹 라우터.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path, Query as Q, State};
use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Form, Router};
use ewm_core::events::EventBus;
use ewm_core::indexer::Indexer;
use ewm_core::plugins::{load_plugins, PluginStatus};
use ewm_core::writer::FsWriter;
use ewm_core::{Config, Store};
use axum::http::HeaderMap;
use ewm_core_api::{ActionCtx, ActionResult, Plugin, Query, Registry, SearchRequest};
use serde::Deserialize;

use crate::calendar::Calendars;
use crate::views;

pub struct App {
    pub cfg: Config,
    pub config_path: PathBuf,
    pub store: Arc<Store>,
    pub indexer: Indexer,
    pub registry: Registry,
    pub plugins: Vec<PluginStatus>,
    pub writer: FsWriter,
    pub calendars: Calendars,
    /// Slack 알림 (안 끝난 할 일)
    pub slack: crate::notify::Slack,
    /// 문서 작성 칸의 선택지 (설정 '선택지 관리')
    pub choices: crate::choices::Choices,
    /// AI 정리 (OpenAI API 키·모델)
    pub ai: crate::ai::AiSettings,
    /// 화면 색상 (설정 '화면 색상')
    pub theme: crate::theme::ThemeStore,
    /// 시험용: 설정하면 실제 AI 대신 이것으로 정리한다
    pub polisher_override: Option<Arc<dyn ewm_core_api::TextPolisher>>,
    /// OneDrive 자동 정리 (설정에 `[organizer]` 가 있을 때)
    pub organizer: Option<Arc<ewm_organizer::Service>>,
}

pub type Shared = Arc<App>;

/// 기본으로 들어 있는 플러그인 목록. 새 플러그인은 여기에 한 줄 추가한다.
pub fn builtin_plugins(organizer: Option<Arc<ewm_organizer::Service>>) -> Vec<Box<dyn Plugin>> {
    vec![
        Box::new(ewm_plugin_knowledge::KnowledgePlugin),
        Box::new(ewm_plugin_tables::TablesPlugin),
        Box::new(ewm_plugin_todo::TodoPlugin),
        Box::new(ewm_plugin_authoring::AuthoringPlugin),
        Box::new(ewm_plugin_organizer::OrganizerPlugin::new(organizer)),
    ]
}

fn organizer_service(cfg: &Config) -> Option<Arc<ewm_organizer::Service>> {
    let o = cfg.organizer.as_ref()?;
    Some(Arc::new(ewm_organizer::Service::new(ewm_organizer::ServiceConfig {
        root: o.root.clone(),
        rules_path: o.rules_path(),
        state_dir: o.state_dir.clone().unwrap_or_else(|| cfg.data_dir.join("organizer")),
        trash_dir: None,
    })))
}

impl App {
    /// 칸별 선택지의 사용 횟수 (문서·작업 문서·표·일정에 나온 값). 키는 소문자.
    pub fn choice_usage(&self) -> BTreeMap<String, BTreeMap<String, usize>> {
        let mut out: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
        let recs = self.query().list(&ewm_core_api::ListFilter::default(), ewm_core_api::ListOrder::Title, 20_000).unwrap_or_default();
        for r in &recs {
            if let (Some(c), Some(p)) = (r.fields.get("customer").map(|v| v.trim()), r.fields.get("project").map(|v| v.trim())) {
                if !p.is_empty() {
                    let k = if c.is_empty() { p.to_lowercase() } else { format!("{c}{}{p}", crate::choices::PROJECT_SEP).to_lowercase() };
                    *out.entry("project".into()).or_default().entry(k).or_default() += 1;
                }
            }
            for (key, fields) in [("customer", &["customer"][..]), ("model", &["model", "모델"][..]), ("os", &["os"][..]), ("category", &["category"][..])] {
                for f in fields {
                    if let Some(v) = r.fields.get(*f).map(|v| v.trim().to_lowercase()).filter(|v| !v.is_empty()) {
                        *out.entry(key.to_string()).or_default().entry(v).or_default() += 1;
                    }
                }
            }
            for t in &r.tags {
                *out.entry("tags".into()).or_default().entry(t.to_lowercase()).or_default() += 1;
            }
        }
        out
    }

    /// 정렬 방식을 적용한 선택지 (작성 화면 자동완성과 설정 화면이 같이 쓴다)
    pub fn sorted_choices(&self) -> BTreeMap<String, Vec<String>> {
        self.choices.sorted_snapshot(&self.choice_usage())
    }

    pub fn build(cfg: Config, config_path: PathBuf) -> anyhow::Result<Self> {
        let store = Arc::new(Store::open(&cfg.db_path())?);
        Self::with_store(cfg, config_path, store)
    }

    pub fn with_store(cfg: Config, config_path: PathBuf, store: Arc<Store>) -> anyhow::Result<Self> {
        let mut registry = Registry::default();
        // 기본 어댑터
        registry.add_adapter_factory(Box::new(ewm_adapter_obsidian::ObsidianFactory));
        let organizer = organizer_service(&cfg);
        let plugins = load_plugins(&builtin_plugins(organizer.clone()), &cfg.plugins.disabled, &mut registry);
        let bus = EventBus::default();
        let indexer = Indexer::new(&cfg.sources, &registry.adapter_factories, store.clone(), bus);
        let writer = FsWriter::new(&cfg.sources, &cfg.data_dir);
        let calendars = Calendars::new(&cfg);
        let slack = crate::notify::Slack::new(&cfg.data_dir);
        let choices = crate::choices::Choices::new(&cfg.data_dir);
        let ai = crate::ai::AiSettings::new(&cfg.data_dir);
        let theme = crate::theme::ThemeStore::new(&cfg.data_dir);
        // 끈 플러그인이면 주기 실행도 하지 않는다.
        let organizer = organizer.filter(|_| !cfg.plugins.disabled.iter().any(|d| d == ewm_plugin_organizer::ID));
        Ok(Self { cfg, config_path, store, indexer, registry, plugins, writer, calendars, slack, choices, ai, theme, polisher_override: None, organizer })
    }

    pub fn query(&self) -> &dyn Query {
        self.store.as_ref()
    }
}

pub fn router(app: Shared) -> Router {
    Router::new()
        .route("/", get(dashboard))
        .route("/search", get(search_page))
        .route("/search/results", get(search_results))
        .route("/p/{page}", get(plugin_page))
        .route("/a/{action}", get(action_page).post(action_submit))
        .route("/menu", get(|State(app): State<Shared>| async move { Html(blocking(&app, views::menu).await) }))
        .route("/settings", get(settings))
        .route("/settings/reindex", post(reindex))
        .route("/settings/calendar", post(calendar_settings))
        .route("/settings/slack", post(slack_settings))
        .route("/settings/choices", post(choice_settings))
        .route("/settings/ai", post(ai_settings))
        .route("/settings/theme", post(theme_settings))
        .route("/static/themes.css", get(|| async { ([(header::CONTENT_TYPE, "text/css; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], crate::theme::css()).into_response() }))
        .route("/healthz", get(|| async { "ok" }))
        .route("/static/app.css", get(|| asset("text/css; charset=utf-8", include_str!("../assets/app.css"))))
        .route("/static/app.js", get(|| asset("text/javascript; charset=utf-8", include_str!("../assets/app.js"))))
        .route("/static/fonts/pretendard.woff2", get(|| async {
            ([(header::CONTENT_TYPE, "font/woff2"), (header::CACHE_CONTROL, "public, max-age=31536000, immutable")], include_bytes!("../assets/fonts/PretendardVariable-subset.woff2").as_slice()).into_response()
        }))
        .route("/static/fonts/LICENSE.txt", get(|| asset("text/plain; charset=utf-8", include_str!("../assets/fonts/Pretendard-OFL.txt"))))
        .route("/sw.js", get(|| asset("text/javascript; charset=utf-8", include_str!("../assets/sw.js"))))
        .route(
            "/manifest.webmanifest",
            get(|| asset("application/manifest+json", include_str!("../assets/manifest.webmanifest"))),
        )
        .route("/icons/icon-192.png", get(|| png(include_bytes!("../assets/icon-192.png"))))
        .route("/icons/icon-512.png", get(|| png(include_bytes!("../assets/icon-512.png"))))
        .route("/apple-touch-icon.png", get(|| png(include_bytes!("../assets/apple-touch-icon.png"))))
        .fallback(not_found)
        .layer(axum::middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}

/// 이 서버의 이름인가: 127.0.0.1·localhost·::1, Tailscale 이름(*.ts.net), 설정의 allowed_hosts.
/// 모르는 이름으로 온 요청은 DNS 바꿔치기(rebinding)일 수 있으므로 받지 않는다.
pub(crate) fn host_allowed(host: &str, extra: &[String]) -> bool {
    let h = host.trim().to_ascii_lowercase();
    let name = if let Some(rest) = h.strip_prefix('[') {
        rest.split(']').next().unwrap_or("").to_string()
    } else {
        h.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map(|(n, _)| n).unwrap_or(&h).to_string()
    };
    let name = name.trim_end_matches('.');
    matches!(name, "127.0.0.1" | "localhost" | "::1")
        || (name.ends_with(".ts.net") && name.len() > ".ts.net".len())
        || extra.iter().any(|e| e.trim().trim_end_matches('.').eq_ignore_ascii_case(name))
}

/// 모든 요청: 이름 확인 → (상태를 바꾸는 요청이면) 출처 확인 → 응답에 보안 헤더.
async fn guard(State(app): State<Shared>, req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let headers = req.headers();
    if let Some(host) = headers.get(header::HOST) {
        let ok = host.to_str().map(|h| host_allowed(h, &app.cfg.server.allowed_hosts)).unwrap_or(false);
        if !ok {
            return (StatusCode::MISDIRECTED_REQUEST, "이 주소로는 접속할 수 없습니다.").into_response();
        }
    }
    let m = req.method();
    if !(m == axum::http::Method::GET || m == axum::http::Method::HEAD || m == axum::http::Method::OPTIONS) && !same_origin(headers) {
        return (StatusCode::FORBIDDEN, "다른 사이트에서 보낸 요청은 받지 않습니다.").into_response();
    }
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(header::X_FRAME_OPTIONS, header::HeaderValue::from_static("DENY"));
    h.insert(header::CONTENT_SECURITY_POLICY, header::HeaderValue::from_static("frame-ancestors 'none'"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, header::HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, header::HeaderValue::from_static("same-origin"));
    res
}

async fn asset(ct: &'static str, body: &'static str) -> Response {
    ([(header::CONTENT_TYPE, ct), (header::CACHE_CONTROL, "no-cache")], body).into_response()
}

async fn png(body: &'static [u8]) -> Response {
    ([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "public, max-age=86400")], body).into_response()
}

/// SQLite 조회는 블로킹이므로 별도 스레드에서 돌린다.
async fn blocking<T: Send + 'static>(app: &Shared, f: impl FnOnce(&App) -> T + Send + 'static) -> T {
    let app = app.clone();
    tokio::task::spawn_blocking(move || f(&app)).await.expect("작업 스레드 오류")
}

async fn not_found(State(app): State<Shared>) -> Response {
    let html = blocking(&app, views::not_found).await;
    (StatusCode::NOT_FOUND, Html(html)).into_response()
}

async fn dashboard(State(app): State<Shared>) -> Html<String> {
    Html(blocking(&app, views::dashboard).await)
}

#[derive(Deserialize, Default)]
pub struct SearchParams {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub kind: String,
}

async fn search_page(State(app): State<Shared>, Q(p): Q<SearchParams>) -> Html<String> {
    Html(blocking(&app, move |a| views::search_page(a, &p)).await)
}

async fn search_results(State(app): State<Shared>, Q(p): Q<SearchParams>) -> Html<String> {
    Html(blocking(&app, move |a| views::search_results(a, &p).into_string()).await)
}

async fn plugin_page(
    State(app): State<Shared>,
    Path(page): Path<String>,
    Q(params): Q<BTreeMap<String, String>>,
) -> Response {
    let r = blocking(&app, move |a| {
        let provider = a.registry.pages.get(&page)?;
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| provider.render(a.query(), &params)));
        let view = match res {
            Ok(Ok(v)) => Ok(v),
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => Err("플러그인 화면을 만드는 중 오류가 났습니다.".to_string()),
        };
        let row_kind = params.get("uid").and_then(|u| {
            if u.starts_with("cal:") {
                return Some("schedule".to_string());
            }
            if u.starts_with("doc:") {
                // 작업 문서는 작업 문서 메뉴에 속한다
                return a.query().get(u).ok().flatten().filter(|r| r.kind == "workdoc").map(|_| "workdoc".to_string());
            }
            u.strip_prefix("xlsx:")?.split(':').nth(1)?.split('#').next().map(String::from)
        });
        Some(views::plugin_page(a, &page, row_kind.as_deref(), view))
    })
    .await;
    match r {
        Some(html) => Html(html).into_response(),
        None => not_found(State(app)).await,
    }
}

async fn action_page(
    State(app): State<Shared>,
    Path(action): Path<String>,
    Q(params): Q<BTreeMap<String, String>>,
) -> Response {
    let r = blocking(&app, move |a| {
        let provider = a.registry.actions.get(&action)?;
        let choices = a.sorted_choices();
        let real = a.ai.polisher();
        let polisher: Option<&dyn ewm_core_api::TextPolisher> = match &a.polisher_override {
            Some(p) => Some(p.as_ref()),
            None => real.as_ref().map(|p| p as &dyn ewm_core_api::TextPolisher),
        };
        let ctx = ActionCtx { query: a.query(), writer: &a.writer, choices: &choices, polisher };
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| provider.render(&ctx, &params)));
        let view = match res {
            Ok(Ok(v)) => Ok(v),
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => Err("입력 화면을 만드는 중 오류가 났습니다.".to_string()),
        };
        Some(views::action_page(a, view))
    })
    .await;
    match r {
        Some(html) => Html(html).into_response(),
        None => not_found(State(app)).await,
    }
}

/// 다른 사이트에서 몰래 보내는 POST를 막는다 (Origin/Referer 가 이 서버와 같아야 함).
fn same_origin(headers: &HeaderMap) -> bool {
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    let from = headers
        .get(header::ORIGIN)
        .or_else(|| headers.get(header::REFERER))
        .and_then(|h| h.to_str().ok());
    match from {
        None => true, // 브라우저가 아닌 도구 (curl 등)
        Some(o) => {
            let rest = o.split_once("://").map(|(_, r)| r).unwrap_or(o);
            rest.split('/').next() == Some(host)
        }
    }
}

async fn action_submit(
    State(app): State<Shared>,
    Path(action): Path<String>,
    headers: HeaderMap,
    Form(form): Form<BTreeMap<String, String>>,
) -> Response {
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "다른 사이트에서 보낸 요청은 받지 않습니다.").into_response();
    }
    enum Out {
        Redirect(String),
        Page(String),
    }
    let r = blocking(&app, move |a| {
        let provider = a.registry.actions.get(&action)?;
        let choices = a.sorted_choices();
        let real = a.ai.polisher();
        let polisher: Option<&dyn ewm_core_api::TextPolisher> = match &a.polisher_override {
            Some(p) => Some(p.as_ref()),
            None => real.as_ref().map(|p| p as &dyn ewm_core_api::TextPolisher),
        };
        let ctx = ActionCtx { query: a.query(), writer: &a.writer, choices: &choices, polisher };
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| provider.submit(&ctx, &form)));
        Some(match res {
            Ok(Ok(ActionResult::Saved { redirect })) => {
                // 저장한 내용이 바로 보이도록 색인을 갱신한다.
                if let Err(e) = a.indexer.run() {
                    tracing::error!("저장 후 색인 실패: {e:#}");
                }
                Out::Redirect(redirect)
            }
            Ok(Ok(ActionResult::Page(v))) => Out::Page(views::action_page(a, Ok(v))),
            Ok(Err(e)) => Out::Page(views::action_page(a, Err(e.to_string()))),
            Err(_) => Out::Page(views::action_page(a, Err("저장 중 오류가 났습니다.".into()))),
        })
    })
    .await;
    match r {
        Some(Out::Redirect(to)) => Redirect::to(&to).into_response(),
        Some(Out::Page(html)) => Html(html).into_response(),
        None => not_found(State(app)).await,
    }
}

async fn settings(State(app): State<Shared>, Q(p): Q<BTreeMap<String, String>>) -> Html<String> {
    let msg = p.get("cal").cloned();
    let slack_msg = p.get("slack").cloned();
    let choice_msg = p.get("choice").cloned();
    let ai_msg = p.get("ai").cloned();
    let theme_msg = p.get("theme").cloned();
    Html(
        blocking(&app, move |a| views::settings(a, msg.as_deref(), slack_msg.as_deref(), choice_msg.as_deref(), ai_msg.as_deref(), theme_msg.as_deref()))
            .await,
    )
}

#[derive(Deserialize)]
struct ReindexForm {
    #[serde(default)]
    full: Option<String>,
}

async fn reindex(State(app): State<Shared>, Form(f): Form<ReindexForm>) -> Redirect {
    let full = f.full.is_some();
    blocking(&app, move |a| {
        let r = if full { a.indexer.rebuild() } else { a.indexer.run() };
        if let Err(e) = r {
            tracing::error!("재색인 실패: {e:#}");
        }
    })
    .await;
    Redirect::to("/settings")
}

#[derive(Deserialize)]
struct CalendarForm {
    id: String,
    #[serde(default)]
    url: String,
    /// save, fetch, remove
    op: String,
}

async fn calendar_settings(State(app): State<Shared>, headers: HeaderMap, Form(f): Form<CalendarForm>) -> Response {
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "다른 사이트에서 보낸 요청은 받지 않습니다.").into_response();
    }
    let msg = blocking(&app, move |a| {
        let r = match f.op.as_str() {
            "save" => a.calendars.set_url(&f.id, Some(&f.url)).map(|_| {
                a.calendars.fetch(&f.id);
                "저장하였습니다".to_string()
            }),
            "remove" => a.calendars.set_url(&f.id, None).map(|_| "연결을 해제하였습니다".to_string()),
            _ => {
                a.calendars.fetch(&f.id);
                Ok("가져왔습니다".to_string())
            }
        };
        if let Err(e) = a.indexer.run() {
            tracing::error!("색인 실패: {e:#}");
        }
        match r {
            Ok(m) => m,
            Err(e) => format!("오류: {e}"),
        }
    })
    .await;
    Redirect::to(&format!("/settings?cal={}#calendar", ewm_core_api::url_encode(&msg))).into_response()
}

#[derive(Deserialize)]
struct AiForm {
    /// key, model, test, remove
    op: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    model: String,
}

async fn ai_settings(State(app): State<Shared>, headers: HeaderMap, Form(f): Form<AiForm>) -> Response {
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "다른 사이트에서 보낸 요청은 받지 않습니다.").into_response();
    }
    let msg = blocking(&app, move |a| {
        let r: Result<String, String> = match f.op.as_str() {
            "key" => a.ai.set_key(Some(&f.key)).map(|_| "API 키를 저장하였습니다.".to_string()),
            "remove" => a.ai.set_key(None).map(|_| "API 키를 삭제하였습니다.".to_string()),
            "model" => a.ai.set_model(&f.model).map(|_| format!("모델을 '{}'(으)로 저장하였습니다.", f.model.trim())),
            "test" => match a.ai.polisher() {
                Some(p) => p.test(),
                None => Err("API 키를 먼저 입력하십시오.".into()),
            },
            _ => Err("알 수 없는 요청입니다.".into()),
        };
        r.unwrap_or_else(|e| format!("오류: {e}"))
    })
    .await;
    Redirect::to(&format!("/settings?ai={}#ai", ewm_core_api::url_encode(&msg))).into_response()
}

#[derive(Deserialize)]
struct ChoiceForm {
    /// add, remove, reset, sort, order
    op: String,
    field: String,
    #[serde(default)]
    value: String,
    #[serde(default)]
    product: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    mode: String,
}

async fn choice_settings(State(app): State<Shared>, headers: HeaderMap, Form(f): Form<ChoiceForm>) -> Response {
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "다른 사이트에서 보낸 요청은 받지 않습니다.").into_response();
    }
    let field = f.field.clone();
    let msg = blocking(&app, move |a| {
        let r = match f.op.as_str() {
            "add" => {
                // 제품 × 버전 표: 제품 이름과 버전을 따로 받으면 "제품 버전" 으로 합친다
                let v = if f.field == "project" {
                    // 고객사 × 프로젝트명 표: "고객사|프로젝트" (고객사 없으면 프로젝트만)
                    match (f.product.trim(), f.version.trim()) {
                        (_, "") if f.value.trim().is_empty() => String::new(),
                        (_, "") => f.value.clone(),
                        ("", p) => p.replace(crate::choices::PROJECT_SEP, "-"),
                        (c, p) => format!("{}{}{}", c.replace(crate::choices::PROJECT_SEP, "-"), crate::choices::PROJECT_SEP, p.replace(crate::choices::PROJECT_SEP, "-")),
                    }
                } else {
                    match (f.product.trim(), f.version.trim()) {
                        ("", _) => f.value.clone(),
                        (p, "") => p.to_string(),
                        (p, ver) => format!("{p} {ver}"),
                    }
                };
                a.choices.add(&f.field, &v)
            }
            "sort" => {
                // 직접 정렬로 처음 바꿀 때는 지금 보이던 순서에서 시작한다
                if f.mode == "manual" && a.choices.sort_mode(&f.field) != "manual" {
                    if let Some(list) = a.sorted_choices().get(&f.field) {
                        let _ = a.choices.set_order(&f.field, list);
                    }
                }
                a.choices.set_sort(&f.field, &f.mode)
            }
            "order" => {
                let order: Vec<String> = f.value.lines().map(|l| l.to_string()).filter(|l| !l.is_empty()).collect();
                a.choices.set_order(&f.field, &order)
            }
            "remove" => a.choices.remove(&f.field, &f.value),
            "reset" => a.choices.reset(&f.field),
            _ => Err("알 수 없는 요청".into()),
        };
        r.unwrap_or_else(|e| format!("오류: {e}"))
    })
    .await;
    if headers.get("x-partial").is_some() {
        // 끌어서 순서 바꾸기: 화면은 이미 바뀌었으니 결과만 알린다
        return if msg.starts_with("오류") { (StatusCode::BAD_REQUEST, msg).into_response() } else { StatusCode::NO_CONTENT.into_response() };
    }
    if headers.get("x-fragment").is_some() {
        // 설정 화면 안에서 보낸 요청: 페이지를 옮기지 않고 선택지 관리 부분만 돌려준다
        let html = blocking(&app, move |a| views::choices_fragment(a, &msg)).await;
        return Html(html).into_response();
    }
    let anchor = if field.chars().all(|c| c.is_ascii_alphanumeric()) { format!("choice-{field}") } else { "choices".into() };
    Redirect::to(&format!("/settings?choice={}#{anchor}", ewm_core_api::url_encode(&msg))).into_response()
}

#[derive(Deserialize)]
struct ThemeForm {
    #[serde(default)]
    mode: String,
}

async fn theme_settings(State(app): State<Shared>, headers: HeaderMap, Form(f): Form<ThemeForm>) -> Response {
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "다른 사이트에서 보낸 요청은 받지 않습니다.").into_response();
    }
    let fetch = headers.get("x-partial").is_some();
    let res = blocking(&app, move |a| a.theme.set_mode(if f.mode.is_empty() { "system" } else { &f.mode })).await;
    if fetch {
        // 설정 화면에서 바로 바꾼 경우: 화면은 이미 바뀌었으니 결과만 알린다
        return match res {
            Ok(_) => StatusCode::NO_CONTENT.into_response(),
            Err(e) => (StatusCode::BAD_REQUEST, e).into_response(),
        };
    }
    let msg = match res {
        Ok(c) => format!("화면 모드를 '{}'(으)로 설정하였습니다", crate::theme::MODES.iter().find(|m| m.0 == c.mode).map(|m| m.1).unwrap_or("")),
        Err(e) => format!("오류: {e}"),
    };
    Redirect::to(&format!("/settings?theme={}#theme", ewm_core_api::url_encode(&msg))).into_response()
}

#[derive(Deserialize)]
struct SlackForm {
    /// url, schedule, test, remove
    op: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    time: String,
    #[serde(default)]
    days: String,
    #[serde(default)]
    link: String,
}

async fn slack_settings(State(app): State<Shared>, headers: HeaderMap, Form(f): Form<SlackForm>) -> Response {
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "다른 사이트에서 보낸 요청은 받지 않습니다.").into_response();
    }
    let msg = blocking(&app, move |a| {
        let r: Result<String, String> = match f.op.as_str() {
            "url" => a.slack.set_url(Some(&f.url)).map(|_| "웹후크 주소를 저장하였습니다".to_string()),
            "remove" => a.slack.set_url(None).map(|_| "Slack 연결을 해제하였습니다".to_string()),
            "test" => a.slack.send_test(a.query(), ewm_core_api::unix_now()),
            "schedule" => (|| {
                let mut s = a.slack.settings();
                s.minute = crate::notify::parse_time(&f.time).ok_or("시각은 HH:MM 형식으로 입력하십시오.")?;
                s.daily = f.days == "daily";
                let link = f.link.trim().trim_end_matches('/');
                if !link.is_empty() && !link.starts_with("https://") {
                    return Err("링크 주소는 https:// 로 시작해야 합니다.".to_string());
                }
                s.link = link.to_string();
                a.slack.save_settings(&s)?;
                Ok(format!("{} {}에 발송하도록 저장하였습니다", if s.daily { "매일" } else { "평일" }, s.time_str()))
            })(),
            _ => Err("알 수 없는 요청".into()),
        };
        match r {
            Ok(m) => m,
            Err(e) => format!("오류: {e}"),
        }
    })
    .await;
    Redirect::to(&format!("/settings?slack={}#slack", ewm_core_api::url_encode(&msg))).into_response()
}

/// Obsidian에서 직접 체크한 할 일을 완료 기록 문서(`할일 완료/날짜.md`)에 남긴다.
/// 이미 기록·확인한 것은 `data_dir/todo-done-seen.txt` 에 남겨 같은 줄을 다시 넣지 않는다.
pub fn sync_todo_log(app: &App) {
    let path = app.cfg.data_dir.join("todo-done-seen.txt");
    let mut seen: std::collections::BTreeSet<String> =
        std::fs::read_to_string(&path).unwrap_or_default().lines().filter(|l| !l.is_empty()).map(String::from).collect();
    let before = seen.clone();
    let today = (ewm_core_api::unix_now() + 9 * 3600).div_euclid(86_400);
    match ewm_plugin_todo::sync_done_log(&app.writer, &mut seen, today) {
        Ok(added) => {
            if added > 0 {
                tracing::info!("완료 기록: Obsidian에서 체크한 할 일 {added}개를 남김");
                if let Err(e) = app.indexer.run() {
                    tracing::error!("색인 실패: {e:#}");
                }
            }
        }
        Err(e) => tracing::warn!("완료 기록 확인 실패: {e}"),
    }
    if seen != before {
        let body: String = seen.iter().map(|k| format!("{k}\n")).collect();
        let tmp = path.with_extension("txt.tmp");
        if std::fs::write(&tmp, body).and_then(|_| std::fs::rename(&tmp, &path)).is_err() {
            tracing::warn!("완료 기록 상태 저장 실패");
        }
    }
}

/// 검색 (명령줄 도구와 화면이 같이 쓴다).
pub fn search(app: &App, q: &str, kind: Option<&str>, limit: usize) -> Result<Vec<ewm_core_api::SearchHit>, String> {
    app.query()
        .search(&SearchRequest { query: q.to_string(), kind: kind.map(String::from), limit })
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            let dest = to.join(e.file_name());
            if e.file_type().unwrap().is_dir() {
                copy_dir(&e.path(), &dest);
            } else {
                std::fs::copy(e.path(), dest).unwrap();
            }
        }
    }

    /// 샘플 vault와 Excel을 임시 폴더에 복사해서 쓴다 (원본 샘플은 건드리지 않음).
    fn test_app() -> (Shared, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let samples = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples"));
        copy_dir(&samples.join("vault"), &dir.path().join("vault"));
        copy_dir(&samples.join("excel"), &dir.path().join("excel"));
        copy_dir(&samples.join("calendar"), &dir.path().join("calendar"));
        std::fs::create_dir_all(dir.path().join("todo")).unwrap();
        let cfg_path = dir.path().join("config.toml");
        std::fs::write(
            &cfg_path,
            "data_dir = \"data\"\n[[sources]]\nid = \"vault\"\nadapter = \"obsidian\"\npath = \"vault\"\noptions = { vault_name = \"Eng\" }\n[[sources]]\nid = \"excel\"\nadapter = \"excel\"\npath = \"excel\"\n[[sources]]\nid = \"calendar\"\nadapter = \"ical\"\npath = \"calendar\"\n[[sources]]\nid = \"todo\"\nadapter = \"todo\"\npath = \"todo\"\n",
        )
        .unwrap();
        let cfg = Config::load(&cfg_path).unwrap();
        let app = App::with_store(cfg, cfg_path, Arc::new(Store::open_in_memory().unwrap())).unwrap();
        app.indexer.run().unwrap();
        (Arc::new(app), dir)
    }

    async fn post(app: &Shared, uri: &str, form: &[(&str, &str)], origin: Option<&str>) -> (StatusCode, String, String) {
        let body: Vec<String> =
            form.iter().map(|(k, v)| format!("{}={}", ewm_core_api::url_encode(k), ewm_core_api::url_encode(v))).collect();
        let mut req = Request::post(uri).header("content-type", "application/x-www-form-urlencoded").header("host", "localhost");
        if let Some(o) = origin {
            req = req.header("origin", o);
        }
        let res = router(app.clone()).oneshot(req.body(Body::from(body.join("&"))).unwrap()).await.unwrap();
        let status = res.status();
        let loc = res.headers().get("location").map(|v| v.to_str().unwrap().to_string()).unwrap_or_default();
        let body = res.into_body().collect().await.unwrap().to_bytes();
        (status, loc, String::from_utf8_lossy(&body).into_owned())
    }

    async fn get(app: &Shared, uri: &str) -> (StatusCode, String) {
        let res = router(app.clone()).oneshot(Request::get(uri).body(Body::empty()).unwrap()).await.unwrap();
        let status = res.status();
        let body = res.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    #[tokio::test]
    async fn work_history_by_customer_and_project() {
        let (app, dir) = test_app();
        let w = dir.path().join("vault/작업 기록");
        std::fs::create_dir_all(&w).unwrap();
        std::fs::write(w.join("a.md"), "---\ncustomer: KCB\nproject: 차세대\nwork_date: 2026-11-02\nstatus: 완료\n---\n# A\n- [x] 하나\n").unwrap();
        std::fs::write(w.join("b.md"), "---\ncustomer: kcb\nproject: DR\nwork_date: 2026-12-10\nstatus: 진행 중\n---\n# B\n").unwrap();
        std::fs::write(w.join("c.md"), "---\ncustomer: 우리은행\nwork_date: 2026-12-01\n---\n# C\n").unwrap();
        app.indexer.run().unwrap();
        // 고객사 목록: 대소문자 다른 KCB 는 한 곳으로
        let (s, b) = get(&app, "/p/history").await;
        assert_eq!(s, StatusCode::OK);
        assert!(b.contains("작업 이력") && b.contains("우리은행"));
        assert_eq!(b.matches("/p/history?customer=kcb").count() + b.matches("/p/history?customer=KCB").count() >= 1, true);
        // 고객사 이력: 월별, 프로젝트 칩, 요약
        let (_, b) = get(&app, "/p/history?customer=KCB").await;
        assert!(b.contains("2026년 12월") && b.contains("2026년 11월"), "월별 묶음");
        assert!(b.contains("project=%EC%B0%A8%EC%84%B8%EB%8C%80") && b.contains("project=DR"), "프로젝트 칩");
        assert!(b.contains("2건 (진행 중 1건)"), "요약");
        assert!(!b.contains(">C<") && !b.contains("우리은행 · "), "다른 고객사 제외");
        // 프로젝트로 좁히기
        let (_, b) = get(&app, "/p/history?customer=KCB&project=%EC%B0%A8%EC%84%B8%EB%8C%80").await;
        assert!(b.contains("2026년 11월") && !b.contains("2026년 12월"));
        // 문서 보기에서 작업 이력으로
        let (_, b) = get(&app, &format!("/p/doc?uid={}", ewm_core_api::url_encode("doc:작업 기록/a.md"))).await;
        assert!(b.contains("/p/history?customer=KCB&amp;project="));
    }

    #[tokio::test]
    async fn work_docs_new_list_check_and_edit() {
        let (app, dir) = test_app();
        let (s, b) = get(&app, "/a/work-new").await;
        assert_eq!(s, StatusCode::OK);
        assert!(b.contains("name=\"prop_status\"") && b.contains("사전 작업") && b.contains("특이 사항"));
        assert!(b.contains("name=\"prop_plan_format\"") && b.contains("name=\"prop_log_format\"") && b.contains("작업 진행 내용"));
        let form = [
            ("title", "OS 업그레이드"),
            ("prop_customer", "가나다전자"),
            ("prop_work_date", "2026-12-22"),
            ("prop_status", "계획"),
            ("sec_1", "백업 확인\n승인 메일"),
            ("sec_2", "업그레이드 실행"),
        ];
        let (s, loc, _) = post(&app, "/a/work-new", &form, Some("https://localhost")).await;
        assert_eq!(s, StatusCode::SEE_OTHER, "저장 후 문서로 이동");
        let path = dir.path().join("vault/작업 기록/가나다전자_OS 업그레이드_2026-12-22.md");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("work_date: 2026-12-22\n") && text.contains("## 사전 작업\n\n- [ ] 백업 확인\n- [ ] 승인 메일\n"));
        // 같은 이름으로 한 번 더 저장하면 " (2)" 를 붙인 새 파일
        let (s2, loc2, _) = post(&app, "/a/work-new", &form, Some("https://localhost")).await;
        assert_eq!(s2, StatusCode::SEE_OTHER);
        assert!(dir.path().join("vault/작업 기록/가나다전자_OS 업그레이드_2026-12-22 (2).md").exists(), "{loc2}");
        std::fs::remove_file(dir.path().join("vault/작업 기록/가나다전자_OS 업그레이드_2026-12-22 (2).md")).unwrap();

        // 작업 문서 목록에만 보이고 기술 문서 목록에는 없음
        let (_, b) = get(&app, "/p/workdocs").await;
        assert!(b.contains("가나다전자_OS 업그레이드_2026-12-22") && b.contains("체크 0/3"), "목록 제목은 파일 이름");
        let (_, b) = get(&app, "/p/docs").await;
        assert!(!b.contains("OS 업그레이드"));
        // 문서 보기: 진행·한국어 속성 이름, 작업 문서 메뉴가 선택됨
        let (_, b) = get(&app, &loc).await;
        assert!(b.contains("체크 0/3 (0%)") && b.contains("<dt>작업일</dt>") && b.contains("<dt>상태</dt>"));
        assert!(b.contains("class=\"on\" href=\"/p/workdocs\"") || b.contains("href=\"/p/workdocs\" class=\"on\"") || b.contains("on\" href=\"/p/workdocs"));

        // 체크: 두 번째 항목만 바뀜
        let uid = "doc:작업 기록/가나다전자_OS 업그레이드_2026-12-22.md";
        let (s, _, _) = post(&app, "/a/doc-check", &[("uid", uid), ("i", "1"), ("done", "1")], Some("https://localhost")).await;
        assert_eq!(s, StatusCode::SEE_OTHER);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("- [ ] 백업 확인\n- [x] 승인 메일\n"));
        let (_, b) = get(&app, &loc).await;
        assert!(b.contains("체크 1/3 (33%)") && b.contains("상태를 '진행 중'으로"));

        // 고치기 화면은 작업 문서 속성으로
        let (_, b) = get(&app, &format!("/a/doc-edit?uid={}", ewm_core_api::url_encode(uid))).await;
        assert!(b.contains("name=\"prop_status\"") && b.contains("name=\"work\" value=\"1\"") && !b.contains("name=\"category\""));
    }

    #[tokio::test]
    async fn choice_sort_modes_reach_autocomplete() {
        let (app, _d) = test_app();
        let pos = |b: &str, v: &str| b.find(&format!("data-v=\"{v}\"")).unwrap_or(usize::MAX);
        // 이름순(기본): 같은 제품은 최신 버전 먼저
        let (_, b) = get(&app, "/a/doc-new").await;
        assert!(pos(&b, "RHEL 9.6") < pos(&b, "RHEL 9.4") && pos(&b, "RHEL 9.4") < pos(&b, "RHEL 8.10"));
        // 직접 정렬: 지금 순서에서 시작, 끌어 놓은 순서 저장
        let o = Some("https://localhost");
        let (s, _, _) = post(&app, "/settings/choices", &[("op", "sort"), ("field", "category"), ("mode", "manual")], o).await;
        assert_eq!(s, StatusCode::SEE_OTHER);
        let order = "점검\n설치\n매뉴얼\n설정\n장애조치";
        let res = router(app.clone())
            .oneshot(
                Request::post("/settings/choices")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("host", "localhost")
                    .header("origin", "https://localhost")
                    .header("x-partial", "1")
                    .body(Body::from(format!("op=order&field=category&value={}", ewm_core_api::url_encode(order))))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
        let (_, b) = get(&app, "/a/doc-new").await;
        assert!(pos(&b, "점검") < pos(&b, "설치") && pos(&b, "설치") < pos(&b, "매뉴얼"));
        // 제품 × 버전 추가
        let (_, _, _) = post(&app, "/settings/choices", &[("op", "add"), ("field", "model"), ("product", "DL380"), ("version", "Gen12")], o).await;
        let (_, b) = get(&app, "/settings").await;
        assert!(b.contains("data-product=\"DL380\"") && b.contains("data-v=\"DL380 Gen12\"") && b.contains("data-sort=\"manual\""));
    }

    #[tokio::test]
    async fn pages_render() {
        let (app, _d) = test_app();

        let (s, b) = get(&app, "/").await;
        assert_eq!(s, StatusCode::OK);
        assert!(b.contains("대시보드") && b.contains("최근 바뀐 문서") && b.contains("기술 문서"));
        assert!(b.contains("장애 이력"), "확정 메뉴(2차 예정) 표시");

        let (s, b) = get(&app, "/search?q=grub2-mkconfig").await;
        assert_eq!(s, StatusCode::OK);
        assert!(b.contains("<mark>grub2-mkconfig</mark>"), "{b}");

        let (_, b) = get(&app, "/search/results?q=%EA%B0%80%EB%82%98%EB%8B%A4&kind=doc").await; // 가나다
        assert!(b.contains("NIC Link Down"));
        assert!(b.contains("customer: <mark>가나다</mark>전자"), "속성에서 찾은 경우 속성을 보여준다");
        assert!(!b.contains("<html"));

        let (_, b) = get(&app, "/search/results?q=customer%3A%EA%B0%80%EB%82%98%EB%8B%A4%EC%A0%84%EC%9E%90").await;
        assert!(b.contains("스토리지 멀티패스"));

        let (_, b) = get(&app, "/p/docs?tag=hpe").await;
        assert!(b.contains("iLO 6 초기 설정") && !b.contains("ESXi 로그"));

        let uid = ewm_core_api::url_encode("doc:Linux/RHEL/GRUB 복구 절차.md");
        let (s, b) = get(&app, &format!("/p/doc?uid={uid}")).await;
        assert_eq!(s, StatusCode::OK);
        assert!(b.contains("RHEL 9 GRUB 복구 절차"));
        assert!(b.contains("obsidian://open?vault=Eng&amp;file=Linux%2FRHEL%2FGRUB%20"));
        assert!(b.contains("<code class=\"language-bash\">grub2-mkconfig"));
        assert!(b.contains("연결된 문서") && b.contains("RHEL 커널 업데이트 작업"));

        let (_, b) = get(&app, "/p/commands").await;
        assert!(b.contains("nmcli con add type bond"));

        let (_, b) = get(&app, &format!("/p/command?uid={}", ewm_core_api::url_encode("doc:명령어 메모.md#cmd3"))).await;
        assert!(b.contains("Get-NetAdapter"));

        let (_, b) = get(&app, "/settings").await;
        assert!(b.contains("정상") && b.contains("knowledge") && b.contains("켜짐"));

        let (s, _) = get(&app, "/p/nope").await;
        assert_eq!(s, StatusCode::NOT_FOUND);
        let (s, b) = get(&app, "/manifest.webmanifest").await;
        assert_eq!(s, StatusCode::OK);
        assert!(b.contains("standalone"));
    }

    #[tokio::test]
    async fn screen_mode_applies_everywhere() {
        let (app, _d) = test_app();
        let (_, b) = get(&app, "/").await;
        assert!(b.contains(r#"data-theme="graphite" data-mode="system""#), "기본은 시스템 설정 따름");
        let (_, b) = get(&app, "/settings").await;
        assert!(b.contains("화면 모드") && b.contains("시스템 설정 따름") && !b.contains("화면 색상") && !b.contains("포레스트"));

        let (s, _, _) = post(&app, "/settings/theme", &[("mode", "dark")], Some("https://evil.example")).await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        let (s, loc, _) = post(&app, "/settings/theme", &[("mode", "dark")], Some("http://localhost")).await;
        assert_eq!(s, StatusCode::SEE_OTHER);
        assert!(loc.starts_with("/settings?theme="), "{loc}");
        let (_, b) = get(&app, "/p/docs").await;
        assert!(b.contains(r#"data-theme="graphite" data-mode="dark""#));
        assert!(b.contains(r##"name="theme-color" content="#1b1c1f""##), "어두운 바탕색");

        let (_, loc, _) = post(&app, "/settings/theme", &[("mode", "sepia")], Some("http://localhost")).await;
        assert!(loc.contains(&ewm_core_api::url_encode("오류")), "{loc}");
        assert_eq!(app.theme.get().mode, "dark", "잘못된 값은 저장하지 않는다");

        // 새 배치: 사이드바(개수 배지)·탭 바·명령 팔레트 버튼·보조 패널·상태 표시줄, 기존 메뉴는 그대로
        for uri in ["/", "/p/docs", "/a/doc-new", "/search?q=grub2", "/settings"] {
            let (s, b) = get(&app, uri).await;
            assert_eq!(s, StatusCode::OK, "{uri}");
            assert!(b.contains(r#"data-layout="ide""#) && b.contains("data-cmdk") && b.contains("statusbar"), "{uri}");
            assert!(!b.contains("tabbar") && !b.contains("aux-toc") && b.contains("nav class=\"tabs\""), "위 탭·오른쪽 패널은 없음 {uri}");
            let side = b.split("<nav class=\"side\"").nth(1).and_then(|x| x.split("</nav>").next()).unwrap_or("");
            assert!(b.contains("기술 문서") && !side.is_empty() && !side.contains("class=\"badge\"") && b.contains("Records : "), "사이드바 개수 표시 없음 {uri}");
        }
        let (s, font) = router(app.clone()).oneshot(Request::get("/static/fonts/pretendard.woff2").body(Body::empty()).unwrap()).await.map(|r| (r.status(), r.headers().get("content-type").cloned())).unwrap();
        assert_eq!(s, StatusCode::OK);
        assert_eq!(font.unwrap(), "font/woff2");

        let (s, css) = get(&app, "/static/themes.css").await;
        assert_eq!(s, StatusCode::OK);
        assert!(css.contains(r#"[data-theme="graphite"][data-mode="system"]"#) && !css.contains("mono"));
    }

    #[test]
    fn hosts_allowlist() {
        for h in ["127.0.0.1:8080", "localhost:8099", "[::1]:8080", "shhas-mac-mini.tailbdb021.ts.net", "mini.example.ts.net.", "LOCALHOST"] {
            assert!(host_allowed(h, &[]), "{h}");
        }
        for h in ["evil.example", "evil.example:8080", "ts.net", "127.0.0.1.evil.example", "localhost.evil.example", "x.ts.net.evil.example"] {
            assert!(!host_allowed(h, &[]), "{h}");
        }
        assert!(host_allowed("ewm.lan:8080", &["ewm.lan".into()]));
    }

    #[tokio::test]
    async fn guard_blocks_unknown_host_and_cross_site_posts() {
        let (app, _d) = test_app();
        // 모르는 이름 (DNS 바꿔치기)
        let res = router(app.clone()).oneshot(Request::get("/").header("host", "evil.example").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(res.status(), StatusCode::MISDIRECTED_REQUEST);
        let res = router(app.clone())
            .oneshot(Request::post("/settings/theme").header("host", "evil.example").header("origin", "http://evil.example").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::MISDIRECTED_REQUEST);
        // 다시 훑기도 다른 사이트에서는 거절
        let (st, _, _) = post(&app, "/settings/reindex", &[], Some("https://evil.example")).await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        // 보안 헤더
        let res = router(app.clone()).oneshot(Request::get("/").header("host", "localhost:8080").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let h = res.headers();
        assert_eq!(h.get("x-frame-options").unwrap(), "DENY");
        assert_eq!(h.get("content-security-policy").unwrap(), "frame-ancestors 'none'");
        assert_eq!(h.get("x-content-type-options").unwrap(), "nosniff");
        assert_eq!(h.get("referrer-policy").unwrap(), "same-origin");
    }

    #[tokio::test]
    async fn reindex_redirects() {
        let (app, _d) = test_app();
        let res = router(app.clone())
            .oneshot(
                Request::post("/settings/reindex")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from("full=1"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        assert!(app.query().count(Some("doc")).unwrap() >= 8);
    }

    #[tokio::test]
    async fn write_doc_new_and_edit_with_conflict() {
        let (app, dir) = test_app();
        let (s, b) = get(&app, "/a/doc-new?folder=Linux").await;
        assert_eq!(s, StatusCode::OK);
        assert!(b.contains("name=\"prop_customer\"") && b.contains("value=\"Linux\""));
        // 토글 양식: 기본 정보 펼침, 7개 섹션, 선택지
        assert!(b.contains("<details class=\"fgroup\" open") && b.contains("1. 개요") && b.contains("7. 참고"));
        assert!(b.contains("name=\"sec_3\"") && b.contains("data-v=\"RHEL 9.6\"") && b.contains("data-v=\"장애조치\""));
        assert!(!b.contains("name=\"date\"") && !b.contains("작성자"));

        // 다른 사이트에서 보낸 요청은 거절
        let (s, _, _) = post(&app, "/a/doc-new", &[("title", "x")], Some("https://evil.example")).await;
        assert_eq!(s, StatusCode::FORBIDDEN);

        let form = [
            ("folder", "Linux/새폴더"),
            ("title", "멀티패스 점검: 절차"),
            ("tags", "linux, storage"),
            ("prop_customer", "가나다전자"),
            ("category", "점검"),
            ("sec_1", "멀티패스 상태 점검"),
            ("sec_3", "```bash\nmultipath -ll\n```"),
        ];
        let (s, loc, _) = post(&app, "/a/doc-new", &form, Some("https://localhost")).await;
        assert_eq!(s, StatusCode::SEE_OTHER);
        let path = dir.path().join("vault/Linux/새폴더/멀티패스 점검- 절차.md");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("customer: \"가나다전자\"") && text.contains("multipath -ll"));
        assert!(text.contains("category: \"점검\"\n") && text.contains("## 3. 작업 절차\n\n```bash") && text.contains("## 7. 참고"));
        // 바로 검색됨
        let (_, b) = get(&app, &loc).await;
        assert!(b.contains("멀티패스 점검: 절차"));
        assert_eq!(crate::app::search(&app, "multipath -ll", Some("command"), 10).unwrap().len(), 2);

        // 같은 제목은 거절
        let (s, _, b) = post(&app, "/a/doc-new", &form, None).await;
        assert_eq!(s, StatusCode::OK);
        assert!(b.contains("이미 존재합니다"));

        // 고치기 (섹션별): 그대로 저장하면 파일이 안 바뀌고, 한 섹션만 고치면 그 부분만 바뀐다
        let uid = ewm_core_api::url_encode("doc:Linux/새폴더/멀티패스 점검- 절차.md");
        let uid_raw = "doc:Linux/새폴더/멀티패스 점검- 절차.md";
        let (_, b) = get(&app, &format!("/a/doc-edit?uid={uid}")).await;
        assert!(b.contains("name=\"s_2\"") && b.contains("3. 작업 절차") && b.contains("기타 (첫 섹션 앞 내용)"));
        let field = |b: &str, name: &str| -> String {
            let tag = b.split(&format!("name=\"{name}\"")).nth(1).unwrap();
            if let Some(v) = tag.split_once('>').map(|x| x.0).and_then(|t| t.split("value=\"").nth(1)) {
                return v.split('"').next().unwrap().replace("&quot;", "\"").replace("&amp;", "&");
            }
            let v = tag.split_once('>').unwrap().1.split("</textarea>").next().unwrap();
            v.trim_start_matches('\n').replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&")
        };
        let names = ["uid", "version", "n", "na", "title", "category", "prop_customer", "prop_model", "prop_serial", "prop_os", "tags", "pre", "s_0", "s_1", "s_2", "s_3", "s_4", "s_5", "s_6"];
        let mut vals: Vec<(String, String)> = names.iter().map(|n| (n.to_string(), field(&b, n))).collect();
        let body: Vec<(&str, &str)> = vals.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let (s, _, _) = post(&app, "/a/doc-edit", &body, None).await;
        assert_eq!(s, StatusCode::SEE_OTHER);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "그대로 저장하면 바뀌지 않아야 함");
        vals.iter_mut().find(|(k, _)| k == "s_3").unwrap().1 = "systemctl status multipathd".into();
        let body: Vec<(&str, &str)> = vals.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let (s, _, _) = post(&app, "/a/doc-edit", &body, None).await;
        assert_eq!(s, StatusCode::SEE_OTHER);
        let edited = std::fs::read_to_string(&path).unwrap();
        assert!(edited.contains("## 4. 확인 방법\n\nsystemctl status multipathd\n\n## 5. 롤백") && edited.contains("```bash\nmultipath -ll\n```"));
        let text = edited;

        // 고치기 (전체): 화면 → 다른 곳에서 바뀜 → 충돌 → 다시 저장
        let (_, b) = get(&app, &format!("/a/doc-edit?uid={uid}&raw=1")).await;
        let version = b.split("name=\"version\" value=\"").nth(1).unwrap().split('"').next().unwrap().to_string();
        std::fs::write(&path, format!("{text}\n다른 PC에서 추가\n")).unwrap();
        let (s, _, b) =
            post(&app, "/a/doc-edit", &[("uid", uid_raw), ("version", &version), ("content", "덮어쓰기")], None).await;
        assert_eq!(s, StatusCode::OK);
        assert!(b.contains("다른 곳") && b.contains("다른 PC에서 추가"));
        assert!(std::fs::read_to_string(&path).unwrap().contains("다른 PC에서 추가"));
        let version2 = b.split("name=\"version\" value=\"").nth(1).unwrap().split('"').next().unwrap().to_string();
        let (s, _, _) =
            post(&app, "/a/doc-edit", &[("uid", uid_raw), ("version", &version2), ("content", "# 합친 내용\n")], None).await;
        assert_eq!(s, StatusCode::SEE_OTHER);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# 합친 내용\n");
        assert!(dir.path().join("data/backups/vault/Linux/새폴더").is_dir());
    }

    struct MockPolisher;
    impl ewm_core_api::TextPolisher for MockPolisher {
        fn polish(&self, md: &str) -> Result<String, String> {
            Ok(md.replace("멀티패스 상태 점검", "멀티패스 상태를 점검합니다."))
        }
    }

    #[tokio::test]
    async fn ai_polish_preview_then_save() {
        let (app, dir) = test_app();
        let form = [("folder", "Linux"), ("title", "AI 정리 시험"), ("sec_1", "멀티패스 상태 점검"), ("sec_3", "```bash\nmultipath -ll\n```")];
        // 키가 없으면 안내만 하고 저장하지 않는다
        let mut with_ai: Vec<(&str, &str)> = form.to_vec();
        with_ai.push(("_step", "ai"));
        let (s, _, b) = post(&app, "/a/doc-new", &with_ai, None).await;
        assert_eq!(s, StatusCode::OK);
        assert!(b.contains("OpenAI API 키를 먼저 입력하십시오") && b.contains("AI 정리 요청"));
        let path = dir.path().join("vault/Linux/AI 정리 시험.md");
        assert!(!path.exists());

        // 모의 AI로 정리 → 비교 화면 → 정리본으로 저장
        let mut inner = Arc::try_unwrap(app).ok().unwrap();
        inner.polisher_override = Some(Arc::new(MockPolisher));
        let app = Arc::new(inner);
        let (s, _, b) = post(&app, "/a/doc-new", &with_ai, None).await;
        assert_eq!(s, StatusCode::OK);
        assert!(b.contains("변경 내용") && b.contains("+ 멀티패스 상태를 점검합니다.") && b.contains("정리본으로 저장"));
        assert!(!path.exists(), "확인 전에는 저장하지 않음");
        let polished = b.split("name=\"_polished\" value=\"").nth(1).unwrap().split('"').next().unwrap().replace("&quot;", "\"").replace("&amp;", "&");
        let mut save: Vec<(&str, &str)> = form.to_vec();
        save.push(("_polished", &polished));
        save.push(("_step", "save_ai"));
        let (s, _, _) = post(&app, "/a/doc-new", &save, None).await;
        assert_eq!(s, StatusCode::SEE_OTHER);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("멀티패스 상태를 점검합니다.") && text.contains("multipath -ll") && text.contains("title: \"AI 정리 시험\""));

        // 고치기 화면에서도 정리 요청 → 원문으로 저장하면 그대로
        let uid = "doc:Linux/AI 정리 시험.md";
        let (_, b) = get(&app, &format!("/a/doc-edit?uid={}&raw=1", ewm_core_api::url_encode(uid))).await;
        let version = b.split("name=\"version\" value=\"").nth(1).unwrap().split('"').next().unwrap().to_string();
        let (s, _, b) = post(&app, "/a/doc-edit", &[("uid", uid), ("version", &version), ("content", &text), ("_step", "ai")], None).await;
        assert_eq!(s, StatusCode::OK);
        assert!(b.contains("정리본이 원문과 같습니다") && b.contains("원문으로 저장"));
        let (s, _, _) = post(&app, "/a/doc-edit", &[("uid", uid), ("version", &version), ("content", &text)], None).await;
        assert_eq!(s, StatusCode::SEE_OTHER);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }

    #[tokio::test]
    async fn write_excel_rows() {
        let (app, dir) = test_app();
        let (_, b) = get(&app, "/p/t-device").await;
        assert!(b.contains("DB서버 1호기") && b.contains("장비 추가"));
        let (_, b) = get(&app, "/p/t-schedule").await;
        assert!(b.contains("작업 일정"));

        let (s, b) = get(&app, "/a/row-new?kind=device").await;
        assert_eq!(s, StatusCode::OK);
        assert!(b.contains("name=\"c_시리얼\"") && b.contains("data-v=\"가나다전자\""));

        let (s, loc, _) = post(
            &app,
            "/a/row-new",
            &[("_kind", "device"), ("c_고객사", "새고객"), ("c_장비명", "웹서버"), ("c_시리얼", "SN-NEW-001")],
            None,
        )
        .await;
        assert_eq!(s, StatusCode::SEE_OTHER, "{loc}");
        assert!(loc.contains("DEV-0005"));
        let (_, b) = get(&app, &loc).await;
        assert!(b.contains("SN-NEW-001") && b.contains("수정"));
        assert_eq!(crate::app::search(&app, "SN-NEW-001", None, 10).unwrap().len(), 1);

        // Excel에서 열려 있으면(잠금 파일) 저장 거절, 입력값 유지
        std::fs::write(dir.path().join("excel/~$장비.xlsx"), b"x").unwrap();
        let (s, _, b) = post(&app, "/a/row-new", &[("_kind", "device"), ("c_장비명", "잠김")], None).await;
        assert_eq!(s, StatusCode::OK);
        assert!(b.contains("Excel에서 열려") && b.contains("value=\"잠김\""));
        std::fs::remove_file(dir.path().join("excel/~$장비.xlsx")).unwrap();

        // 고치기
        let uid = "xlsx:excel:device#DEV-0005";
        let (_, b) = get(&app, &format!("/a/row-edit?uid={}", ewm_core_api::url_encode(uid))).await;
        assert!(b.contains("value=\"SN-NEW-001\""));
        let orig = [("o_ID", "DEV-0005"), ("o_고객사", "새고객"), ("o_장비명", "웹서버"), ("o_시리얼", "SN-NEW-001")];
        let mut form: Vec<(&str, &str)> = vec![("_uid", uid), ("c_고객사", "새고객"), ("c_장비명", "웹서버 2"), ("c_시리얼", "SN-NEW-001")];
        form.extend(orig);
        let (s, _, _) = post(&app, "/a/row-edit", &form, None).await;
        assert_eq!(s, StatusCode::SEE_OTHER);
        assert_eq!(crate::app::search(&app, "웹서버 2", Some("device"), 10).unwrap()[0].record.title, "웹서버 2");
        // 오래된 원래 값으로 다시 보내면 (그사이 바뀐 것) 충돌
        let (s, _, b) = post(&app, "/a/row-edit", &form, None).await;
        assert_eq!(s, StatusCode::OK);
        assert!(b.contains("이 행이 변경되어"));

        // 새 표 파일이 없으면 임시 양식으로 만든다
        std::fs::remove_file(dir.path().join("excel/장애이력.xlsx")).unwrap();
        app.indexer.run().unwrap();
        let (_, b) = get(&app, "/a/row-new?kind=incident").await;
        assert!(b.contains("임시 양식으로 생성합니다"));
        let (s, loc, _) = post(&app, "/a/row-new", &[("_kind", "incident"), ("c_제목", "첫 장애"), ("c_고객사", "가나다전자")], None).await;
        assert_eq!(s, StatusCode::SEE_OTHER);
        assert!(loc.contains("INC-0001"));
        // 같은 고객사로 다른 기록이 이어짐
        let (_, b) = get(&app, &loc).await;
        assert!(b.contains("같은 고객사") && b.contains("DB서버 1호기"));
    }

    #[tokio::test]
    async fn calendar_schedule_and_dashboard() {
        let (app, _dir) = test_app();
        let (_, b) = get(&app, "/p/t-schedule").await;
        assert!(b.contains("주간 장비 점검") && !b.contains("구글 캘린더에서 추가") && !b.contains("eventedit"));
        let hits = crate::app::search(&app, "customer:가나다전자", Some("schedule"), 50).unwrap();
        assert!(hits.iter().any(|h| h.record.title.ends_with("DB서버 정기 패치")));
        // 제목 양식의 분류·담당자로 찾기, 연차는 고객사로 잇지 않음
        let hits = crate::app::search(&app, "분류:연차", Some("schedule"), 50).unwrap();
        assert!(hits.iter().any(|h| h.record.title == "[연차] 김철수"));
        assert!(hits.iter().all(|h| !h.record.fields.contains_key("customer")));
        let hits = crate::app::search(&app, "담당자:홍길동", Some("schedule"), 50).unwrap();
        assert!(hits.len() >= 2);
        let hits = crate::app::search(&app, "tag:기술지원", Some("schedule"), 50).unwrap();
        assert!(hits.iter().any(|h| h.record.title.contains("라마바물산")));
        let (_, b) = get(&app, "/p/t-schedule?cat=%EC%97%B0%EC%B0%A8").await;
        assert!(b.contains("[연차] 김철수") && !b.contains("DB서버 정기 패치"));
        let (_, b) = get(&app, "/").await;
        assert!(b.contains("다음 주 작업") && b.contains("class=\"fold\""));
        let (_, b) = get(&app, "/settings").await;
        assert!(b.contains("구글 캘린더 (작업 일정)") && b.contains("주소 없음"));
        // 주소 저장: https 가 아니면 거절
        assert!(app.calendars.set_url("calendar", Some("http://x")).is_err());
        app.calendars.set_url("calendar", Some("https://example.invalid/basic.ics")).unwrap();
        assert!(app.calendars.url("calendar").is_some());
        app.calendars.set_url("calendar", None).unwrap();
        assert!(app.calendars.url("calendar").is_none());
    }

    #[tokio::test]
    async fn todo_add_check_and_search() {
        let (app, dir) = test_app();
        let (_, b) = get(&app, "/").await;
        assert!(b.contains("할 일") && b.contains("남은 할 일이 없습니다") && b.contains("action=\"/a/todo-add\""));

        // 다른 사이트에서 보낸 요청은 거절
        let (s, _, _) = post(&app, "/a/todo-add", &[("text", "x")], Some("https://evil.example")).await;
        assert_eq!(s, StatusCode::FORBIDDEN);

        // 대시보드 한 줄 추가 (파일이 없으면 만든다)
        let (s, loc, _) = post(&app, "/a/todo-add", &[("text", "보고서 보내기"), ("back", "/")], Some("https://localhost")).await;
        assert_eq!((s, loc.as_str()), (StatusCode::SEE_OTHER, "/"));
        // 메뉴에서 마감일·고객사와 함께 추가, 바깥 주소로는 돌아가지 않음
        let (_, loc, _) = post(
            &app,
            "/a/todo-add",
            &[("text", "패치 계획 공유"), ("due", "2020-01-02"), ("customer", "가나다 전자"), ("back", "https://evil.example")],
            None,
        )
        .await;
        assert_eq!(loc, "/");
        let file = dir.path().join("todo/할일.md");
        let c = std::fs::read_to_string(&file).unwrap();
        assert!(c.contains("- [ ] 보고서 보내기\n- [ ] 패치 계획 공유 📅 2020-01-02 #가나다_전자\n"), "{c}");

        // 마감 지난 것이 먼저, 강조
        let (_, b) = get(&app, "/").await;
        let (p1, p2) = (b.find("패치 계획 공유").unwrap(), b.find("보고서 보내기").unwrap());
        assert!(p1 < p2 && b.contains("check alert") && b.contains("할 일 · 2"));
        let hits = search(&app, "고객사:가나다", Some("todo"), 10).unwrap();
        assert_eq!(hits.len(), 1);

        // 체크로 완료 → 완료 목록, 다시 누르면 완료 취소
        let rec = app.query().get("todo:할일.md:5").unwrap().unwrap();
        let key = rec.fields["_key"].clone();
        let (_, loc, _) =
            post(&app, "/a/todo-toggle", &[("path", "할일.md"), ("line", "4"), ("key", &key), ("back", "/p/todo")], None).await;
        assert_eq!(loc, "/p/todo");
        let c = std::fs::read_to_string(&file).unwrap();
        assert!(c.contains("- [x] 보고서 보내기 ✅ "), "{c}");
        // 완료한 날짜 문서에 기록
        let log = dir.path().join(format!("todo/완료 기록/{}.md", ewm_plugin_todo::today()));
        let l = std::fs::read_to_string(&log).unwrap();
        assert!(l.contains("tags: [할일완료]") && l.contains("- [x] 보고서 보내기 (완료 "), "{l}");
        let (_, b) = get(&app, "/p/todo?show=done").await;
        assert!(b.contains("보고서 보내기") && !b.contains("패치 계획 공유") && b.contains("완료<span class=\"cnt\">1</span>"));
        let rec = app.query().get("todo:할일.md:5").unwrap().unwrap();
        assert_eq!(rec.fields["상태"], "완료");
        let done_key = rec.fields["_key"].clone();
        post(&app, "/a/todo-toggle", &[("path", "할일.md"), ("line", "4"), ("key", &done_key)], None).await;
        assert!(std::fs::read_to_string(&file).unwrap().contains("- [ ] 보고서 보내기\n"));
        // 완료 취소하면 기록 줄만 지우고 문서는 남김, 할 일로 겹쳐 잡히지 않음
        let l = std::fs::read_to_string(&log).unwrap();
        assert!(l.contains("완료한 일") && !l.contains("보고서 보내기"), "{l}");
        app.indexer.run().unwrap();
        assert_eq!(app.query().count(Some("todo")).unwrap(), 2);

        // Obsidian에서 직접 체크한 경우: 색인 주기에 기록, 두 번 넣지 않음
        let c = std::fs::read_to_string(&file).unwrap();
        let today = ewm_plugin_todo::today();
        std::fs::write(&file, c.replace("- [ ] 패치 계획 공유 📅 2020-01-02 #가나다_전자", &format!("- [x] 패치 계획 공유 📅 2020-01-02 #가나다_전자 ✅ {today}"))).unwrap();
        sync_todo_log(&app);
        sync_todo_log(&app);
        let l = std::fs::read_to_string(&log).unwrap();
        assert_eq!(l.matches("- [x] 패치 계획 공유 📅 2020-01-02 #가나다_전자 (완료 ").count(), 1, "{l}");
        // 기록 문서에서 줄을 지워도 다시 넣지 않음
        std::fs::write(&log, "# 비움\n").unwrap();
        sync_todo_log(&app);
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "# 비움\n");
        std::fs::write(&file, c).unwrap();

        // 오래된 키로는 바꾸지 않는다
        let (s, _, b) = post(&app, "/a/todo-toggle", &[("path", "할일.md"), ("line", "4"), ("key", &done_key)], None).await;
        assert!(s == StatusCode::OK && b.contains("찾지 못하였습니다"), "{b}");
        assert!(std::fs::read_to_string(&file).unwrap().contains("- [ ] 보고서 보내기\n"));
        // 원본 폴더 밖 경로는 거절
        let (_, _, b) = post(&app, "/a/todo-toggle", &[("path", "../config.toml"), ("line", "0"), ("key", "x")], None).await;
        assert!(b.contains("tone-critical"));
        // 덮어쓰기 전 백업
        assert!(dir.path().join("data/backups/todo").exists());
    }

    /// vault 안 '할 일' 폴더를 할 일 원본으로 쓸 때: 할일.md·완료 기록은 기술 문서로 잡히지 않고
    /// 완료 기록은 할 일 메뉴의 '완료 기록'과 검색의 '완료 기록' 탭에 나온다.
    #[tokio::test]
    async fn todo_folder_not_in_docs() {
        let dir = tempfile::tempdir().unwrap();
        let samples = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples"));
        copy_dir(&samples.join("vault"), &dir.path().join("vault"));
        let docs_before = {
            let cfg_path = dir.path().join("c0.toml");
            std::fs::write(&cfg_path, "data_dir = \"d0\"\n[[sources]]\nid = \"vault\"\nadapter = \"obsidian\"\npath = \"vault\"\n").unwrap();
            let app = App::with_store(Config::load(&cfg_path).unwrap(), cfg_path, Arc::new(Store::open_in_memory().unwrap())).unwrap();
            app.indexer.run().unwrap();
            app.query().count(Some("doc")).unwrap()
        };
        std::fs::create_dir_all(dir.path().join("vault/할 일/완료 기록")).unwrap();
        std::fs::write(dir.path().join("vault/할 일/할일.md"), "# 할 일\n- [ ] 겹침확인 할일 #KCB\n").unwrap();
        std::fs::write(
            dir.path().join("vault/할 일/완료 기록/2026-12-16.md"),
            "---\ndate: 2026-12-16\ntags: [할일완료]\n---\n\n# 2026-12-16 완료한 일\n\n- [x] 겹침확인 끝낸일 📅 2026-12-20 #KCB (완료 10:05)\n",
        )
        .unwrap();
        let cfg_path = dir.path().join("config.toml");
        std::fs::write(
            &cfg_path,
            "data_dir = \"data\"\n[[sources]]\nid = \"vault\"\nadapter = \"obsidian\"\npath = \"vault\"\noptions = { vault_name = \"Eng\", skip = \"할 일/\" }\n[[sources]]\nid = \"todo\"\nadapter = \"todo\"\npath = \"vault/할 일\"\n",
        )
        .unwrap();
        let cfg = Config::load(&cfg_path).unwrap();
        let app = Arc::new(App::with_store(cfg, cfg_path, Arc::new(Store::open_in_memory().unwrap())).unwrap());
        app.indexer.run().unwrap();
        assert_eq!(app.query().count(Some("doc")).unwrap(), docs_before, "할 일 폴더는 기술 문서에 없음");
        assert!(search(&app, "겹침확인", Some("doc"), 10).unwrap().is_empty());
        assert_eq!(app.query().count(Some("todo")).unwrap(), 1);
        assert_eq!(app.query().count(Some("todo-log")).unwrap(), 1);
        let hits = search(&app, "끝낸일", None, 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].record.kind, "todo-log");
        // 할 일 메뉴 안 '완료 기록': 날짜 목록 → 그날 완료한 일
        let (_, b) = get(&app, "/p/todo-log").await;
        assert!(b.contains("2026-12-16 (수)") && b.contains("완료 1개"), "{b}");
        let (_, b) = get(&app, &format!("/p/todo-log?uid={}", ewm_core_api::url_encode("todo-log:완료 기록/2026-12-16.md"))).await;
        assert!(b.contains("겹침확인 끝낸일") && b.contains("완료 10:05") && b.contains("KCB"), "{b}");
        assert!(b.contains("class=\"sitem on\" href=\"/p/todo\""), "할 일 메뉴가 켜짐");
        let (_, b) = get(&app, "/p/todo").await;
        assert!(b.contains("href=\"/p/todo-log\""));
        // 체크하면 새 경로의 완료 기록에 남는다
        let rec = app.query().get("todo:할일.md:2").unwrap().unwrap();
        post(&app, "/a/todo-toggle", &[("path", "할일.md"), ("line", "1"), ("key", &rec.fields["_key"])], None).await;
        let log = dir.path().join(format!("vault/할 일/완료 기록/{}.md", ewm_plugin_todo::today()));
        assert!(std::fs::read_to_string(log).unwrap().contains("- [x] 겹침확인 할일 #KCB (완료 "));
    }

    #[tokio::test]
    async fn slack_settings_store_url_secretly() {
        let (app, dir) = test_app();
        let (_, b) = get(&app, "/settings").await;
        assert!(b.contains("Slack 알림 (할 일)") && b.contains("주소 없음") && b.contains("평일(월~금) 09:00"));

        let (s, _, _) = post(&app, "/settings/slack", &[("op", "url"), ("url", "https://hooks.slack.com/services/T/B/x")], Some("https://evil.example")).await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        let (_, loc, _) = post(&app, "/settings/slack", &[("op", "url"), ("url", "https://evil.example/hook")], None).await;
        assert!(loc.contains("slack=%EC%98%A4%EB%A5%98"), "{loc}"); // 오류
        // 주소가 없으면 테스트 보내기는 오류
        let (_, loc, _) = post(&app, "/settings/slack", &[("op", "test")], None).await;
        assert!(loc.contains("slack=%EC%98%A4%EB%A5%98"));

        let secret = "https://hooks.slack.com/services/T000/B000/TOPSECRET";
        post(&app, "/settings/slack", &[("op", "url"), ("url", secret)], None).await;
        assert_eq!(std::fs::read_to_string(dir.path().join("data/secrets/slack.url")).unwrap(), secret);
        let (_, b) = get(&app, "/settings").await;
        assert!(b.contains("연결됨") && !b.contains("TOPSECRET"));

        post(&app, "/settings/slack", &[("op", "schedule"), ("time", "08:30"), ("days", "daily"), ("link", "https://ewm.example.ts.net/")], None).await;
        let s = app.slack.settings();
        assert_eq!((s.time_str().as_str(), s.daily, s.link.as_str()), ("08:30", true, "https://ewm.example.ts.net"));
        let (_, loc, _) = post(&app, "/settings/slack", &[("op", "schedule"), ("time", "25:00"), ("days", "daily")], None).await;
        assert!(loc.contains("slack=%EC%98%A4%EB%A5%98"));

        // 안 끝난 할 일이 없으면 보내지 않고 그날은 확인한 것으로 남긴다 (네트워크 안 씀)
        post(&app, "/settings/slack", &[("op", "schedule"), ("time", "00:00"), ("days", "daily")], None).await;
        app.slack.tick(app.query(), ewm_core_api::unix_now());
        assert!(app.slack.status().note.unwrap_or_default().contains("발송하지 않았습니다"));
        assert!(app.slack.settings().last_sent.is_none());

        post(&app, "/settings/slack", &[("op", "remove")], None).await;
        assert!(!dir.path().join("data/secrets/slack.url").exists());
    }
}
