//! 미리보기(계획 만들기)와 실행. 미리보기는 디스크를 바꾸지 않는다.

use crate::backup_cleanup;
use crate::classify::{Decision, Item, Rules, normalize};
use crate::filesystem::{Stamp, create_chain, is_link_at, present, validate_chain};
use crate::journal::Journal;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub version: u32,
    pub root: PathBuf,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub source: PathBuf,
    #[serde(flatten)]
    pub action: Action,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Move {
        destination: PathBuf,
        stamp: Stamp,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        proof: Option<backup_cleanup::CleanupProof>,
        reason: String,
    },
    Review {
        reason: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hint: Option<String>,
    },
    Skip {
        reason: String,
    },
}

impl Plan {
    pub fn count(&self) -> (usize, usize, usize) {
        let moves = self
            .entries
            .iter()
            .filter(|e| matches!(e.action, Action::Move { .. }))
            .count();
        let review = self
            .entries
            .iter()
            .filter(|e| matches!(e.action, Action::Review { .. }))
            .count();
        (moves, review, self.entries.len() - moves - review)
    }
}

/// 미리보기 옵션.
#[derive(Debug, Clone, Default)]
pub struct PlanOptions {
    /// Inbox 외에 OneDrive 최상위의 미정리 자료도 본다.
    pub include_root: bool,
    /// 예전 `99_미분류/ISO` 의 ISO 를 `05_설치파일/ISO` 로 옮긴다.
    pub include_legacy_iso: bool,
    /// 마지막 수정 후 이 시간이 지나야 옮긴다.
    pub min_age: Duration,
    /// 그대로 두기로 한 항목 (normalize 한 상대 경로)
    pub ignored: HashSet<String>,
}

/// 계획의 원본·목적지가 허용 범위인지 검사한다 (규칙 파일의 폴더 구조 기준).
#[derive(Debug, Clone)]
pub struct RouteGuard {
    tops: Vec<String>,
    inbox: String,
    protected: Vec<String>,
}

impl RouteGuard {
    pub fn new(rules: &Rules) -> Self {
        let l = &rules.layout;
        Self {
            tops: l.top_names().map(String::from).collect(),
            inbox: l.inbox.clone(),
            protected: l.protected_roots.clone(),
        }
    }

    /// 정리기가 건드리지 않는 최상위 이름인지 (분류 폴더 + 고정 폴더).
    pub fn protected_root(&self, name: &str) -> bool {
        let n = normalize(name);
        self.tops.iter().any(|f| normalize(f) == n)
            || self.protected.iter().any(|f| normalize(f) == n)
    }

    pub fn check(&self, source: &Path, destination: &Path) -> Result<()> {
        if destination.starts_with(backup_cleanup::HOLD) {
            return backup_cleanup::validate_route(source, destination);
        }
        let parts: Vec<_> = source.iter().collect();
        let top = parts
            .first()
            .and_then(|component| component.to_str())
            .context("이동할 원본 경로")?;
        ensure!(
            (parts.len() == 1 && !self.protected_root(top))
                || (parts.len() == 2 && top == self.inbox)
                || (parts.len() == 3
                    && top == "99_미분류"
                    && parts[1] == "ISO"
                    && source
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("iso"))
                    && destination.starts_with("05_설치파일/ISO")),
            "계획의 원본은 Inbox 직속 항목 또는 미정리 최상위 항목이어야 합니다."
        );
        let destination_root = destination
            .iter()
            .next()
            .and_then(|component| component.to_str());
        ensure!(
            destination.components().count() >= 2
                && self.tops.iter().any(|name| Some(name.as_str()) == destination_root
                    && *name != self.inbox
                    && name != "98_Logs"),
            "계획의 목적지는 분류 폴더 아래여야 합니다."
        );
        Ok(())
    }
}

/// 분류 폴더를 만든다. 고객사마다 문서 유형 폴더, 기술 분류마다 폴더를 만든다. 이미 있으면 그대로 둔다.
pub fn initialize(root: &Path, rules: &Rules) -> Result<()> {
    let l = &rules.layout;
    for node in &l.folders {
        create_chain(root, Path::new(&node.name))?;
        for child in &node.children {
            create_chain(root, &Path::new(&node.name).join(child))?;
        }
    }
    for name in rules.customer_names() {
        for kind in l.customer_subfolders() {
            create_chain(root, &Path::new(&l.customer_root).join(name).join(kind))?;
        }
    }
    for name in rules.tech_names() {
        create_chain(root, &Path::new(&l.tech_root).join(name))?;
    }
    Ok(())
}

pub fn build_plan(root: &Path, rules: &Rules, opts: &PlanOptions) -> Result<Plan> {
    let guard = RouteGuard::new(rules);
    let mut entries = vec![];
    let mut reserved = HashSet::new();
    let inbox = validate_chain(root, Path::new(&rules.layout.inbox))?;
    let mut sources = vec![];
    if present(&inbox)? {
        sources.push((inbox, false, false));
    }
    if opts.include_root {
        sources.push((root.to_owned(), true, false));
    }
    if opts.include_legacy_iso {
        let path = validate_chain(root, Path::new("99_미분류/ISO"))?;
        if present(&path)? {
            sources.push((path, false, true));
        }
    }
    for (directory, at_root, iso_only) in sources {
        let mut children = fs::read_dir(&directory)
            .with_context(|| format!("폴더 열기: {}", directory.display()))?
            .collect::<io::Result<Vec<_>>>()?;
        children.sort_by_key(|entry| entry.file_name());
        for child in children {
            let absolute = child.path();
            let relative = absolute.strip_prefix(root)?.to_owned();
            if let Some(name) = child.file_name().to_str() {
                if at_root && (guard.protected_root(name) || meta_system_name(name)) {
                    continue;
                }
                if name.starts_with('.') {
                    // .DS_Store 같은 시스템 파일은 목록에도 올리지 않는다.
                    continue;
                }
            }
            if iso_only
                && !absolute
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("iso"))
            {
                continue;
            }
            if opts.ignored.contains(&normalize(&relative.to_string_lossy())) {
                entries.push(Entry {
                    source: relative,
                    action: Action::Skip {
                        reason: "그대로 두기로 한 항목".into(),
                    },
                });
                continue;
            }
            let action = plan_item(root, &absolute, rules, at_root, opts.min_age, &mut reserved)
                .unwrap_or_else(|err| Action::Review {
                    reason: format!("항목을 안전하게 검사할 수 없습니다: {err:#}"),
                    hint: None,
                });
            entries.push(Entry {
                source: relative,
                action,
            });
        }
    }
    Ok(Plan {
        version: 1,
        root: root.to_owned(),
        entries,
    })
}

fn meta_system_name(name: &str) -> bool {
    name.starts_with('.') || name.eq_ignore_ascii_case("desktop.ini")
}

fn plan_item(
    root: &Path,
    absolute: &Path,
    rules: &Rules,
    at_root: bool,
    min_age: Duration,
    reserved: &mut HashSet<String>,
) -> Result<Action> {
    let Some(name) = absolute.file_name().and_then(|s| s.to_str()) else {
        return Ok(Action::Review {
            reason: "UTF-8 파일명을 읽을 수 없습니다.".into(),
            hint: None,
        });
    };
    let meta = fs::symlink_metadata(absolute)?;
    if is_link_at(absolute, &meta) || (!meta.is_file() && !meta.is_dir()) {
        return Ok(Action::Review {
            reason: "링크 또는 특수 파일입니다.".into(),
            hint: None,
        });
    }
    let decision = rules.classify_item(Item {
        name,
        directory: meta.is_dir(),
        at_root,
    });
    match decision {
        Decision::Review { reason, hint } => Ok(Action::Review { reason, hint }),
        Decision::Skip { reason } => Ok(Action::Skip { reason }),
        Decision::Move { folder, reason } => {
            let (stamp, latest) = Stamp::snapshot(absolute)?;
            if SystemTime::now().duration_since(latest).unwrap_or_default() < min_age {
                return Ok(Action::Skip {
                    reason: format!("마지막 수정 후 대기 시간 미경과 (→ {folder})"),
                });
            }
            let destination =
                choose_destination(root, Path::new(&folder), name, stamp.directory, reserved)?;
            Ok(Action::Move {
                destination,
                stamp,
                proof: None,
                reason,
            })
        }
    }
}

/// 같은 이름이 있으면 `_1`, `_2` … 를 붙인 목적지를 고른다 (덮어쓰지 않음).
pub fn choose_destination(
    root: &Path,
    folder: &Path,
    name: &str,
    directory: bool,
    reserved: &mut HashSet<String>,
) -> Result<PathBuf> {
    validate_chain(root, folder)?;
    let path = Path::new(name);
    for suffix in 0..=10_000 {
        let name = match (suffix, directory, path.extension().and_then(|s| s.to_str())) {
            (0, _, _) => name.to_owned(),
            (_, false, Some(ext)) => format!(
                "{}_{suffix}.{ext}",
                path.file_stem()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
            ),
            _ => format!("{name}_{suffix}"),
        };
        let candidate = folder.join(name);
        let key = normalize(&candidate.to_string_lossy());
        if !reserved.contains(&key) && !present(&root.join(&candidate))? {
            reserved.insert(key);
            return Ok(candidate);
        }
    }
    bail!("중복 파일명에 사용할 수 있는 번호를 찾지 못했습니다.")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MoveLine {
    pub source: String,
    pub destination: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub message: String,
}

/// 실행 결과.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ApplyReport {
    pub moved: Vec<MoveLine>,
    /// 이미 옮겨져 있던 항목 (같은 계획을 다시 실행)
    pub already: Vec<MoveLine>,
    /// 미리보기 이후 원본·목적지가 바뀌어 보류 (다음 미리보기에서 다시 계획)
    pub changed: Vec<MoveLine>,
    pub failed: Vec<MoveLine>,
}

fn line(source: &Path, destination: &Path, message: impl Into<String>) -> MoveLine {
    MoveLine {
        source: source.display().to_string(),
        destination: destination.display().to_string(),
        message: message.into(),
    }
}

/// 계획의 이동 항목 중 `select` 가 고른 것만 실행한다.
/// 중단된 이동이 남으면 오류를 돌려준다 (먼저 복구해야 함).
pub fn apply(
    root: &Path,
    journal: &Journal,
    plan: &Plan,
    mut select: impl FnMut(&Entry) -> bool,
) -> Result<ApplyReport> {
    let mut report = ApplyReport::default();
    for entry in &plan.entries {
        let Action::Move {
            destination,
            stamp,
            proof,
            ..
        } = &entry.action
        else {
            continue;
        };
        if !select(entry) {
            continue;
        }
        let checked = (|| -> Result<(PathBuf, PathBuf)> {
            let source = validate_chain(root, &entry.source)?;
            let target = validate_chain(root, destination)?;
            journal.guard().check(&entry.source, destination)?;
            Ok((source, target))
        })();
        let (source, target) = match checked {
            Ok(v) => v,
            Err(err) => {
                report.failed.push(line(&entry.source, destination, format!("{err:#}")));
                continue;
            }
        };
        if !present(&source)? && present(&target)? && Stamp::read(&target)?.same_object(stamp) {
            report.already.push(line(&entry.source, destination, ""));
            continue;
        }
        if present(&target)?
            || Stamp::snapshot(&source)
                .ok()
                .map(|(current, _)| current)
                .as_ref()
                != Some(stamp)
        {
            report.changed.push(line(
                &entry.source,
                destination,
                "미리보기 이후 원본이나 목적지가 바뀌었습니다",
            ));
            continue;
        }
        if let Err(err) = journal.execute(&entry.source, destination, stamp.clone(), proof.clone()) {
            if !journal.pending()?.is_empty() {
                return Err(err).context("중단된 이동은 복구를 먼저 실행하십시오");
            }
            report.failed.push(line(&entry.source, destination, format!("{err:#}")));
            continue;
        }
        report.moved.push(line(&entry.source, destination, ""));
    }
    Ok(report)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RecoverReport {
    pub recovered: Vec<String>,
    pub failed: Vec<String>,
}

pub fn recover_all(journal: &Journal) -> Result<RecoverReport> {
    let mut report = RecoverReport::default();
    for path in journal.pending()? {
        match journal.recover(&path) {
            Ok(message) => report.recovered.push(message),
            Err(err) => report.failed.push(format!("{}: {err:#}", path.display())),
        }
    }
    Ok(report)
}
