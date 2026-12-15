//! 명령줄 도구. 대시보드 없이도 같은 규칙·복구 기록으로 실행할 수 있다.

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use ewm_organizer::{
    Rules, RulesFile, backup_cleanup,
    journal::Journal,
    plan::{self, Plan, PlanOptions, RouteGuard},
};
use std::{
    env, fs,
    fs::OpenOptions,
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Parser)]
#[command(version, about = "OneDrive 파일·폴더 분류, 미리보기 및 복구")]
struct Cli {
    #[arg(long, global = true, value_name = "DIRECTORY")]
    root: Option<PathBuf>,
    #[arg(long, global = true, value_name = "JSON")]
    rules: Option<PathBuf>,
    #[arg(long, global = true, value_name = "DIRECTORY")]
    state_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 분류 폴더를 만듭니다 (고객사·기술 분류 폴더 포함).
    Init,
    /// 파일을 읽거나 옮기지 않고 분류 계획을 만듭니다.
    Preview {
        /// Inbox 외에 OneDrive 최상위의 미정리 자료를 포함합니다.
        #[arg(long)]
        include_root: bool,
        /// 이전 ISO 보관 폴더의 ISO 파일을 새 설치파일 분류로 옮길 계획에 포함합니다.
        #[arg(long)]
        include_legacy_iso: bool,
        /// 최근 수정 항목을 제외할 시간입니다.
        #[arg(long, default_value_t = 168)]
        min_age_hours: u64,
        /// 새 JSON 파일을 생성합니다. 생략하면 표준 출력에 표시합니다.
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// EOS 보관본에서 빈 항목과 중복 파일의 별도 보관 계획을 만듭니다.
    PreviewBackupCleanup {
        /// 온라인 전용 문서도 내려받아 중복 여부를 확인합니다.
        #[arg(long)]
        allow_download: bool,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// 저장된 계획의 확실한 이동 항목만 실행합니다.
    Apply {
        #[arg(long)]
        plan: PathBuf,
    },
    /// 중단된 이동을 다시 확인하고 안전하게 완료합니다.
    Recover,
    /// 코드에 있던 보정 규칙과 기본 설정을 규칙 파일에 기록한 결과를 보여줍니다 (--write 로 저장).
    MigrateRules {
        #[arg(long)]
        write: bool,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let root = cli
        .root
        .context("--root에 OneDrive 계정 경로를 지정하세요")?
        .canonicalize()
        .context("OneDrive 루트 경로 확인")?;
    ensure!(
        root.is_dir() && root.parent().is_some(),
        "OneDrive 계정 폴더를 지정하세요."
    );
    let rules_path = cli.rules.unwrap_or_else(|| {
        root.join("Powershell")
            .join("OneDrive_Organizer_Rules.json")
    });
    match cli.command {
        Command::Init => {
            plan::initialize(&root, &Rules::load(&rules_path)?)?;
            println!("폴더 구조 준비 완료: {}", root.display());
        }
        Command::Preview {
            include_root,
            include_legacy_iso,
            min_age_hours,
            output,
        } => {
            let rules = Rules::load(&rules_path)?;
            let opts = PlanOptions {
                include_root,
                include_legacy_iso,
                min_age: Duration::from_secs(
                    min_age_hours
                        .checked_mul(3600)
                        .context("대기 시간 범위 초과")?,
                ),
                ignored: Default::default(),
            };
            output_plan(&plan::build_plan(&root, &rules, &opts)?, output)?;
        }
        Command::PreviewBackupCleanup {
            allow_download,
            output,
        } => {
            output_plan(&backup_cleanup::build(&root, allow_download)?, output)?;
        }
        Command::Apply { plan: path } => {
            let rules = Rules::load(&rules_path)?;
            let plan: Plan = serde_json::from_slice(&fs::read(&path).context("분류 계획 읽기")?)?;
            ensure!(
                plan.version == 1 && plan.root == root,
                "현재 OneDrive용 분류 계획이 아닙니다."
            );
            let journal = open_journal(&root, &rules, cli.state_dir)?;
            print_recover(&plan::recover_all(&journal)?)?;
            report_plan(&plan);
            let r = plan::apply(&root, &journal, &plan, |_| true)?;
            for l in &r.moved {
                println!("이동 완료: {} → {}", l.source, l.destination);
            }
            for l in &r.already {
                println!("이미 이동됨: {}", l.destination);
            }
            for l in &r.changed {
                eprintln!("계획 이후 변경됨: {} → {}", l.source, l.destination);
            }
            for l in &r.failed {
                eprintln!("이동 보류: {} → {}: {}", l.source, l.destination, l.message);
            }
            println!(
                "이동 {}건, 계획 이후 변경 {}건, 실패 {}건",
                r.moved.len(),
                r.changed.len(),
                r.failed.len()
            );
            ensure!(
                r.changed.is_empty() && r.failed.is_empty(),
                "원본이나 목적지가 달라진 항목은 새 미리보기가 필요합니다."
            );
        }
        Command::Recover => {
            let rules = Rules::load(&rules_path)?;
            let journal = open_journal(&root, &rules, cli.state_dir)?;
            print_recover(&plan::recover_all(&journal)?)?;
        }
        Command::MigrateRules { write } => {
            let text = fs::read_to_string(&rules_path)?;
            let file = RulesFile::parse(&text)?;
            let migrated = file.migrated();
            migrated.validate()?;
            let out = migrated.to_text()?;
            if write {
                let backup = rules_path.with_extension("json.before-organizer-migrate");
                ensure!(!backup.exists(), "백업 파일이 이미 있습니다: {}", backup.display());
                fs::copy(&rules_path, &backup)?;
                fs::write(&rules_path, out)?;
                println!("저장: {} (백업 {})", rules_path.display(), backup.display());
            } else {
                print!("{out}");
            }
        }
    }
    Ok(())
}

fn open_journal(root: &Path, rules: &Rules, explicit: Option<PathBuf>) -> Result<Journal> {
    Journal::open(root, &resolve_state_dir(explicit)?, RouteGuard::new(rules))
}

fn print_recover(r: &plan::RecoverReport) -> Result<()> {
    for m in &r.recovered {
        println!("복구 완료: {m}");
    }
    for m in &r.failed {
        eprintln!("복구 검토 필요: {m}");
    }
    ensure!(r.failed.is_empty(), "복구 검토가 필요한 작업 {}건", r.failed.len());
    Ok(())
}

fn resolve_state_dir(explicit: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(dir) = explicit {
        return Ok(dir);
    }
    if cfg!(target_os = "macos") {
        let home = env::var_os("HOME").context("HOME 또는 --state-dir이 필요합니다")?;
        return Ok(PathBuf::from(home).join("Library/Application Support/EOS OneDrive Organizer"));
    }
    let home = env::var_os(if cfg!(windows) { "LOCALAPPDATA" } else { "HOME" })
        .context("--state-dir이 필요합니다")?;
    Ok(PathBuf::from(home).join(if cfg!(windows) {
        "EOS OneDrive Organizer"
    } else {
        ".local/state/eos-onedrive-organizer"
    }))
}

fn write_plan(mut writer: impl Write, plan: &Plan) -> Result<()> {
    serde_json::to_writer_pretty(&mut writer, plan)?;
    writer.write_all(b"\n")?;
    Ok(())
}

fn output_plan(plan: &Plan, output: Option<PathBuf>) -> Result<()> {
    if let Some(path) = output {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .with_context(|| format!("새 미리보기 파일 만들기: {}", path.display()))?;
        write_plan(&mut file, plan)?;
        file.sync_all()?;
        report_plan(plan);
        eprintln!("미리보기: {}", path.display());
    } else {
        write_plan(io::stdout().lock(), plan)?;
    }
    Ok(())
}

fn report_plan(plan: &Plan) {
    let (moves, review, skip) = plan.count();
    eprintln!(
        "계획 {}건 · 이동 {moves}건 · 검토 {review}건 · 보류 {skip}건",
        plan.entries.len()
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_argument_definitions_are_valid() {
        Cli::command().debug_assert();
        assert!(Cli::try_parse_from(["organizer", "--root", ".", "preview"]).is_ok());
    }
}
