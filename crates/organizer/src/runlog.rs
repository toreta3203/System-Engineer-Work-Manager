//! 실행 로그를 사람이 읽는 Markdown 파일로 남긴다.
//!
//! - 위치: OneDrive `98_Logs/OneDrive_정리/YYYY-MM.md` (한 달에 파일 하나, 한국 시간 기준)
//! - 실행마다 `## 시각 · 종류 · 요약` 제목과 표 하나를 덧붙인다.
//! - 옮긴 것도 없고 오류도 없는 주기 미리보기는 남기지 않는다 (승인 대기 화면에 이미 보임).

use crate::service::RunRecord;
use anyhow::{Context, Result};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

/// OneDrive 루트 기준 로그 폴더.
pub const LOG_DIR: &str = "98_Logs/OneDrive_정리";

const KST: i64 = 9 * 3600;

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 한국 시간 "YYYY-MM-DD HH:MM"
pub fn kst_time(ts: i64) -> String {
    let t = ts + KST;
    let (y, m, d) = civil_from_days(t.div_euclid(86_400));
    let s = t.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", s / 3600, s % 3600 / 60)
}

/// 한국 시간 "YYYY-MM" (로그 파일 이름)
pub fn month_key(ts: i64) -> String {
    kst_time(ts)[..7].to_string()
}

fn is_month(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 7
        && b[4] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || c.is_ascii_digit())
}

/// 로그 파일에 남길 실행인지.
pub fn worth_logging(r: &RunRecord) -> bool {
    let did_something = !r.report.moved.is_empty()
        || !r.report.changed.is_empty()
        || !r.report.failed.is_empty()
        || !r.recover.recovered.is_empty()
        || !r.recover.failed.is_empty()
        || r.error.is_some();
    did_something || r.trigger != "schedule"
}

fn trigger_label(t: &str) -> &'static str {
    match t {
        "schedule" => "주기 실행",
        "approve" => "승인 이동",
        "review" => "검토함 이동",
        "recover" => "복구",
        "delete" => "삭제(휴지통)",
        _ => "실행",
    }
}

fn mode_label(m: &str) -> &'static str {
    match m {
        "manual" => "수동 승인",
        "auto" => "자동 승인",
        "mixed" => "혼합",
        _ => "",
    }
}

/// 표 칸에 넣을 수 있게 정리 (`|`, 줄바꿈).
fn cell(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace(['\r', '\n'], " ")
}

/// 옮긴 곳은 파일 이름을 빼고 폴더만 (원본 이름과 같을 때).
fn dest_folder(source: &str, destination: &str) -> String {
    let name = source.rsplit('/').next().unwrap_or(source);
    match destination.rsplit_once('/') {
        Some((dir, last)) if last == name => dir.to_string(),
        _ => destination.to_string(),
    }
}

fn summary(r: &RunRecord) -> String {
    let mut parts = vec![];
    let moved = if r.trigger == "delete" {
        "삭제"
    } else {
        "이동"
    };
    for (label, n) in [
        (moved, r.report.moved.len()),
        ("바뀌어 보류", r.report.changed.len()),
        ("실패", r.report.failed.len()),
        ("복구", r.recover.recovered.len()),
        ("복구 확인 필요", r.recover.failed.len()),
    ] {
        if n > 0 {
            parts.push(format!("{label} {n}건"));
        }
    }
    if r.error.is_some() {
        parts.push("오류".into());
    }
    if parts.is_empty() {
        parts.push("옮긴 항목 없음".into());
    }
    parts.join(" · ")
}

/// 실행 하나를 Markdown 단락으로.
pub fn render(r: &RunRecord) -> String {
    let mut out = format!(
        "## {} · {} · {}\n\n",
        kst_time(r.started_at),
        trigger_label(&r.trigger),
        summary(r)
    );
    let mode = mode_label(&r.mode);
    if !mode.is_empty() {
        out += &format!("- 승인 방식: {mode}\n");
    }
    if !r.note.is_empty() {
        out += &format!("- 메모: {}\n", r.note.replace('\n', " "));
    }
    if let Some(e) = &r.error {
        out += &format!("- **오류**: {}\n", e.replace('\n', " "));
    }
    let mut rows = vec![];
    let moved = if r.trigger == "delete" {
        "삭제"
    } else {
        "옮김"
    };
    for (label, list) in [
        (moved, &r.report.moved),
        ("이미 옮겨져 있음", &r.report.already),
        ("바뀌어 보류", &r.report.changed),
        ("실패", &r.report.failed),
    ] {
        for l in list {
            rows.push(format!(
                "| {label} | {} | {} | {} |",
                cell(&l.source),
                cell(&dest_folder(&l.source, &l.destination)),
                cell(&l.message)
            ));
        }
    }
    for (label, list) in [
        ("복구함", &r.recover.recovered),
        ("복구 확인 필요", &r.recover.failed),
    ] {
        for m in list {
            rows.push(format!("| {label} | {} |  |  |", cell(m)));
        }
    }
    if !rows.is_empty() {
        if !out.ends_with("\n\n") {
            out.push('\n');
        }
        out += "| 결과 | 파일 | 옮긴 곳 | 비고 |\n|---|---|---|---|\n";
        out += &rows.join("\n");
        out.push('\n');
    }
    out.push('\n');
    out
}

/// 그 달 로그 파일에 실행 하나를 덧붙인다. 새 파일이면 제목부터 쓴다.
pub fn append(dir: &Path, r: &RunRecord) -> Result<PathBuf> {
    fs::create_dir_all(dir).with_context(|| format!("로그 폴더 만들기: {}", dir.display()))?;
    let month = month_key(r.started_at);
    let path = dir.join(format!("{month}.md"));
    let mut text = String::new();
    if !path.exists() {
        text += &format!("# OneDrive 정리 로그 {month}\n\n");
    }
    text += &render(r);
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .with_context(|| format!("로그 파일 열기: {}", path.display()))?;
    f.write_all(text.as_bytes())?;
    Ok(path)
}

/// 로그가 있는 달 목록 (최근 달부터).
pub fn months(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let m = name.strip_suffix(".md")?;
            is_month(m).then(|| m.to_string())
        })
        .collect();
    out.sort();
    out.reverse();
    out
}

/// 한 달 로그 원문.
pub fn read(dir: &Path, month: &str) -> Option<String> {
    if !is_month(month) {
        return None;
    }
    fs::read_to_string(dir.join(format!("{month}.md"))).ok()
}

/// 원문을 최근 실행이 위로 오게 다시 묶는다 (제목 줄은 빼고).
pub fn newest_first(text: &str) -> String {
    let body = text.trim_start();
    let body = match body.strip_prefix("# ") {
        Some(rest) => rest.split_once('\n').map(|(_, b)| b).unwrap_or(""),
        None => body,
    };
    let mut sections: Vec<String> = vec![];
    for line in body.lines() {
        if line.starts_with("## ") || sections.is_empty() {
            sections.push(String::new());
        }
        let s = sections.last_mut().unwrap();
        s.push_str(line);
        s.push('\n');
    }
    sections.retain(|s| !s.trim().is_empty());
    sections.reverse();
    sections
        .iter()
        .map(|s| s.trim_end().to_string() + "\n\n")
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::MoveLine;

    fn run(trigger: &str, started_at: i64) -> RunRecord {
        RunRecord {
            id: "1".into(),
            started_at,
            finished_at: started_at,
            trigger: trigger.into(),
            mode: "manual".into(),
            ..Default::default()
        }
    }

    #[test]
    fn kst_and_month() {
        // 2026-12-15 06:58:07 UTC = 15:58 KST
        assert_eq!(kst_time(1_797_317_887), "2026-12-15 15:58");
        // 2026-11-30 15:30 UTC = 2026-12-01 00:30 KST
        assert_eq!(month_key(1_796_052_600), "2026-12");
    }

    #[test]
    fn idle_schedule_is_not_logged() {
        let mut r = run("schedule", 0);
        r.planned = (3, 1, 0);
        assert!(!worth_logging(&r));
        r.error = Some("x".into());
        assert!(worth_logging(&r));
        assert!(worth_logging(&run("approve", 0)));
    }

    #[test]
    fn append_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = run("review", 1_797_317_887);
        a.note = "00_Inbox/a|b.doc → 01_고객사/펀진".into();
        a.report.moved.push(MoveLine {
            source: "00_Inbox/a|b.doc".into(),
            destination: "01_고객사/펀진/a|b.doc".into(),
            message: String::new(),
        });
        let mut b = run("approve", 1_797_317_887 + 3600);
        b.error = Some("규칙 없음".into());
        append(dir.path(), &a).unwrap();
        append(dir.path(), &b).unwrap();

        assert_eq!(months(dir.path()), vec!["2026-12".to_string()]);
        let text = read(dir.path(), "2026-12").unwrap();
        assert!(text.starts_with("# OneDrive 정리 로그 2026-12\n"));
        assert_eq!(text.matches("# OneDrive 정리 로그").count(), 1);
        assert!(text.contains("| 옮김 | 00_Inbox/a\\|b.doc | 01_고객사/펀진 |  |"));
        assert!(read(dir.path(), "../x").is_none());

        let view = newest_first(&text);
        assert!(view.starts_with("## 2026-12-15 16:58 · 승인 이동 · 오류"));
        assert!(view.find("15:58").unwrap() > view.find("16:58").unwrap());
        assert!(!view.contains("# OneDrive 정리 로그"));
    }
}
