use crate::{
    filesystem::{Stamp, is_link_at, validate_chain},
    plan::{Action, Entry, Plan, choose_destination},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, Metadata},
    io::{BufReader, Read},
    path::{Path, PathBuf},
};
use unicode_normalization::UnicodeNormalization;

pub const HOLD: &str = "91_정리후보";
const SCOPES: &[&str] = &["EOS/04. Archive", "EOS/OLD"];
const LIVE: &[&str] = &[
    "01_고객사",
    "02_기술문서",
    "04_사내업무",
    "07_표준양식",
    "08_교육",
];
const EMPTY_DIR: &str = "빈 폴더";
const EMPTY_FILE: &str = "빈 파일";
const DUPLICATE: &str = "확인된 중복";
const MAX_DUPLICATE_BYTES: u64 = 50 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CleanupProof {
    EmptyDirectory,
    EmptyText,
    Duplicate { retained: PathBuf, sha256: String },
}

impl CleanupProof {
    fn category(&self) -> &'static str {
        match self {
            Self::EmptyDirectory => EMPTY_DIR,
            Self::EmptyText => EMPTY_FILE,
            Self::Duplicate { .. } => DUPLICATE,
        }
    }
}

pub fn build(root: &Path, allow_download: bool) -> Result<Plan> {
    let mut index: HashMap<(String, u64), Vec<PathBuf>> = HashMap::new();
    for prefix in LIVE {
        let folder = validate_chain(root, Path::new(prefix))?;
        if !folder.is_dir() {
            continue;
        }
        visit(&folder, &mut |path, meta| {
            if let Some(key) = duplicate_key(path, meta) {
                index.entry(key).or_default().push(path.to_owned());
            }
            Ok(())
        })?;
    }

    let mut entries = Vec::new();
    let mut reserved = HashSet::new();
    for scope in SCOPES {
        let folder = validate_chain(root, Path::new(scope))?;
        ensure!(
            folder.is_dir(),
            "백업 폴더를 확인하십시오: {}",
            folder.display()
        );
        visit(&folder, &mut |path, meta| {
            let source = path.strip_prefix(root)?.to_owned();
            // Empty containers at the top of each archive are standalone.
            // Deeper empty directories can be part of a project or installed tool.
            let top_empty_dir = meta.is_dir()
                && source.components().count() <= 4
                && fs::read_dir(path)?.next().transpose()?.is_none();
            let empty_text = meta.is_file()
                && meta.len() == 0
                && source.components().count() <= 4
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"));
            let proof = if top_empty_dir {
                CleanupProof::EmptyDirectory
            } else if empty_text {
                CleanupProof::EmptyText
            } else {
                let Some(matches) = duplicate_key(path, meta).and_then(|key| index.get(&key))
                else {
                    return Ok(());
                };
                match find_duplicate(root, path, matches, allow_download) {
                    Ok(Some(proof)) => proof,
                    Ok(None) => return Ok(()),
                    Err(error) => {
                        entries.push(Entry {
                            source,
                            action: Action::Review {
                                reason: format!(
                                    "이름과 크기가 같은 문서의 중복 확인 보류: {error:#}"
                                ),
                                hint: None,
                            },
                        });
                        return Ok(());
                    }
                }
            };
            let target = Path::new(HOLD)
                .join(proof.category())
                .join(source.parent().unwrap());
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .context("정리 후보 파일명")?;
            let destination =
                choose_destination(root, &target, name, meta.is_dir(), &mut reserved)?;
            let stamp = Stamp::snapshot(path)?.0;
            let reason = match &proof {
                CleanupProof::EmptyDirectory => "비어 있는 보관 폴더",
                CleanupProof::EmptyText => "내용이 없는 0바이트 텍스트",
                CleanupProof::Duplicate { .. } => "현재 분류 폴더의 문서와 SHA-256 일치",
            };
            entries.push(Entry {
                source,
                action: Action::Move {
                    destination,
                    stamp,
                    proof: Some(proof),
                    reason: reason.into(),
                },
            });
            Ok(())
        })?;
    }
    Ok(Plan {
        version: 1,
        root: root.to_owned(),
        entries,
    })
}

pub fn validate_route(source: &Path, destination: &Path) -> Result<()> {
    let mut parts = destination.iter();
    ensure!(
        parts.next().is_some_and(|part| part == HOLD),
        "정리 후보 경로 확인"
    );
    let category = parts
        .next()
        .and_then(|part| part.to_str())
        .unwrap_or_default();
    ensure!(
        [EMPTY_DIR, EMPTY_FILE, DUPLICATE].contains(&category),
        "정리 후보 유형 확인"
    );
    ensure!(
        SCOPES
            .iter()
            .any(|scope| source.starts_with(scope) && source != Path::new(scope)),
        "EOS 보관본 내부 항목만 분리할 수 있습니다."
    );
    let rest: PathBuf = parts.collect();
    ensure!(
        rest.parent() == source.parent(),
        "정리 후보의 원본 상대 경로는 유지해야 합니다."
    );
    Ok(())
}

pub fn check(root: &Path, source: &Path, destination: &Path, proof: &CleanupProof) -> Result<()> {
    validate_route(source, destination)?;
    ensure!(
        destination.starts_with(Path::new(HOLD).join(proof.category())),
        "정리 이유와 목적지가 다릅니다."
    );
    let item = validate_chain(root, source)?;
    let meta = fs::symlink_metadata(&item)?;
    match proof {
        CleanupProof::EmptyDirectory => ensure!(
            meta.is_dir()
                && source.components().count() <= 4
                && fs::read_dir(&item)?.next().transpose()?.is_none(),
            "보관 폴더가 비어 있지 않거나 분리 범위를 벗어났습니다."
        ),
        CleanupProof::EmptyText => ensure!(
            meta.is_file()
                && meta.len() == 0
                && source.components().count() <= 4
                && source
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("txt")),
            "0바이트 일반 텍스트인지 다시 확인하십시오."
        ),
        CleanupProof::Duplicate { retained, sha256 } => {
            ensure!(
                LIVE.iter().any(|folder| retained.starts_with(folder)),
                "보존본은 현재 분류 폴더에 있어야 합니다."
            );
            let reference = validate_chain(root, retained)?;
            let reference_meta = fs::symlink_metadata(&reference)?;
            let key = duplicate_key(&item, &meta).context("백업 문서 확인")?;
            ensure!(
                Some(key) == duplicate_key(&reference, &reference_meta),
                "보존본 이름이나 크기가 바뀌었습니다."
            );
            ensure!(
                digest(&item)? == *sha256 && digest(&reference)? == *sha256,
                "보존본이나 백업 문서의 내용이 바뀌었습니다."
            );
        }
    }
    Ok(())
}

fn find_duplicate(
    root: &Path,
    source: &Path,
    matches: &[PathBuf],
    allow_download: bool,
) -> Result<Option<CleanupProof>> {
    let source_hash = digest_when_available(source, allow_download)?;
    let mut failure = None;
    for other in matches {
        match digest_when_available(other, allow_download) {
            Ok(hash) if hash == source_hash => {
                return Ok(Some(CleanupProof::Duplicate {
                    retained: other.strip_prefix(root)?.to_owned(),
                    sha256: hash,
                }));
            }
            Ok(_) => {}
            Err(error) => failure = Some(error),
        }
    }
    if let Some(error) = failure {
        return Err(error);
    }
    Ok(None)
}

fn duplicate_key(path: &Path, meta: &Metadata) -> Option<(String, u64)> {
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_DUPLICATE_BYTES {
        return None;
    }
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if !["doc", "docx", "xls", "xlsx", "ppt", "pptx", "pdf"].contains(&extension.as_str()) {
        return None;
    }
    Some((
        path.file_name()?
            .to_str()?
            .nfc()
            .flat_map(char::to_lowercase)
            .collect(),
        meta.len(),
    ))
}

fn visit(folder: &Path, visitor: &mut impl FnMut(&Path, &Metadata) -> Result<()>) -> Result<()> {
    let mut entries = fs::read_dir(folder)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if is_link_at(&path, &meta) {
            continue;
        }
        visitor(&path, &meta)?;
        if meta.is_dir() {
            visit(&path, visitor)?;
        }
    }
    Ok(())
}

fn digest_when_available(path: &Path, allow_download: bool) -> Result<String> {
    if !allow_download {
        let meta = fs::symlink_metadata(path)?;
        ensure!(locally_available(&meta), "온라인 전용 문서");
    }
    digest(path)
}

#[cfg(windows)]
fn locally_available(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x441000 == 0
}

#[cfg(unix)]
fn locally_available(meta: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.blocks() != 0
}

fn digest(path: &Path) -> Result<String> {
    let file =
        File::open(path).with_context(|| format!("문서를 읽을 수 없습니다: {}", path.display()))?;
    let mut reader = BufReader::new(file.take(MAX_DUPLICATE_BYTES + 1));
    let mut hash = Sha256::new();
    let mut bytes = 0;
    let mut buffer = [0u8; 32 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        bytes += read as u64;
        ensure!(
            bytes <= MAX_DUPLICATE_BYTES,
            "중복 검사 크기 한도를 넘어섰습니다."
        );
        hash.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_empty_items_and_verified_documents_enter_holding() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        for folder in ["EOS/04. Archive/empty", "EOS/OLD", "02_기술문서"] {
            fs::create_dir_all(root.join(folder))?;
        }
        fs::write(root.join("EOS/04. Archive/same.pdf"), b"same!")?;
        fs::write(root.join("02_기술문서/same.pdf"), b"same!")?;
        fs::write(root.join("EOS/OLD/different.pdf"), b"same size")?;
        fs::write(root.join("02_기술문서/different.pdf"), b"diff size")?;
        fs::write(root.join("EOS/OLD/blank.txt"), b"")?;
        fs::write(root.join("EOS/OLD/config.bak"), b"")?;
        let plan = build(&root, true)?;
        assert_eq!(plan.entries.len(), 3);
        for entry in &plan.entries {
            let Action::Move {
                destination,
                proof: Some(proof),
                ..
            } = &entry.action
            else {
                panic!("expected verified holding entry")
            };
            check(&root, &entry.source, destination, proof)?;
            assert!(!root.join(destination).exists());
        }
        let dupe = plan
            .entries
            .iter()
            .find(|entry| entry.source.ends_with("same.pdf"))
            .unwrap();
        let Action::Move {
            destination,
            proof: Some(proof),
            ..
        } = &dupe.action
        else {
            unreachable!()
        };
        fs::write(root.join("02_기술문서/same.pdf"), b"other")?;
        assert!(check(&root, &dupe.source, destination, proof).is_err());
        Ok(())
    }
}
