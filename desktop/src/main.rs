//! EWM 업무 관리 — 윈도우 데스크톱 프로그램.
//!
//! Mac mini 서버(Tailscale 주소)의 화면을 그대로 띄우는 얇은 창이다. 데이터는 서버에만 있다.
//! - 처음 실행하거나 트레이 메뉴 '서버 주소 변경'에서 주소를 바꾼다 (앱 설정 폴더의 settings.json).
//! - 창을 닫으면 트레이로 숨는다. 트레이: 열기 / 검색 / 기술 문서 작성 / 할 일 / 자동 실행 / 종료.
//! - Ctrl+Alt+Space: 창을 열고 검색창에 커서를 둔다.
//! - 서버 밖 링크(obsidian:// 등)는 윈도우 기본 앱으로 연다.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, State, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt as _};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_window_state::StateFlags;

const DEFAULT_SERVER: &str = "https://shhas-mac-mini.tailbdb021.ts.net/";
const HIDDEN_ARG: &str = "--hidden";

#[derive(Serialize, Deserialize, Clone, Default)]
struct Settings {
    #[serde(default)]
    server: String,
}

struct AppState {
    settings: Arc<Mutex<Settings>>,
    path: PathBuf,
    /// 내장 화면(연결 설정) 주소. 창을 만들 때 기억해 둔다.
    home: Mutex<Option<Url>>,
}

impl AppState {
    fn server(&self) -> String {
        let s = self.settings.lock().unwrap().server.clone();
        if s.is_empty() {
            DEFAULT_SERVER.to_string()
        } else {
            s
        }
    }
}

/// 주소를 `https://호스트/` 꼴로 다듬는다.
fn normalize(input: &str) -> Result<Url, String> {
    let t = input.trim();
    let t = if t.contains("://") { t.to_string() } else { format!("https://{t}") };
    let mut u = Url::parse(&t).map_err(|_| "주소 형식이 올바르지 않습니다.".to_string())?;
    if u.scheme() != "https" && u.scheme() != "http" {
        return Err("http:// 또는 https:// 주소만 사용할 수 있습니다.".into());
    }
    if u.host_str().unwrap_or("").is_empty() {
        return Err("주소에 서버 이름이 없습니다.".into());
    }
    u.set_query(None);
    u.set_fragment(None);
    if !u.path().ends_with('/') {
        let p = format!("{}/", u.path());
        u.set_path(&p);
    }
    Ok(u)
}

fn same_server(a: &Url, server: &str) -> bool {
    Url::parse(server).map(|s| s.host_str() == a.host_str() && s.port_or_known_default() == a.port_or_known_default()).unwrap_or(false)
}

fn is_internal(u: &Url) -> bool {
    u.scheme() == "tauri" || u.host_str() == Some("tauri.localhost") || u.scheme() == "about"
}

/// 윈도우 기본 앱에 넘겨도 되는 링크 종류. file:, ms-settings:, 실행 파일 연결 같은 것은 막는다.
fn external_ok(u: &Url) -> bool {
    matches!(u.scheme(), "http" | "https" | "mailto" | "obsidian")
}

#[derive(Serialize)]
struct SettingsView {
    server: String,
    default_server: String,
    first_run: bool,
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> SettingsView {
    SettingsView { server: state.server(), default_server: DEFAULT_SERVER.to_string(), first_run: !state.path.exists() }
}

#[tauri::command]
fn save_server(url: String, state: State<'_, AppState>) -> Result<String, String> {
    let u = normalize(&url)?;
    let mut s = state.settings.lock().unwrap();
    s.server = u.to_string();
    if let Some(dir) = state.path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("설정 폴더를 만들지 못하였습니다: {e}"))?;
    }
    fs::write(&state.path, serde_json::to_string_pretty(&*s).unwrap()).map_err(|e| format!("설정을 저장하지 못하였습니다: {e}"))?;
    Ok(s.server.clone())
}

/// 서버의 /healthz 가 응답하는지 (최대 8초).
#[tauri::command]
async fn check_server(url: String) -> Result<(), String> {
    let base = normalize(&url)?;
    let target = base.join("healthz").map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(8)).build();
        match agent.get(target.as_str()).call() {
            Ok(r) if r.status() == 200 => Ok(()),
            Ok(r) => Err(format!("서버가 응답하였으나 상태가 올바르지 않습니다 ({}).", r.status())),
            Err(ureq::Error::Status(code, _)) => Err(format!("서버 오류 ({code})")),
            Err(e) => Err(format!("연결하지 못하였습니다: {}", short_err(&e.to_string()))),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

fn short_err(s: &str) -> String {
    s.chars().take(160).collect()
}

/// 창을 서버 화면으로 옮긴다.
#[tauri::command]
fn open_server(app: AppHandle, path: Option<String>) -> Result<(), String> {
    go(&app, path.as_deref().unwrap_or(""));
    Ok(())
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// 서버의 `path` 화면을 연다.
fn go(app: &AppHandle, path: &str) {
    let state = app.state::<AppState>();
    let server = state.server();
    if let (Some(w), Ok(base)) = (app.get_webview_window("main"), Url::parse(&server)) {
        if let Ok(u) = base.join(path) {
            let _ = w.navigate(u);
        }
    }
    show_main(app);
}

fn open_setup(app: &AppHandle) {
    let state = app.state::<AppState>();
    let home = state.home.lock().unwrap().clone();
    if let (Some(w), Some(mut h)) = (app.get_webview_window("main"), home) {
        h.set_query(Some("setup=1"));
        let _ = w.navigate(h);
    }
    show_main(app);
}

/// 창을 열고 검색창에 커서를 둔다. 서버 화면이 아니면 검색 화면으로 간다.
fn focus_search(app: &AppHandle) {
    let state = app.state::<AppState>();
    let server = state.server();
    let Some(w) = app.get_webview_window("main") else { return };
    let on_server = w.url().map(|u| same_server(&u, &server)).unwrap_or(false);
    show_main(app);
    if on_server {
        let _ = w.eval(
            "(function(){var i=document.querySelector('.side-search input,.searchbar input,input[name=q]');\
             if(i){i.focus();i.select&&i.select();}else{location.href='/search';}})()",
        );
    } else {
        go(app, "search");
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let autostart_on = app.autolaunch().is_enabled().unwrap_or(false);
    let open = MenuItem::with_id(app, "open", "열기", true, None::<&str>)?;
    let search = MenuItem::with_id(app, "search", "검색  (Ctrl+Alt+Space)", true, None::<&str>)?;
    let new_doc = MenuItem::with_id(app, "new_doc", "기술 문서 작성", true, None::<&str>)?;
    let todo = MenuItem::with_id(app, "todo", "할 일", true, None::<&str>)?;
    let server = MenuItem::with_id(app, "server", "서버 주소 변경…", true, None::<&str>)?;
    let auto = CheckMenuItem::with_id(app, "autostart", "Windows 시작 시 자동 실행", true, autostart_on, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "종료", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &search, &new_doc, &todo, &sep1, &server, &auto, &sep2, &quit])?;

    let auto_item = auto.clone();
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("EWM 업무 관리")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, ev| match ev.id().as_ref() {
            "open" => show_main(app),
            "search" => focus_search(app),
            "new_doc" => go(app, "a/doc-new"),
            "todo" => go(app, "p/todo"),
            "server" => open_setup(app),
            "autostart" => {
                let al = app.autolaunch();
                let on = al.is_enabled().unwrap_or(false);
                let _ = if on { al.disable() } else { al.enable() };
                let _ = auto_item.set_checked(al.is_enabled().unwrap_or(!on));
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

fn main() {
    let search_key = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::Space);

    tauri::Builder::default()
        // 두 번째 실행은 이미 떠 있는 창을 앞으로
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec![HIDDEN_ARG])))
        .plugin(tauri_plugin_opener::init())
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(StateFlags::all() & !StateFlags::VISIBLE)
                .build(),
        )
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, sc, ev| {
                    if sc == &search_key && ev.state() == ShortcutState::Pressed {
                        focus_search(app);
                    }
                })
                .build(),
        )
        .invoke_handler(tauri::generate_handler![get_settings, save_server, check_server, open_server])
        .setup(move |app| {
            let path = app.path().app_config_dir()?.join("settings.json");
            let settings: Settings =
                fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
            let shared = Arc::new(Mutex::new(settings));
            app.manage(AppState { settings: shared.clone(), path, home: Mutex::new(None) });

            let hidden = std::env::args().any(|a| a == HIDDEN_ARG);
            let handle = app.handle().clone();
            let nav_settings = shared.clone();
            let win = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("EWM 업무 관리")
                .inner_size(1360.0, 880.0)
                .min_inner_size(420.0, 520.0)
                .visible(!hidden)
                .initialization_script(
                    "window.__EWM_DESKTOP__=true;\
                     document.addEventListener('DOMContentLoaded',function(){document.documentElement.classList.add('in-desktop');});",
                )
                .on_navigation(move |url| {
                    if is_internal(url) {
                        return true;
                    }
                    let server = {
                        let s = nav_settings.lock().unwrap().server.clone();
                        if s.is_empty() { DEFAULT_SERVER.to_string() } else { s }
                    };
                    if (url.scheme() == "https" || url.scheme() == "http") && same_server(url, &server) {
                        return true;
                    }
                    // 서버 밖 주소·obsidian:// 같은 링크는 윈도우 기본 앱으로 (허용한 종류만, 나머지는 무시)
                    if external_ok(url) {
                        let _ = handle.opener().open_url(url.as_str(), None::<&str>);
                    }
                    false
                })
                .build()?;
            if let Ok(u) = win.url() {
                *app.state::<AppState>().home.lock().unwrap() = Some(u);
            }
            let w2 = win.clone();
            win.on_window_event(move |ev| {
                // 닫기 = 트레이로 숨기기 (종료는 트레이 메뉴에서)
                if let WindowEvent::CloseRequested { api, .. } = ev {
                    api.prevent_close();
                    let _ = w2.hide();
                }
            });

            build_tray(app.handle())?;
            if let Err(e) = app.global_shortcut().register(search_key) {
                eprintln!("단축키 등록 실패 (다른 프로그램이 사용 중일 수 있음): {e}");
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("프로그램을 시작하지 못하였습니다");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_server_urls() {
        assert_eq!(normalize("shhas-mac-mini.tailbdb021.ts.net").unwrap().as_str(), "https://shhas-mac-mini.tailbdb021.ts.net/");
        assert_eq!(normalize(" https://a.example/x?y=1#z ").unwrap().as_str(), "https://a.example/x/");
        assert_eq!(normalize("http://100.64.0.1:8080").unwrap().as_str(), "http://100.64.0.1:8080/");
        assert!(normalize("obsidian://open").is_err());
        assert!(normalize("").is_err());
    }

    #[test]
    fn navigation_rules() {
        let s = "https://mini.example.ts.net/";
        assert!(same_server(&Url::parse("https://mini.example.ts.net/p/docs").unwrap(), s));
        assert!(!same_server(&Url::parse("https://evil.example/").unwrap(), s));
        assert!(is_internal(&Url::parse("http://tauri.localhost/index.html").unwrap()));
        assert!(is_internal(&Url::parse("tauri://localhost/index.html").unwrap()));
        assert!(!is_internal(&Url::parse("obsidian://open?vault=x").unwrap()));
    }

    #[test]
    fn external_link_schemes() {
        for ok in ["https://example.com/", "http://a.example/", "mailto:a@example.com", "obsidian://open?vault=x"] {
            assert!(external_ok(&Url::parse(ok).unwrap()), "{ok}");
        }
        for bad in ["file:///C:/Windows/System32/calc.exe", "ms-settings:privacy", "javascript:alert(1)", "smb://host/share", "ms-msdt:/id", "search-ms:query=x"] {
            assert!(!external_ok(&Url::parse(bad).unwrap()), "{bad}");
        }
    }
}
