//! `ewm` — Engineering Work Manager 서버와 명령줄 도구.
//!
//! ```text
//! ewm serve                 웹 서버 실행 (Mac mini에서 launchd로 상시 실행)
//! ewm reindex [--full]      바뀐 파일만(또는 전부) 다시 색인
//! ewm search "grub2"        터미널에서 검색
//! ```

mod ai;
mod app;
mod calendar;
mod choices;
mod markdown;
mod notify;
mod theme;
mod views;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use clap::{Parser, Subcommand};
use ewm_core::Config;

#[derive(Parser)]
#[command(name = "ewm", version, about = "Engineering Work Manager")]
struct Cli {
    /// 설정 파일 경로. 없으면 환경 변수 EWM_CONFIG, 그다음 ./config.toml
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// 웹 서버 실행
    Serve,
    /// 색인 실행
    Reindex {
        /// 검색 DB를 비우고 처음부터 다시 만든다
        #[arg(long)]
        full: bool,
    },
    /// 터미널에서 검색
    Search {
        query: String,
        /// 종류로 좁히기 (doc, command)
        #[arg(long)]
        kind: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,tower_http=warn".into()),
        )
        .init();
    let cli = Cli::parse();
    let config_path = cli
        .config
        .or_else(|| std::env::var_os("EWM_CONFIG").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("config.toml"));
    let config_path = std::fs::canonicalize(&config_path).unwrap_or(config_path);
    let cfg = Config::load(&config_path)?;
    let app = app::App::build(cfg, config_path)?;

    match cli.cmd {
        Cmd::Serve => serve(app),
        Cmd::Reindex { full } => {
            let st = if full { app.indexer.rebuild()? } else { app.indexer.run()? };
            for s in &st.sources {
                println!(
                    "[{}] {} 파일 {}개, 바뀜 {}, 지워짐 {}{}",
                    s.id,
                    s.path,
                    s.files,
                    s.changed,
                    s.removed,
                    if s.available { "" } else { " (폴더 없음)" }
                );
            }
            for w in &st.warnings {
                println!("경고: {w}");
            }
            println!("완료 ({}ms)", st.last_duration_ms);
            Ok(())
        }
        Cmd::Search { query, kind, limit } => {
            let hits = app::search(&app, &query, kind.as_deref(), limit).map_err(anyhow::Error::msg)?;
            if hits.is_empty() {
                println!("결과 없음");
            }
            for h in hits {
                let snip = h.snippet.replace('\u{1}', "\x1b[1;33m").replace('\u{2}', "\x1b[0m");
                println!("[{}] {}  ({})\n    {}\n", h.record.kind, h.record.title, h.record.source.path, snip);
            }
            Ok(())
        }
    }
}

fn serve(app: app::App) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    rt.block_on(async move {
        let addr = format!("{}:{}", app.cfg.server.bind, app.cfg.server.port);
        let every = Duration::from_secs(app.cfg.index.rescan_seconds.max(5));
        let app = Arc::new(app);

        // 주기적 색인 (시작하자마자 한 번)
        // 구글 캘린더 가져오기 (시작하자마자 한 번, 그다음 주기마다)
        let cal = app.clone();
        let cal_every = Duration::from_secs(cal.calendars.refresh_minutes() * 60);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(cal_every);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                let a = cal.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    if a.calendars.fetch_all() {
                        if let Err(e) = a.indexer.run() {
                            tracing::error!("색인 실패: {e:#}");
                        }
                    }
                })
                .await;
            }
        });

        // OneDrive 정리: 1분마다 주기가 되었는지 확인 (승인 방식은 정리 화면의 설정)
        if let Some(org) = app.organizer.clone() {
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_secs(60));
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                loop {
                    tick.tick().await;
                    let o = org.clone();
                    match tokio::task::spawn_blocking(move || o.tick(ewm_organizer::service::unix_now())).await {
                        Ok(Some(run)) if !run.ok() => tracing::error!("OneDrive 정리 실패: {:?}", run.error),
                        Ok(Some(run)) => tracing::info!("OneDrive 정리: 이동 {}건", run.report.moved.len()),
                        Err(e) => tracing::error!("OneDrive 정리 작업 중단: {e}"),
                        _ => {}
                    }
                }
            });
        }

        // Slack 알림: 1분마다 보낼 때가 되었는지 확인
        let sl = app.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(60));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                let a = sl.clone();
                if let Err(e) = tokio::task::spawn_blocking(move || a.slack.tick(a.query(), ewm_core_api::unix_now())).await {
                    tracing::error!("Slack 알림 작업 중단: {e}");
                }
            }
        });

        let bg = app.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(every);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                let a = bg.clone();
                let r = tokio::task::spawn_blocking(move || {
                    let r = a.indexer.run();
                    app::sync_todo_log(&a);
                    r
                })
                .await;
                match r {
                    Ok(Err(e)) => tracing::error!("색인 실패: {e:#}"),
                    Err(e) => tracing::error!("색인 작업 중단: {e}"),
                    _ => {}
                }
            }
        });

        let listener = tokio::net::TcpListener::bind(&addr).await.with_context(|| format!("{addr} 에서 대기할 수 없음"))?;
        tracing::info!("서버 시작: http://{addr}");
        axum::serve(listener, app::router(app)).with_graceful_shutdown(shutdown()).await?;
        tracing::info!("서버 종료");
        Ok(())
    })
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
}
