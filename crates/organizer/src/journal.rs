use crate::backup_cleanup::{self, CleanupProof};
use crate::plan::RouteGuard;
use crate::filesystem::{
    Stamp, create_chain, present, rename_exclusive, sync_parent, validate_chain,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Debug, Serialize, Deserialize)]
pub struct Intent {
    source: PathBuf,
    destination: PathBuf,
    stamp: Stamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    proof: Option<CleanupProof>,
}

pub struct Journal {
    root: PathBuf,
    directory: PathBuf,
    guard: RouteGuard,
    _lock: File,
}

impl Journal {
    pub fn open(root: &Path, state_dir: &Path, guard: RouteGuard) -> Result<Self> {
        // A stable local lock filename also makes it possible to recover abandoned runs.
        let absolute = std::path::absolute(state_dir)?;
        let mut existing = absolute.as_path();
        while !present(existing)? {
            existing = existing
                .parent()
                .context("상태 폴더 상위 경로를 확인할 수 없습니다")?;
        }
        ensure!(
            !existing.canonicalize()?.starts_with(root),
            "복구 기록은 OneDrive 바깥에 저장하십시오."
        );
        fs::create_dir_all(state_dir).context("로컬 상태 폴더 생성")?;
        let directory = state_dir.canonicalize()?;
        ensure!(
            !directory.starts_with(root),
            "복구 기록은 OneDrive 바깥의 로컬 폴더에 저장하십시오."
        );
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join("organizer.lock"))?;
        lock.try_lock()
            .context("다른 정리 실행이 사용 중이거나 상태 잠금을 열 수 없습니다")?;
        let root_record = directory.join("root.json");
        if present(&root_record)? {
            let recorded: PathBuf = serde_json::from_slice(&fs::read(&root_record)?)?;
            ensure!(
                recorded == root,
                "이 상태 폴더는 다른 OneDrive 루트에 연결되어 있습니다: {}",
                recorded.display()
            );
        } else {
            write_record(&root_record, root)?;
        }
        Ok(Self {
            directory,
            root: root.to_owned(),
            guard,
            _lock: lock,
        })
    }

    pub fn guard(&self) -> &RouteGuard {
        &self.guard
    }

    /// 끝난 기록 (done, stale, failed) 의 개수.
    pub fn finished_count(&self) -> Result<usize> {
        let mut n = 0;
        for entry in fs::read_dir(&self.directory)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if [".done.json", ".stale.json", ".failed.json"].iter().any(|s| name.ends_with(s)) {
                n += 1;
            }
        }
        Ok(n)
    }

    pub fn execute(
        &self,
        source: &Path,
        destination: &Path,
        stamp: Stamp,
        proof: Option<CleanupProof>,
    ) -> Result<()> {
        let intent = Intent {
            source: source.to_owned(),
            destination: destination.to_owned(),
            stamp,
            proof,
        };
        let id = format!(
            "{}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos(),
            std::process::id()
        );
        let pending = self.directory.join(format!("{id}.pending.json"));
        let (from, to) = self.paths(&intent)?;
        ensure!(!present(&to)?, "목적지가 이미 존재합니다: {}", to.display());
        self.check_source(&from, &intent.stamp)?;
        self.check_cleanup(&intent)?;
        let parent = intent
            .destination
            .parent()
            .context("목적지 폴더가 없습니다")?;
        create_chain(&self.root, parent)?;
        write_record(&pending, &intent)?;
        self.move_and_commit(&pending, &intent, &from, &to)
    }

    pub fn pending(&self) -> Result<Vec<PathBuf>> {
        let mut entries = vec![];
        for entry in fs::read_dir(&self.directory)? {
            let entry = entry?;
            if entry
                .file_name()
                .to_string_lossy()
                .ends_with(".pending.json")
            {
                entries.push(entry.path());
            }
        }
        entries.sort();
        Ok(entries)
    }

    pub fn recover(&self, pending: &Path) -> Result<String> {
        let intent: Intent =
            serde_json::from_slice(&fs::read(pending)?).context("복구 기록 JSON 확인")?;
        let (from, to) = self.paths(&intent)?;
        match (present(&from)?, present(&to)?) {
            (true, false) => {
                let (current, _) = Stamp::snapshot(&from)?;
                if current != intent.stamp {
                    self.finish(pending, "stale")?;
                    return Ok(format!(
                        "원본이 바뀌어 이동을 보류했습니다. 새 미리보기가 필요합니다: {}",
                        intent.source.display()
                    ));
                }
                if let Err(err) = self.check_cleanup(&intent) {
                    self.finish(pending, "stale")?;
                    return Ok(format!(
                        "분리 조건 재확인 필요: {}: {err:#}",
                        intent.source.display()
                    ));
                }
                self.move_and_commit(pending, &intent, &from, &to)?;
            }
            (false, true) => {
                ensure!(
                    Stamp::read(&to)?.same_object(&intent.stamp),
                    "목적지 항목이 원래 이동할 항목과 다릅니다: {}",
                    to.display()
                );
                sync_parent(&from)?;
                sync_parent(&to)?;
                self.commit(pending)?;
            }
            (true, true) => bail!(
                "원본과 목적지가 모두 존재합니다. 두 항목을 검토하십시오: {} → {}",
                from.display(),
                to.display()
            ),
            (false, false) => bail!(
                "원본과 목적지를 모두 찾을 수 없습니다: {} → {}",
                from.display(),
                to.display()
            ),
        }
        Ok(format!(
            "{} → {}",
            intent.source.display(),
            intent.destination.display()
        ))
    }

    fn paths(&self, intent: &Intent) -> Result<(PathBuf, PathBuf)> {
        let from = validate_chain(&self.root, &intent.source)?;
        let to = validate_chain(&self.root, &intent.destination)?;
        self.guard.check(&intent.source, &intent.destination)?;
        ensure!(
            from != to && !to.starts_with(&from),
            "원본 안으로 이동할 수 없습니다."
        );
        Ok((from, to))
    }

    fn check_source(&self, from: &Path, expected: &Stamp) -> Result<()> {
        ensure!(
            Stamp::snapshot(from)?.0 == *expected,
            "원본이 계획 이후 변경되었습니다: {}",
            from.display()
        );
        Ok(())
    }

    fn move_and_commit(
        &self,
        pending: &Path,
        intent: &Intent,
        from: &Path,
        to: &Path,
    ) -> Result<()> {
        let parent = intent
            .destination
            .parent()
            .context("목적지 폴더가 없습니다")?;
        create_chain(&self.root, parent)?;
        self.check_source(from, &intent.stamp)?;
        self.check_cleanup(intent)?;
        if let Err(err) = rename_exclusive(from, to) {
            // A failed system call that leaves the original alone may be replanned.
            if matches!(present(to), Ok(false))
                && Stamp::read(from).is_ok_and(|stamp| stamp.same_object(&intent.stamp))
            {
                self.finish(pending, "failed")?;
            }
            return Err(err).with_context(|| {
                format!("덮어쓰기 없는 이동: {} → {}", from.display(), to.display())
            });
        }
        sync_parent(from)?;
        sync_parent(to)?;
        self.commit(pending)
    }

    fn check_cleanup(&self, intent: &Intent) -> Result<()> {
        if intent.destination.starts_with(backup_cleanup::HOLD) {
            let proof = intent
                .proof
                .as_ref()
                .context("백업 정리 근거가 없습니다.")?;
            backup_cleanup::check(&self.root, &intent.source, &intent.destination, proof)?;
        }
        Ok(())
    }

    fn commit(&self, pending: &Path) -> Result<()> {
        self.finish(pending, "done")
    }

    fn finish(&self, pending: &Path, status: &str) -> Result<()> {
        let name = pending
            .file_name()
            .and_then(|s| s.to_str())
            .context("복구 기록 파일명")?;
        let id = name
            .strip_suffix(".pending.json")
            .context("복구 기록 확장자")?;
        rename_exclusive(pending, &self.directory.join(format!("{id}.{status}.json")))?;
        sync_parent(pending)?;
        Ok(())
    }
}

fn write_record(path: &Path, record: &(impl Serialize + ?Sized)) -> Result<()> {
    let mut temp = path.as_os_str().to_os_string();
    temp.push(format!(".{}.tmp", std::process::id()));
    let temp = PathBuf::from(temp);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    serde_json::to_writer(&mut file, record)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    drop(file);
    rename_exclusive(&temp, path)?;
    sync_parent(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> Result<(tempfile::TempDir, tempfile::TempDir, Journal, Intent)> {
        let root = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let journal = Journal::open(&root.path().canonicalize()?, state.path(), crate::test_guard())?;
        let source = PathBuf::from("00_Inbox/item");
        let destination = PathBuf::from("01_고객사/test/프로젝트/item");
        fs::create_dir_all(root.path().join(&source))?;
        fs::write(root.path().join(&source).join("kept.txt"), b"keep")?;
        let stamp = Stamp::snapshot(&root.path().join(&source))?.0;
        Ok((
            root,
            state,
            journal,
            Intent {
                source,
                destination,
                stamp,
                proof: None,
            },
        ))
    }

    #[test]
    fn pending_before_rename_resumes() -> Result<()> {
        let (root, state, journal, intent) = setup()?;
        let pending = state.path().join("test.pending.json");
        write_record(&pending, &intent)?;
        journal.recover(&pending)?;
        assert_eq!(
            fs::read(root.path().join(intent.destination).join("kept.txt"))?,
            b"keep"
        );
        assert!(journal.pending()?.is_empty());
        Ok(())
    }

    #[test]
    fn pending_after_rename_is_reconciled() -> Result<()> {
        let (root, state, journal, intent) = setup()?;
        let pending = state.path().join("test.pending.json");
        write_record(&pending, &intent)?;
        let destination = root.path().join(&intent.destination);
        fs::create_dir_all(destination.parent().unwrap())?;
        rename_exclusive(&root.path().join(&intent.source), &destination)?;
        journal.recover(&pending)?;
        assert!(state.path().join("test.done.json").is_file());
        Ok(())
    }

    #[test]
    fn conflicting_destination_is_preserved() -> Result<()> {
        let (root, state, journal, intent) = setup()?;
        let pending = state.path().join("test.pending.json");
        write_record(&pending, &intent)?;
        let destination = root.path().join(&intent.destination);
        fs::create_dir_all(&destination)?;
        assert!(rename_exclusive(&root.path().join(&intent.source), &destination).is_err());
        assert!(journal.recover(&pending).is_err());
        assert!(root.path().join(intent.source).join("kept.txt").is_file());
        assert!(destination.is_dir() && pending.exists());
        Ok(())
    }

    #[test]
    fn changed_pending_source_can_be_replanned() -> Result<()> {
        let (root, state, journal, intent) = setup()?;
        let pending = state.path().join("test.pending.json");
        write_record(&pending, &intent)?;
        let edited = root.path().join(&intent.source).join("kept.txt");
        fs::write(&edited, b"changed since preview")?;
        journal.recover(&pending)?;
        assert_eq!(fs::read(edited)?, b"changed since preview");
        assert!(!root.path().join(intent.destination).exists());
        assert!(journal.pending()?.is_empty());
        assert!(state.path().join("test.stale.json").is_file());
        Ok(())
    }
}
