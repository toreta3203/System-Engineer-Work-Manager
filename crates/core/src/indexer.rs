//! 색인기: 원본 폴더를 훑어 바뀐 파일만 어댑터로 읽고 검색 DB에 반영한다.
//!
//! - 숨김 폴더·파일(`.obsidian`, `.trash`, `.DS_Store` …)과 Office 임시 파일(`~$…`)은 건너뛴다.
//! - 원본 폴더가 없으면(동기화 폴더가 잠시 안 보이는 경우 등) 그 원본은 건드리지 않는다.
//!   기존 색인을 지우지 않으므로 검색은 계속된다.
//! - 파일을 읽다 실패하면 이전 색인을 유지하고 다음 주기에 다시 시도한다.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use ewm_core_api::{Adapter, AdapterFactory, SourceContext};
use walkdir::WalkDir;

use crate::config::SourceConfig;
use crate::events::{Event, EventBus};
use crate::store::Store;

/// 설정 화면에 보여줄 색인 상태.
#[derive(Debug, Clone, Default)]
pub struct IndexStatus {
    pub running: bool,
    pub last_run: Option<i64>,
    pub last_duration_ms: u128,
    pub sources: Vec<SourceStatus>,
    /// 마지막 실행의 경고·오류 (최대 100개).
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct SourceStatus {
    pub id: String,
    pub adapter: String,
    pub path: String,
    pub available: bool,
    pub files: usize,
    pub changed: usize,
    pub removed: usize,
}

struct Source {
    ctx: SourceContext,
    adapter_name: String,
    adapter: Option<Box<dyn Adapter>>,
}

pub struct Indexer {
    sources: Vec<Source>,
    store: Arc<Store>,
    bus: EventBus,
    status: Mutex<IndexStatus>,
    run_lock: Mutex<()>,
}

const MAX_WARNINGS: usize = 100;

impl Indexer {
    pub fn new(
        sources: &[SourceConfig],
        factories: &[Box<dyn AdapterFactory>],
        store: Arc<Store>,
        bus: EventBus,
    ) -> Self {
        let sources = sources
            .iter()
            .map(|s| Source {
                ctx: SourceContext { source_id: s.id.clone(), root: s.path.clone(), options: s.options.clone() },
                adapter_name: s.adapter.clone(),
                adapter: factories.iter().find(|f| f.name() == s.adapter).map(|f| f.create()),
            })
            .collect();
        Self { sources, store, bus, status: Mutex::new(IndexStatus::default()), run_lock: Mutex::new(()) }
    }

    pub fn status(&self) -> IndexStatus {
        self.status.lock().unwrap().clone()
    }

    /// 검색 DB를 비우고 처음부터 다시 만든다.
    pub fn rebuild(&self) -> anyhow::Result<IndexStatus> {
        let _g = self.run_lock.lock().unwrap();
        self.store.clear()?;
        self.run_locked()
    }

    /// 바뀐 파일만 반영한다.
    pub fn run(&self) -> anyhow::Result<IndexStatus> {
        let _g = self.run_lock.lock().unwrap();
        self.run_locked()
    }

    fn run_locked(&self) -> anyhow::Result<IndexStatus> {
        self.status.lock().unwrap().running = true;
        let started = Instant::now();
        let mut warnings = Vec::new();
        let mut statuses = Vec::new();

        let ids: Vec<String> = self.sources.iter().map(|s| s.ctx.source_id.clone()).collect();
        self.store.remove_sources_except(&ids)?;

        for src in &self.sources {
            let st = self.index_source(src, &mut warnings);
            statuses.push(st);
        }

        let changed: usize = statuses.iter().map(|s| s.changed).sum();
        let removed: usize = statuses.iter().map(|s| s.removed).sum();
        warnings.truncate(MAX_WARNINGS);
        for w in &warnings {
            tracing::warn!("{w}");
        }
        let status = IndexStatus {
            running: false,
            last_run: Some(now()),
            last_duration_ms: started.elapsed().as_millis(),
            sources: statuses,
            warnings,
        };
        *self.status.lock().unwrap() = status.clone();
        if changed + removed > 0 {
            tracing::info!("색인 갱신: 바뀜 {changed}, 지워짐 {removed}");
            self.bus.publish(&Event::IndexUpdated { changed, removed });
        }
        Ok(status)
    }

    fn index_source(&self, src: &Source, warnings: &mut Vec<String>) -> SourceStatus {
        let id = &src.ctx.source_id;
        let mut st = SourceStatus {
            id: id.clone(),
            adapter: src.adapter_name.clone(),
            path: src.ctx.root.display().to_string(),
            ..Default::default()
        };
        let Some(adapter) = &src.adapter else {
            warnings.push(format!("[{id}] 알 수 없는 어댑터 '{}' — 이 원본은 건너뜁니다.", src.adapter_name));
            return st;
        };
        if !src.ctx.root.is_dir() {
            warnings.push(format!(
                "[{id}] 원본 폴더가 없습니다: {} — 기존 Indexing 결과를 유지합니다.",
                src.ctx.root.display()
            ));
            return st;
        }
        st.available = true;

        let mut known = match self.store.file_states(id) {
            Ok(k) => k,
            Err(e) => {
                warnings.push(format!("[{id}] 검색 데이터베이스 읽기 실패: {e}"));
                return st;
            }
        };

        // 원본 옵션 `skip = "할일.md, 할 일/"`: 이 원본에서는 읽지 않을 파일·폴더(/로 끝남) (다른 원본이 읽는 것)
        let skip: Vec<String> = src
            .ctx
            .options
            .get("skip")
            .map(|v| v.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect())
            .unwrap_or_default();
        let walker = WalkDir::new(&src.ctx.root).follow_links(false).into_iter().filter_entry(|e| {
            e.depth() == 0 || !is_ignored(e.file_name().to_string_lossy().as_ref())
        });
        for entry in walker {
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    warnings.push(format!("[{id}] 폴더 읽기 오류: {e}"));
                    continue;
                }
            };
            if !entry.file_type().is_file() {
                continue;
            }
            let Ok(rel) = entry.path().strip_prefix(&src.ctx.root) else { continue };
            if !adapter.accepts(rel) {
                continue;
            }
            let rel_str = rel_string(rel);
            // "할 일/" 처럼 / 로 끝나면 그 폴더 전체
            if skip.iter().any(|x| *x == rel_str || (x.ends_with('/') && rel_str.starts_with(x.as_str()))) {
                continue;
            }
            st.files += 1;
            let state = match entry.metadata() {
                // 밀리초: 같은 초에 같은 크기로 바뀐 파일(체크 표시 하나 바꾸기 등)도 알아챈다
                Ok(m) => (mtime_ms(m.modified().ok()), m.len() as i64),
                Err(e) => {
                    warnings.push(format!("[{id}] {rel_str}: 파일 정보 읽기 실패: {e}"));
                    known.remove(&rel_str);
                    continue;
                }
            };
            if known.remove(&rel_str) == Some(state) {
                continue;
            }
            match adapter.read(&src.ctx, rel) {
                Ok(records) => match self.store.replace_file(id, &rel_str, state, &records) {
                    Ok(w) => {
                        warnings.extend(w);
                        st.changed += 1;
                    }
                    Err(e) => warnings.push(format!("[{id}] {rel_str}: 저장 실패: {e}")),
                },
                Err(e) => warnings.push(format!("[{id}] {rel_str}: 읽기 실패 (이전 내용 유지): {e}")),
            }
        }

        // 남은 것은 원본에서 사라진 파일
        for (path, _) in known {
            match self.store.remove_file(id, &path) {
                Ok(()) => st.removed += 1,
                Err(e) => warnings.push(format!("[{id}] {path}: 삭제 반영 실패: {e}")),
            }
        }
        st
    }
}

fn is_ignored(name: &str) -> bool {
    name.starts_with('.') || name.starts_with("~$")
}

/// 원본 안의 상대 경로. macOS 파일 이름은 자모가 풀린(NFD) 경우가 있어 NFC 로 맞춘다
/// (어댑터가 만드는 레코드의 경로·uid 도 NFC 라서, 다르면 고친 파일의 옛 레코드가 지워지지 않는다).
fn rel_string(p: &Path) -> String {
    use unicode_normalization::UnicodeNormalization;
    p.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/").nfc().collect()
}

fn mtime_secs(t: Option<SystemTime>) -> i64 {
    t.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn mtime_ms(t: Option<SystemTime>) -> i64 {
    t.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn now() -> i64 {
    mtime_secs(Some(SystemTime::now()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ewm_core_api::{AdapterError, Query, Record, SearchRequest, SourceRef};
    use std::collections::BTreeMap;

    struct TxtAdapter;
    impl Adapter for TxtAdapter {
        fn name(&self) -> &str {
            "txt"
        }
        fn accepts(&self, p: &Path) -> bool {
            p.extension().is_some_and(|e| e == "txt")
        }
        fn read(&self, ctx: &SourceContext, p: &Path) -> Result<Vec<Record>, AdapterError> {
            let body = std::fs::read_to_string(ctx.root.join(p))?;
            if body.contains("BROKEN") {
                return Err(AdapterError::Format("broken".into()));
            }
            let path = rel_string(p);
            Ok(vec![Record {
                uid: format!("t:{path}"),
                kind: "doc".into(),
                title: path.clone(),
                body,
                tags: vec![],
                fields: BTreeMap::new(),
                links: vec![],
                source: SourceRef { source_id: ctx.source_id.clone(), path, location: None },
                updated_at: 0,
            }])
        }
    }
    struct TxtFactory;
    impl AdapterFactory for TxtFactory {
        fn name(&self) -> &str {
            "txt"
        }
        fn create(&self) -> Box<dyn Adapter> {
            Box::new(TxtAdapter)
        }
    }

    fn setup(root: &Path) -> (Indexer, Arc<Store>) {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let cfg = vec![SourceConfig {
            id: "s".into(),
            adapter: "txt".into(),
            path: root.to_path_buf(),
            options: BTreeMap::new(),
        }];
        let factories: Vec<Box<dyn AdapterFactory>> = vec![Box::new(TxtFactory)];
        (Indexer::new(&cfg, &factories, store.clone(), EventBus::default()), store)
    }

    fn hits(store: &Store, q: &str) -> usize {
        store.search(&SearchRequest { query: q.into(), kind: None, limit: 50 }).unwrap().len()
    }

    #[test]
    fn indexes_changes_and_deletions() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("a/.obsidian")).unwrap();
        std::fs::write(root.join("a/one.txt"), "grub2-mkconfig 실행").unwrap();
        std::fs::write(root.join("a/.obsidian/x.txt"), "hidden grub2").unwrap();
        std::fs::write(root.join("~$lock.txt"), "grub2 lock").unwrap();
        std::fs::write(root.join("note.md"), "grub2 other ext").unwrap();
        let (ix, store) = setup(root);

        let st = ix.run().unwrap();
        assert_eq!(st.sources[0].files, 1);
        assert_eq!(st.sources[0].changed, 1);
        assert_eq!(hits(&store, "grub2"), 1);

        // 변경 없음 → 다시 읽지 않음
        let st = ix.run().unwrap();
        assert_eq!(st.sources[0].changed, 0);

        // 내용 변경 (크기가 달라지게)
        std::fs::write(root.join("a/one.txt"), "dracut 재생성 명령").unwrap();
        let st = ix.run().unwrap();
        assert_eq!(st.sources[0].changed, 1);
        assert_eq!(hits(&store, "grub2"), 0);
        assert_eq!(hits(&store, "dracut"), 1);

        // 삭제
        std::fs::remove_file(root.join("a/one.txt")).unwrap();
        let st = ix.run().unwrap();
        assert_eq!(st.sources[0].removed, 1);
        assert_eq!(hits(&store, "dracut"), 0);
    }

    #[test]
    fn rel_paths_are_nfc() {
        // macOS 폴더 이름이 NFD("기" = ᄀ + ᅵ)여도 NFC 로 맞춘다
        assert_eq!(rel_string(Path::new("\u{1100}\u{1175}술 문서/a.md")), "기술 문서/a.md");
    }

    #[test]
    fn missing_root_keeps_existing_index() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("vault");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("one.txt"), "multipath 설정").unwrap();
        let (ix, store) = setup(&root);
        ix.run().unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        let st = ix.run().unwrap();
        assert!(!st.sources[0].available);
        assert!(!st.warnings.is_empty());
        assert_eq!(hits(&store, "multipath"), 1);
    }

    #[test]
    fn read_error_keeps_previous_content_and_retries() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("one.txt"), "bonding 설정").unwrap();
        let (ix, store) = setup(root);
        ix.run().unwrap();
        std::fs::write(root.join("one.txt"), "bonding BROKEN now").unwrap();
        let st = ix.run().unwrap();
        assert_eq!(st.warnings.len(), 1);
        assert_eq!(hits(&store, "bonding"), 1);
        // 다음 실행에서도 다시 시도 (여전히 실패 경고)
        let st = ix.run().unwrap();
        assert_eq!(st.warnings.len(), 1);
    }

    #[test]
    fn unknown_adapter_is_reported() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let cfg = vec![SourceConfig {
            id: "x".into(),
            adapter: "nope".into(),
            path: "/tmp".into(),
            options: BTreeMap::new(),
        }];
        let ix = Indexer::new(&cfg, &[], store, EventBus::default());
        let st = ix.run().unwrap();
        assert!(st.warnings[0].contains("알 수 없는 어댑터"));
    }
}
