//! 원본 쓰기. 플러그인은 이 부품을 거쳐서만 원본(OneDrive 폴더)에 쓴다.
//!
//! 안전장치
//! - 경로 검사: 원본 폴더 밖(`..`), 숨김 파일·폴더, 허용되지 않은 확장자는 거절
//! - 충돌 확인: 읽을 때 받은 버전(내용 해시)과 지금 파일이 다르면 거절 (다른 PC에서 바뀐 경우)
//! - 잠금 확인: Office 잠금 파일(`~$이름`)이 있으면 거절 (Excel에서 열고 있는 경우)
//! - 백업: 덮어쓰기 전 원래 파일을 `data_dir/backups/` 에 복사 (OneDrive 밖)
//! - 안전한 저장: 같은 폴더의 임시 파일에 쓴 뒤 이름 바꾸기
//! - 기록: `data_dir/write-log.jsonl` 에 언제 무엇을 썼는지 남김

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ewm_core_api::{FileVersion, SourceWriter, WritableSource, WriteError};
use walkdir::WalkDir;

use crate::config::SourceConfig;

const ALLOWED_EXT: &[&str] = &["md", "xlsx"];

pub struct FsWriter {
    sources: Vec<SourceConfig>,
    data_dir: PathBuf,
}

impl FsWriter {
    pub fn new(sources: &[SourceConfig], data_dir: &Path) -> Self {
        Self { sources: sources.to_vec(), data_dir: data_dir.to_path_buf() }
    }

    fn root(&self, source_id: &str) -> Result<&Path, WriteError> {
        self.sources
            .iter()
            .find(|s| s.id == source_id)
            .map(|s| s.path.as_path())
            .ok_or_else(|| WriteError::NoSource(source_id.into()))
    }

    fn resolve(&self, source_id: &str, rel: &str) -> Result<PathBuf, WriteError> {
        let root = self.root(source_id)?;
        check_rel_path(rel)?;
        Ok(root.join(rel))
    }

    fn backup(&self, source_id: &str, rel: &str, full: &Path) -> Result<(), WriteError> {
        let stamp = timestamp();
        let dest = self.data_dir.join("backups").join(source_id).join(format!("{rel}.{stamp}"));
        if let Some(d) = dest.parent() {
            std::fs::create_dir_all(d).map_err(io)?;
        }
        std::fs::copy(full, &dest).map_err(io)?;
        Ok(())
    }

    fn log(&self, action: &str, source_id: &str, rel: &str, bytes: usize) {
        let line = format!(
            "{{\"time\":{},\"action\":\"{}\",\"source\":\"{}\",\"path\":\"{}\",\"bytes\":{}}}\n",
            now_secs(),
            action,
            json_escape(source_id),
            json_escape(rel),
            bytes
        );
        let _ = std::fs::create_dir_all(&self.data_dir);
        if let Ok(mut f) =
            std::fs::OpenOptions::new().create(true).append(true).open(self.data_dir.join("write-log.jsonl"))
        {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

impl SourceWriter for FsWriter {
    fn sources(&self) -> Vec<WritableSource> {
        self.sources
            .iter()
            .map(|s| WritableSource { id: s.id.clone(), adapter: s.adapter.clone(), options: s.options.clone() })
            .collect()
    }

    fn folders(&self, source_id: &str) -> Result<Vec<String>, WriteError> {
        let root = self.root(source_id)?;
        let mut out = Vec::new();
        for e in WalkDir::new(root)
            .max_depth(4)
            .into_iter()
            .filter_entry(|e| e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'))
            .flatten()
        {
            if e.depth() > 0 && e.file_type().is_dir() {
                if let Ok(rel) = e.path().strip_prefix(root) {
                    out.push(rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"));
                }
            }
            if out.len() >= 500 {
                break;
            }
        }
        out.sort();
        Ok(out)
    }

    fn exists(&self, source_id: &str, rel: &str) -> Result<bool, WriteError> {
        Ok(self.resolve(source_id, rel)?.exists())
    }

    fn read(&self, source_id: &str, rel: &str) -> Result<(Vec<u8>, FileVersion), WriteError> {
        let full = self.resolve(source_id, rel)?;
        let data = std::fs::read(&full).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                WriteError::NotFound(rel.into())
            } else {
                io(e)
            }
        })?;
        let v = version_of(&data);
        Ok((data, v))
    }

    fn write(
        &self,
        source_id: &str,
        rel: &str,
        content: &[u8],
        expected: Option<&FileVersion>,
    ) -> Result<FileVersion, WriteError> {
        let full = self.resolve(source_id, rel)?;
        let dir = full.parent().ok_or_else(|| WriteError::BadPath(rel.into()))?;
        let name = full.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if dir.join(format!("~${name}")).exists() {
            return Err(WriteError::Locked(rel.into()));
        }
        match expected {
            None => {
                if full.exists() {
                    return Err(WriteError::AlreadyExists(rel.into()));
                }
                std::fs::create_dir_all(dir).map_err(io)?;
            }
            Some(v) => {
                let current = std::fs::read(&full).map_err(|e| {
                    if e.kind() == std::io::ErrorKind::NotFound {
                        WriteError::NotFound(rel.into())
                    } else {
                        io(e)
                    }
                })?;
                if &version_of(&current) != v {
                    return Err(WriteError::Conflict(rel.into()));
                }
                self.backup(source_id, rel, &full)?;
            }
        }
        let tmp = dir.join(format!(".ewm-tmp-{}-{name}", std::process::id()));
        let res = (|| {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(content)?;
            f.sync_all()?;
            std::fs::rename(&tmp, &full)
        })();
        if let Err(e) = res {
            let _ = std::fs::remove_file(&tmp);
            return Err(io(e));
        }
        self.log(if expected.is_some() { "update" } else { "create" }, source_id, rel, content.len());
        tracing::info!("원본 저장: [{source_id}] {rel} ({}바이트)", content.len());
        Ok(version_of(content))
    }
}

/// 원본 기준 상대 경로 검사.
pub fn check_rel_path(rel: &str) -> Result<(), WriteError> {
    let bad = || WriteError::BadPath(rel.into());
    if rel.is_empty() || rel.starts_with('/') || rel.contains('\\') || rel.contains('\0') || rel.len() > 400 {
        return Err(bad());
    }
    for part in rel.split('/') {
        if part.is_empty() || part == "." || part == ".." || part.starts_with('.') || part.starts_with("~$") {
            return Err(bad());
        }
        if part.chars().any(|c| c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
            return Err(bad());
        }
    }
    let ext = rel.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    if !ALLOWED_EXT.contains(&ext.as_str()) {
        return Err(bad());
    }
    Ok(())
}

/// 내용 해시 (FNV-1a 64비트) + 길이.
pub fn version_of(data: &[u8]) -> FileVersion {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    FileVersion(format!("{h:016x}-{}", data.len()))
}

fn io(e: std::io::Error) -> WriteError {
    WriteError::Io(e.to_string())
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn timestamp() -> String {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    format!("{}{:03}", d.as_secs(), d.subsec_millis())
}

fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn setup() -> (tempfile::TempDir, FsWriter) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("vault");
        std::fs::create_dir_all(root.join("Linux")).unwrap();
        std::fs::create_dir_all(root.join(".obsidian")).unwrap();
        let src = SourceConfig { id: "v".into(), adapter: "obsidian".into(), path: root, options: BTreeMap::new() };
        let w = FsWriter::new(&[src], &dir.path().join("data"));
        (dir, w)
    }

    #[test]
    fn rejects_bad_paths() {
        for p in ["../x.md", "/etc/x.md", "a/../b.md", ".obsidian/x.md", "a/.hidden.md", "x.sh", "a//b.md", "~$a.xlsx", "a:b.md"] {
            assert!(check_rel_path(p).is_err(), "{p}");
        }
        for p in ["Linux/새 문서.md", "고객사.xlsx", "a/b/c (1).md"] {
            assert!(check_rel_path(p).is_ok(), "{p}");
        }
    }

    #[test]
    fn create_then_update_with_conflict_check_and_backup() {
        let (dir, w) = setup();
        let v1 = w.write("v", "Linux/a.md", b"one", None).unwrap();
        assert!(matches!(w.write("v", "Linux/a.md", b"dup", None), Err(WriteError::AlreadyExists(_))));
        let (data, v) = w.read("v", "Linux/a.md").unwrap();
        assert_eq!(data, b"one");
        assert_eq!(v, v1);
        let v2 = w.write("v", "Linux/a.md", b"two", Some(&v1)).unwrap();
        // 오래된 버전으로 쓰면 충돌
        assert!(matches!(w.write("v", "Linux/a.md", b"three", Some(&v1)), Err(WriteError::Conflict(_))));
        assert_eq!(w.read("v", "Linux/a.md").unwrap().0, b"two");
        assert_ne!(v1, v2);
        // 백업과 기록
        let backups: Vec<_> = std::fs::read_dir(dir.path().join("data/backups/v/Linux")).unwrap().collect();
        assert_eq!(backups.len(), 1);
        let log = std::fs::read_to_string(dir.path().join("data/write-log.jsonl")).unwrap();
        assert_eq!(log.lines().count(), 2);
        // 임시 파일이 남지 않음
        let names: Vec<String> = std::fs::read_dir(dir.path().join("vault/Linux"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["a.md"]);
    }

    #[test]
    fn locked_file_is_refused() {
        let (dir, w) = setup();
        std::fs::write(dir.path().join("vault/~$고객사.xlsx"), b"lock").unwrap();
        assert!(matches!(w.write("v", "고객사.xlsx", b"x", None), Err(WriteError::Locked(_))));
    }

    #[test]
    fn folders_skip_hidden() {
        let (_d, w) = setup();
        assert_eq!(w.folders("v").unwrap(), vec!["Linux"]);
        assert!(matches!(w.folders("nope"), Err(WriteError::NoSource(_))));
    }
}
