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
use ewm_core::{Config, Store};
use ewm_core_api::{Plugin, Query, Registry, SearchRequest};
use serde::Deserialize;

use crate::views;

pub struct App {
    pub cfg: Config,
    pub config_path: PathBuf,
    pub store: Arc<Store>,
    pub indexer: Indexer,
    pub registry: Registry,
    pub plugins: Vec<PluginStatus>,
}

pub type Shared = Arc<App>;

/// 기본으로 들어 있는 플러그인 목록. 새 플러그인은 여기에 한 줄 추가한다.
pub fn builtin_plugins() -> Vec<Box<dyn Plugin>> {
    vec![Box::new(ewm_plugin_knowledge::KnowledgePlugin)]
}

impl App {
    pub fn build(cfg: Config, config_path: PathBuf) -> anyhow::Result<Self> {
        let store = Arc::new(Store::open(&cfg.db_path())?);
        Self::with_store(cfg, config_path, store)
    }

    pub fn with_store(cfg: Config, config_path: PathBuf, store: Arc<Store>) -> anyhow::Result<Self> {
        let mut registry = Registry::default();
        // 기본 어댑터
        registry.add_adapter_factory(Box::new(ewm_adapter_obsidian::ObsidianFactory));
        let plugins = load_plugins(&builtin_plugins(), &cfg.plugins.disabled, &mut registry);
        let bus = EventBus::default();
        let indexer = Indexer::new(&cfg.sources, &registry.adapter_factories, store.clone(), bus);
        Ok(Self { cfg, config_path, store, indexer, registry, plugins })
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
        .route("/settings", get(settings))
        .route("/settings/reindex", post(reindex))
        .route("/healthz", get(|| async { "ok" }))
        .route("/static/app.css", get(|| asset("text/css; charset=utf-8", include_str!("../assets/app.css"))))
        .route("/static/app.js", get(|| asset("text/javascript; charset=utf-8", include_str!("../assets/app.js"))))
        .route("/sw.js", get(|| asset("text/javascript; charset=utf-8", include_str!("../assets/sw.js"))))
        .route(
            "/manifest.webmanifest",
            get(|| asset("application/manifest+json", include_str!("../assets/manifest.webmanifest"))),
        )
        .route("/icons/icon-192.png", get(|| png(include_bytes!("../assets/icon-192.png"))))
        .route("/icons/icon-512.png", get(|| png(include_bytes!("../assets/icon-512.png"))))
        .route("/apple-touch-icon.png", get(|| png(include_bytes!("../assets/apple-touch-icon.png"))))
        .fallback(not_found)
        .with_state(app)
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
        Some(views::plugin_page(a, &page, view))
    })
    .await;
    match r {
        Some(html) => Html(html).into_response(),
        None => not_found(State(app)).await,
    }
}

async fn settings(State(app): State<Shared>) -> Html<String> {
    Html(blocking(&app, views::settings).await)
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

    fn test_app() -> (Shared, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let vault = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/vault");
        let cfg_path = dir.path().join("config.toml");
        std::fs::write(
            &cfg_path,
            format!("data_dir = \"data\"\n[[sources]]\nid = \"vault\"\nadapter = \"obsidian\"\npath = \"{vault}\"\noptions = {{ vault_name = \"Eng\" }}\n"),
        )
        .unwrap();
        let cfg = Config::load(&cfg_path).unwrap();
        let app = App::with_store(cfg, cfg_path, Arc::new(Store::open_in_memory().unwrap())).unwrap();
        app.indexer.run().unwrap();
        (Arc::new(app), dir)
    }

    async fn get(app: &Shared, uri: &str) -> (StatusCode, String) {
        let res = router(app.clone()).oneshot(Request::get(uri).body(Body::empty()).unwrap()).await.unwrap();
        let status = res.status();
        let body = res.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&body).into_owned())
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
}
