//! 대시보드와 주기 실행이 같이 쓰는 정리기 기능.
//!
//! 상태 폴더 (OneDrive 밖, 예: `~/ewm/data/organizer`)
//! - `journal/`        이동 전 기록과 복구 기록
//! - `plans/`          미리보기 결과 (승인할 때 이 계획의 파일 상태와 비교)
//! - `runs/`           실행 이력
//! - `rules-backups/`  규칙 파일을 고치기 전 백업
//! - `settings.json`   승인 방식, 주기, 대기 시간
//! - `ignored.json`    그대로 두기로 한 항목
//!
//! 사람이 읽는 실행 로그는 OneDrive `98_Logs/OneDrive_정리/YYYY-MM.md` 에 남긴다 ([`runlog`]).

use crate::classify::{Rules, normalize};
use crate::config::{RulesFile, check_folder};
use crate::filesystem::{Stamp, present, rename_exclusive, validate_chain};
use crate::journal::Journal;
use crate::plan::{
    self, Action, ApplyReport, Entry, MoveLine, Plan, PlanOptions, RecoverReport, RouteGuard,
    choose_destination,
};
use crate::runlog;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const KEEP_PLANS: usize = 50;
const KEEP_RUNS: usize = 500;

#[derive(Debug, Clone)]
pub struct ServiceConfig {
    /// 회사 OneDrive 계정 폴더
    pub root: PathBuf,
    /// 규칙 파일 (PowerShell 과 같이 씀)
    pub rules_path: PathBuf,
    /// OneDrive 밖의 상태 폴더
    pub state_dir: PathBuf,
    /// 지운 항목을 보낼 휴지통. 없으면 `~/.Trash` (macOS 휴지통).
    pub trash_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// 미리보기만 만들고, 승인한 항목만 옮긴다.
    #[default]
    Manual,
    /// 확실한 항목은 모두 바로 옮긴다.
    Auto,
    /// 고른 종류만 바로 옮기고 나머지는 승인 대기.
    Mixed,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Manual => "수동 승인",
            Mode::Auto => "자동 승인",
            Mode::Mixed => "혼합",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Mode::Manual => "manual",
            Mode::Auto => "auto",
            Mode::Mixed => "mixed",
        }
    }
    pub fn from_key(s: &str) -> Option<Self> {
        match s {
            "manual" => Some(Mode::Manual),
            "auto" => Some(Mode::Auto),
            "mixed" => Some(Mode::Mixed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub mode: Mode,
    /// 주기 실행 켜기
    pub schedule_enabled: bool,
    pub interval_minutes: u64,
    /// 마지막 수정 후 이 시간이 지나야 옮긴다.
    pub min_age_hours: u64,
    /// Inbox 외에 OneDrive 최상위의 미정리 자료도 본다.
    pub include_root: bool,
    /// 혼합 모드에서 바로 옮길 종류
    pub auto_customer: bool,
    pub auto_tech: bool,
    pub auto_install: bool,
    pub auto_other: bool,
    /// 혼합·자동 모드에서 폴더도 바로 옮길지 (끄면 폴더는 항상 승인 대기)
    pub auto_folders: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Manual,
            schedule_enabled: true,
            interval_minutes: 60,
            min_age_hours: 168,
            include_root: false,
            auto_customer: true,
            auto_tech: true,
            auto_install: true,
            auto_other: false,
            auto_folders: false,
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (5..=10_080).contains(&self.interval_minutes),
            "실행 주기는 5분 ~ 7일(10080분) 사이여야 합니다."
        );
        ensure!(
            self.min_age_hours <= 24 * 90,
            "대기 시간은 90일(2160시간) 이하여야 합니다."
        );
        Ok(())
    }

    /// 이 모드에서 승인 없이 바로 옮길 항목인지.
    pub fn auto_eligible(&self, rules: &Rules, entry: &Entry) -> bool {
        let Action::Move {
            destination, stamp, ..
        } = &entry.action
        else {
            return false;
        };
        match self.mode {
            Mode::Manual => false,
            Mode::Auto => !stamp.directory || self.auto_folders,
            Mode::Mixed => {
                if stamp.directory && !self.auto_folders {
                    return false;
                }
                let top = destination
                    .iter()
                    .next()
                    .and_then(|s| s.to_str())
                    .unwrap_or("");
                let l = &rules.layout;
                if top == l.customer_root {
                    self.auto_customer
                } else if top == l.tech_root {
                    self.auto_tech
                } else if top == "05_설치파일" || top == "06_자동화" {
                    self.auto_install
                } else {
                    self.auto_other
                }
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedPlan {
    pub id: String,
    pub created_at: i64,
    pub trigger: String,
    pub plan: Plan,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunRecord {
    pub id: String,
    pub started_at: i64,
    pub finished_at: i64,
    /// schedule, approve, review, recover
    pub trigger: String,
    pub mode: String,
    #[serde(default)]
    pub plan_id: Option<String>,
    /// 계획의 (이동, 검토, 보류) 수
    #[serde(default)]
    pub planned: (usize, usize, usize),
    #[serde(default)]
    pub report: ApplyReport,
    #[serde(default)]
    pub recover: RecoverReport,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub note: String,
}

impl RunRecord {
    pub fn ok(&self) -> bool {
        self.error.is_none() && self.report.failed.is_empty() && self.recover.failed.is_empty()
    }
}

/// 읽어 온 규칙 파일과 그 판(내용 해시).
#[derive(Debug, Clone)]
pub struct RulesDoc {
    pub file: RulesFile,
    pub version: String,
    pub modified: i64,
}

pub struct Service {
    cfg: ServiceConfig,
    op: Mutex<()>,
}

pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn new_id() -> String {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("{:010}-{:09}", d.as_secs(), d.subsec_nanos())
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// 같은 폴더의 임시 파일에 쓴 뒤 이름을 바꾼다 (중간에 끊겨도 반쯤 쓴 파일이 남지 않음).
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().context("상위 폴더")?;
    fs::create_dir_all(dir)?;
    let name = path.file_name().context("파일 이름")?.to_string_lossy();
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path).with_context(|| format!("저장: {}", path.display()))?;
    Ok(())
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>> {
    match fs::read(path) {
        Ok(b) => Ok(Some(
            serde_json::from_slice(&b).with_context(|| format!("{} 형식", path.display()))?,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("읽기: {}", path.display())),
    }
}

/// 이름순으로 정렬된 JSON 파일 목록 (새것이 뒤).
fn list_json(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "json")
                && !p
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with('.'))
        })
        .collect();
    v.sort();
    v
}

fn prune(dir: &Path, keep: usize) {
    let files = list_json(dir);
    if files.len() > keep {
        for f in &files[..files.len() - keep] {
            let _ = fs::remove_file(f);
        }
    }
}

impl Service {
    pub fn new(cfg: ServiceConfig) -> Self {
        Self {
            cfg,
            op: Mutex::new(()),
        }
    }

    pub fn config(&self) -> &ServiceConfig {
        &self.cfg
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.op.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn root(&self) -> Result<PathBuf> {
        let root = self.cfg.root.canonicalize().with_context(|| {
            format!(
                "OneDrive 폴더를 찾을 수 없습니다: {}",
                self.cfg.root.display()
            )
        })?;
        ensure!(
            root.is_dir(),
            "OneDrive 폴더가 아닙니다: {}",
            root.display()
        );
        Ok(root)
    }

    fn dir(&self, name: &str) -> PathBuf {
        self.cfg.state_dir.join(name)
    }

    // ---- 규칙 ----------------------------------------------------------

    pub fn load_rules_doc(&self) -> Result<RulesDoc> {
        let path = &self.cfg.rules_path;
        let bytes =
            fs::read(path).with_context(|| format!("규칙 파일 읽기: {}", path.display()))?;
        let text = String::from_utf8(bytes.clone()).context("규칙 파일은 UTF-8 이어야 합니다")?;
        let file = RulesFile::parse(&text)?;
        let modified = fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        Ok(RulesDoc {
            file,
            version: sha256_hex(&bytes),
            modified,
        })
    }

    pub fn rules(&self) -> Result<Rules> {
        Rules::from_file(&self.load_rules_doc()?.file)
    }

    /// 규칙 파일을 저장한다. 읽은 뒤 다른 곳(Windows, 직접 편집)에서 바뀌었으면 저장하지 않는다.
    /// 저장 전에 원래 파일을 백업하고, 저장 뒤 새 고객사·기술 분류 폴더를 만든다.
    pub fn save_rules(&self, new: &RulesFile, expected_version: &str) -> Result<PathBuf> {
        let _g = self.lock();
        let rules = Rules::from_file(new)?;
        let path = &self.cfg.rules_path;
        let current =
            fs::read(path).with_context(|| format!("규칙 파일 읽기: {}", path.display()))?;
        if sha256_hex(&current) != expected_version {
            bail!(
                "편집하는 사이 규칙 파일이 다른 곳에서 바뀌었습니다. 다시 열어 수정하십시오. (입력하신 내용은 저장되지 않았습니다)"
            );
        }
        let backup = self.dir("rules-backups").join(format!(
            "{}-{}",
            new_id(),
            path.file_name().unwrap().to_string_lossy()
        ));
        write_atomic(&backup, &current)?;
        prune(&self.dir("rules-backups"), 200);
        write_atomic(path, new.to_text()?.as_bytes())?;
        let root = self.root()?;
        plan::initialize(&root, &rules)?;
        Ok(backup)
    }

    pub fn rule_backups(&self) -> Vec<PathBuf> {
        let mut v = list_json(&self.dir("rules-backups"));
        v.reverse();
        v
    }

    /// 지금 Inbox(와 설정에 따라 최상위)를 이 규칙으로 분류한 결과. 디스크를 바꾸지 않는다.
    /// 대기 시간은 무시한다 (분류 자체를 비교하려고).
    pub fn simulate(&self, rules: &Rules) -> Result<Plan> {
        let s = self.settings();
        plan::build_plan(
            &self.root()?,
            rules,
            &PlanOptions {
                include_root: s.include_root,
                include_legacy_iso: false,
                min_age: Duration::ZERO,
                ignored: self.ignored_set(),
            },
        )
    }

    /// 목적지로 고를 수 있는 폴더 목록.
    pub fn destination_folders(&self, rules: &Rules) -> Vec<String> {
        let l = &rules.layout;
        let mut out = BTreeSet::new();
        for node in &l.folders {
            if node.name == l.inbox || node.name == "98_Logs" {
                continue;
            }
            for c in &node.children {
                out.insert(format!("{}/{c}", node.name));
            }
        }
        for c in rules.customer_names() {
            for k in l.customer_subfolders() {
                out.insert(format!("{}/{c}/{k}", l.customer_root));
            }
        }
        for t in rules.tech_names() {
            out.insert(format!("{}/{t}", l.tech_root));
        }
        out.into_iter().collect()
    }

    // ---- 설정 ----------------------------------------------------------

    pub fn settings(&self) -> Settings {
        read_json(&self.cfg.state_dir.join("settings.json"))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    pub fn save_settings(&self, s: &Settings) -> Result<()> {
        s.validate()?;
        write_atomic(
            &self.cfg.state_dir.join("settings.json"),
            &serde_json::to_vec_pretty(s)?,
        )
    }

    pub fn ignored(&self) -> Vec<String> {
        read_json::<Vec<String>>(&self.cfg.state_dir.join("ignored.json"))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    fn ignored_set(&self) -> HashSet<String> {
        self.ignored().iter().map(|s| normalize(s)).collect()
    }

    /// 항목을 그대로 두기(또는 되돌리기). 다음 미리보기부터 반영된다.
    pub fn set_ignored(&self, source: &str, ignore: bool) -> Result<()> {
        let _g = self.lock();
        let mut list = self.ignored();
        list.retain(|s| normalize(s) != normalize(source));
        if ignore {
            list.push(source.to_string());
        }
        list.sort();
        write_atomic(
            &self.cfg.state_dir.join("ignored.json"),
            &serde_json::to_vec_pretty(&list)?,
        )?;
        // 최신 미리보기에도 바로 반영
        if let Some(mut saved) = self.latest_plan() {
            for e in &mut saved.plan.entries {
                if normalize(&e.source.to_string_lossy()) == normalize(source) && ignore {
                    e.action = Action::Skip {
                        reason: "그대로 두기로 한 항목".into(),
                    };
                }
            }
            self.write_plan(&saved)?;
        }
        Ok(())
    }

    // ---- 미리보기 ------------------------------------------------------

    pub fn latest_plan(&self) -> Option<SavedPlan> {
        let path = list_json(&self.dir("plans")).pop()?;
        read_json(&path).ok().flatten()
    }

    pub fn plan(&self, id: &str) -> Option<SavedPlan> {
        if !id.chars().all(|c| c.is_ascii_digit() || c == '-') {
            return None;
        }
        read_json(&self.dir("plans").join(format!("{id}.json")))
            .ok()
            .flatten()
    }

    fn write_plan(&self, saved: &SavedPlan) -> Result<()> {
        write_atomic(
            &self.dir("plans").join(format!("{}.json", saved.id)),
            &serde_json::to_vec_pretty(saved)?,
        )
    }

    fn options(&self, s: &Settings) -> PlanOptions {
        PlanOptions {
            include_root: s.include_root,
            include_legacy_iso: false,
            min_age: Duration::from_secs(s.min_age_hours * 3600),
            ignored: self.ignored_set(),
        }
    }

    fn preview_locked(&self, trigger: &str) -> Result<SavedPlan> {
        let rules = self.rules()?;
        let root = self.root()?;
        let plan = plan::build_plan(&root, &rules, &self.options(&self.settings()))?;
        let saved = SavedPlan {
            id: new_id(),
            created_at: unix_now(),
            trigger: trigger.into(),
            plan,
        };
        self.write_plan(&saved)?;
        prune(&self.dir("plans"), KEEP_PLANS);
        Ok(saved)
    }

    /// 새 미리보기를 만들어 저장한다 (OneDrive 는 바꾸지 않음).
    pub fn preview(&self, trigger: &str) -> Result<SavedPlan> {
        let _g = self.lock();
        self.preview_locked(trigger)
    }

    // ---- 실행 ----------------------------------------------------------

    fn journal(&self, rules: &Rules, root: &Path) -> Result<Journal> {
        Journal::open(root, &self.dir("journal"), RouteGuard::new(rules))
    }

    pub fn pending_count(&self) -> usize {
        list_json(&self.dir("journal"))
            .iter()
            .filter(|p| p.to_string_lossy().ends_with(".pending.json"))
            .count()
    }

    fn record(&self, mut run: RunRecord) -> RunRecord {
        run.finished_at = unix_now();
        if let Ok(bytes) = serde_json::to_vec_pretty(&run) {
            let _ = write_atomic(&self.dir("runs").join(format!("{}.json", run.id)), &bytes);
            prune(&self.dir("runs"), KEEP_RUNS);
        }
        if runlog::worth_logging(&run)
            && let Some(dir) = self.log_dir()
            && let Err(e) = runlog::append(&dir, &run)
        {
            eprintln!("OneDrive 정리 로그 쓰기 실패: {e:#}");
        }
        run
    }

    /// 사람이 읽는 실행 로그 폴더 (OneDrive 가 연결되어 있을 때만).
    pub fn log_dir(&self) -> Option<PathBuf> {
        self.root().ok().map(|r| r.join(runlog::LOG_DIR))
    }

    /// 로그가 있는 달 목록 (최근 달부터).
    pub fn log_months(&self) -> Vec<String> {
        self.log_dir()
            .map(|d| runlog::months(&d))
            .unwrap_or_default()
    }

    /// 한 달 로그 원문.
    pub fn log_text(&self, month: &str) -> Option<String> {
        runlog::read(&self.log_dir()?, month)
    }

    fn start(&self, trigger: &str) -> RunRecord {
        RunRecord {
            id: new_id(),
            started_at: unix_now(),
            trigger: trigger.into(),
            mode: self.settings().mode.key().into(),
            ..Default::default()
        }
    }

    /// 중단된 이동을 먼저 정리하고, 계획에서 고른 항목만 옮긴다.
    fn run_plan(
        &self,
        run: &mut RunRecord,
        rules: &Rules,
        root: &Path,
        plan: &Plan,
        select: impl FnMut(&Entry) -> bool,
    ) -> Result<()> {
        ensure!(plan.root == root, "이 OneDrive 용 미리보기가 아닙니다.");
        let journal = self.journal(rules, root)?;
        run.recover = plan::recover_all(&journal)?;
        ensure!(
            run.recover.failed.is_empty(),
            "복구가 필요한 이동 {}건을 먼저 확인해야 합니다.",
            run.recover.failed.len()
        );
        run.report = plan::apply(root, &journal, plan, select)?;
        Ok(())
    }

    /// 미리보기에서 고른 항목을 옮긴다.
    pub fn approve(&self, plan_id: &str, sources: &[String]) -> RunRecord {
        let _g = self.lock();
        let mut run = self.start("approve");
        run.plan_id = Some(plan_id.into());
        let r = (|| -> Result<()> {
            let saved = self
                .plan(plan_id)
                .context("미리보기를 찾을 수 없습니다. 미리보기를 다시 생성하십시오.")?;
            run.planned = saved.plan.count();
            let wanted: HashSet<String> = sources.iter().map(|s| normalize(s)).collect();
            ensure!(!wanted.is_empty(), "이동할 항목을 선택하십시오.");
            let rules = self.rules()?;
            let root = self.root()?;
            self.run_plan(&mut run, &rules, &root, &saved.plan, |e| {
                wanted.contains(&normalize(&e.source.to_string_lossy()))
            })
        })();
        if let Err(e) = r {
            run.error = Some(format!("{e:#}"));
        }
        let run = self.record(run);
        // 옮긴 결과가 승인 대기에서 빠지도록 미리보기를 새로 만든다.
        let _ = self.preview_locked("after-approve");
        run
    }

    /// 검토함 항목을 고른 폴더로 옮긴다.
    pub fn move_to(&self, source: &str, folder: &str) -> RunRecord {
        let _g = self.lock();
        let mut run = self.start("review");
        run.note = format!("{source} → {folder}");
        let r = (|| -> Result<()> {
            let rules = self.rules()?;
            let folder = folder.trim().trim_matches('/');
            check_folder(&rules.layout, folder)?;
            let root = self.root()?;
            let rel = PathBuf::from(source);
            RouteGuard::new(&rules).check(&rel, &Path::new(folder).join("x"))?;
            let abs = validate_chain(&root, &rel)?;
            ensure!(present(&abs)?, "원본이 없습니다: {source}");
            let name = rel
                .file_name()
                .and_then(|n| n.to_str())
                .context("파일 이름")?;
            let (stamp, _) = Stamp::snapshot(&abs)?;
            let destination = choose_destination(
                &root,
                Path::new(folder),
                name,
                stamp.directory,
                &mut HashSet::new(),
            )?;
            RouteGuard::new(&rules).check(&rel, &destination)?;
            let plan = Plan {
                version: 1,
                root: root.clone(),
                entries: vec![Entry {
                    source: rel,
                    action: Action::Move {
                        destination,
                        stamp,
                        proof: None,
                        reason: "검토함에서 직접 고름".into(),
                    },
                }],
            };
            self.run_plan(&mut run, &rules, &root, &plan, |_| true)
        })();
        if let Err(e) = r {
            run.error = Some(format!("{e:#}"));
        }
        let run = self.record(run);
        let _ = self.preview_locked("after-review");
        run
    }

    fn trash_dir(&self) -> Result<PathBuf> {
        let dir = match &self.cfg.trash_dir {
            Some(d) => d.clone(),
            None => PathBuf::from(std::env::var_os("HOME").context("HOME 폴더를 알 수 없습니다.")?)
                .join(".Trash"),
        };
        ensure!(dir.is_dir(), "휴지통 폴더가 없습니다: {}", dir.display());
        Ok(dir)
    }

    /// 지금 정리 대상(승인 대기·검토함)에 있는 항목을 휴지통으로 보낸다.
    /// macOS 휴지통에서 되살릴 수 있고, OneDrive 웹의 휴지통에도 남는다.
    pub fn trash(&self, source: &str) -> RunRecord {
        let _g = self.lock();
        let mut run = self.start("delete");
        run.note = format!("{source} → 휴지통");
        let r = (|| -> Result<()> {
            let saved = self
                .latest_plan()
                .context("미리보기가 없습니다. 미리보기를 다시 생성하십시오.")?;
            let entry = saved
                .plan
                .entries
                .iter()
                .find(|e| {
                    matches!(e.action, Action::Move { .. } | Action::Review { .. })
                        && normalize(&e.source.to_string_lossy()) == normalize(source)
                })
                .context("승인 대기·검토함에 있는 항목만 지울 수 있습니다. 미리보기를 다시 생성하십시오.")?;
            let rel = entry.source.clone();
            let root = self.root()?;
            let abs = validate_chain(&root, &rel)?;
            ensure!(present(&abs)?, "원본이 없습니다: {source}");
            let trash = self.trash_dir()?;
            let name = rel
                .file_name()
                .and_then(|n| n.to_str())
                .context("파일 이름")?;
            let (stem, ext) = match name.rsplit_once('.') {
                Some((s, e)) if !s.is_empty() && !abs.is_dir() => (s.to_string(), format!(".{e}")),
                _ => (name.to_string(), String::new()),
            };
            let mut n = 0;
            let dest = loop {
                let candidate = if n == 0 {
                    name.to_string()
                } else {
                    format!("{stem} ({n}){ext}")
                };
                let dest = trash.join(&candidate);
                match rename_exclusive(&abs, &dest) {
                    Ok(()) => break dest,
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
                    Err(e) => {
                        return Err(e)
                            .with_context(|| format!("휴지통으로 옮기기: {}", abs.display()));
                    }
                }
            };
            run.report.moved.push(MoveLine {
                source: rel.to_string_lossy().replace('\\', "/"),
                destination: format!(
                    "휴지통/{}",
                    dest.file_name().unwrap_or_default().to_string_lossy()
                ),
                message: String::new(),
            });
            Ok(())
        })();
        if let Err(e) = r {
            run.error = Some(format!("{e:#}"));
        }
        let run = self.record(run);
        let _ = self.preview_locked("after-delete");
        run
    }

    pub fn recover(&self) -> RunRecord {
        let _g = self.lock();
        let mut run = self.start("recover");
        let r = (|| -> Result<()> {
            let rules = self.rules()?;
            let root = self.root()?;
            let journal = self.journal(&rules, &root)?;
            run.recover = plan::recover_all(&journal)?;
            Ok(())
        })();
        if let Err(e) = r {
            run.error = Some(format!("{e:#}"));
        }
        self.record(run)
    }

    // ---- 주기 실행 -----------------------------------------------------

    fn last_scheduled(&self) -> i64 {
        read_json::<i64>(&self.cfg.state_dir.join("last-schedule.json"))
            .ok()
            .flatten()
            .unwrap_or(0)
    }

    pub fn next_scheduled(&self) -> Option<i64> {
        let s = self.settings();
        s.schedule_enabled
            .then(|| self.last_scheduled() + (s.interval_minutes as i64) * 60)
    }

    /// 주기가 되었으면 미리보기를 만들고, 승인 방식에 따라 옮긴다. 1분마다 불러도 된다.
    pub fn tick(&self, now: i64) -> Option<RunRecord> {
        let s = self.settings();
        if !s.schedule_enabled || now < self.next_scheduled()? {
            return None;
        }
        let _g = self.lock();
        let _ = write_atomic(
            &self.cfg.state_dir.join("last-schedule.json"),
            now.to_string().as_bytes(),
        );
        let mut run = self.start("schedule");
        let r = (|| -> Result<bool> {
            let saved = self.preview_locked("schedule")?;
            run.plan_id = Some(saved.id.clone());
            run.planned = saved.plan.count();
            if s.mode == Mode::Manual {
                run.note = "수동 승인: 미리보기만 만들었습니다.".into();
                return Ok(run.planned.0 > 0);
            }
            let rules = self.rules()?;
            let root = self.root()?;
            self.run_plan(&mut run, &rules, &root, &saved.plan, |e| {
                s.auto_eligible(&rules, e)
            })?;
            if !run.report.moved.is_empty() {
                let _ = self.preview_locked("after-schedule");
            }
            Ok(true)
        })();
        match r {
            Ok(false) => None, // 옮길 것 없는 수동 모드 미리보기는 이력에 남기지 않는다.
            Ok(true) => Some(self.record(run)),
            Err(e) => {
                run.error = Some(format!("{e:#}"));
                Some(self.record(run))
            }
        }
    }

    // ---- 이력 ----------------------------------------------------------

    pub fn runs(&self, limit: usize) -> Vec<RunRecord> {
        let files = list_json(&self.dir("runs"));
        files
            .iter()
            .rev()
            .take(limit)
            .filter_map(|p| read_json(p).ok().flatten())
            .collect()
    }

    pub fn run(&self, id: &str) -> Option<RunRecord> {
        if !id.chars().all(|c| c.is_ascii_digit() || c == '-') {
            return None;
        }
        read_json(&self.dir("runs").join(format!("{id}.json")))
            .ok()
            .flatten()
    }
}
