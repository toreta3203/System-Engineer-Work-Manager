use crate::classify::Decision;
use crate::config::{KeywordRule, RulesFile};
use crate::journal::Journal;
use crate::plan::{self, Action, PlanOptions, RouteGuard, build_plan, initialize};
use crate::service::{Mode, Service, ServiceConfig, Settings};
use crate::{Rules, test_rules};
use anyhow::Result;
use std::{fs, path::Path, time::Duration};

fn opts(include_root: bool) -> PlanOptions {
    PlanOptions {
        include_root,
        min_age: Duration::ZERO,
        ..Default::default()
    }
}

fn dest(rules: &Rules, name: &str) -> String {
    match rules.classify(name, false) {
        Decision::Move { folder, .. } => folder,
        other => format!("{other:?}"),
    }
}

#[test]
fn acronym_collision_multi_customer_and_vendor() {
    let rules = test_rules();
    for (name, expected) in [
        ("SOOPERS_Linux.txt", "02_기술문서/Linux"),
        ("KCBank_KVM.pdf", "02_기술문서/Linux"),
        ("PowerEdge_ESXi.txt", "02_기술문서/Dell"),
        ("Sangfor_HCI_SAN.txt", "02_기술문서/Sangfor HCI"),
        ("iDRAC10_firmware.txt", "02_기술문서/Dell"),
        ("애큐온저축은행_정기점검.docx", "01_고객사/애큐온저축은행/유지보수"),
        ("애큐온저축은행_패치계획서.docx", "01_고객사/애큐온저축은행/작업 계획서"),
        ("점검.iso", "05_설치파일/ISO"),
        ("kernel.rpm", "05_설치파일/RPM"),
        ("작업계획서_양식.docx", "07_표준양식/작업계획서"),
        // 약한 키워드(NIC)는 KVM 보다 점수가 낮다.
        ("KVM_VM_NIC_추가.pdf", "02_기술문서/Linux"),
        ("install.ps1", "06_자동화/PowerShell"),
        ("SOOP_회의록.docx", "01_고객사/SOOP/기타 문서"),
        ("회의록_2026.docx", "04_사내업무/회의록"),
    ] {
        assert_eq!(dest(&rules, name), expected, "{name}");
    }
    for name in [
        "ACME_CONTOSO_Dell.txt",
        "Sangfor_NGAF_policy.txt",
        "Generic_HCI.txt",
        "HP-UX_디스크교체.pdf",
        "summary.txt",
        "technical_guide.txt",
    ] {
        assert!(
            matches!(rules.classify(name, false), Decision::Review { .. }),
            "{name}"
        );
    }
}

#[test]
fn unregistered_customer_hint() {
    let rules = test_rules();
    match rules.classify("[에오스] 20250307_펀진_서버 4식 관련_작업계획서.doc", false) {
        Decision::Review { hint, reason } => {
            assert_eq!(hint.as_deref(), Some("펀진"));
            assert!(reason.contains("작업 계획서"), "{reason}");
        }
        other => panic!("{other:?}"),
    }
    // macOS 파일 이름(NFD)
    use unicode_normalization::UnicodeNormalization;
    let nfd: String = "[에오스] 20250307_펀진_서버_작업계획서.doc".nfd().collect();
    assert!(matches!(
        rules.classify(&nfd, false),
        Decision::Review { hint: Some(h), .. } if h == "펀진"
    ));
    assert!(matches!(
        rules.classify("debug_logs_20261019.tgz", false),
        Decision::Review { hint: None, .. }
    ));
}

#[test]
fn rules_from_config_change_behavior() -> Result<()> {
    let mut file = test_rules().file.clone();
    file.organizer = Some(test_rules().layout.clone());
    file.customer_rules.push(KeywordRule::new("펀진", &["펀진"]));
    let layout = file.organizer.as_mut().unwrap();
    layout.customer_doc_types.push(crate::config::DocType {
        name: "작업결과보고서".into(),
        keywords: vec!["작업결과보고서".into()],
        use_maintenance_rules: false,
    });
    layout.tech_weak_keywords.clear();
    let rules = Rules::from_file(&file)?;
    assert_eq!(
        dest(&rules, "[에오스] 20250307_펀진_서버 4식 관련_작업계획서.doc"),
        "01_고객사/펀진/작업 계획서"
    );
    assert_eq!(
        dest(&rules, "펀진_작업결과보고서.pdf"),
        "01_고객사/펀진/작업결과보고서"
    );
    // 약한 키워드를 지우면 다시 점수 차이가 작아 검토로 간다.
    assert!(matches!(
        rules.classify("KVM_VM_NIC_추가.pdf", false),
        Decision::Review { .. }
    ));
    Ok(())
}

#[test]
fn protected_roots_never_planned() -> Result<()> {
    let rules = test_rules();
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    initialize(&root, &rules)?;
    for d in ["EWM_Data", "Obsidian", "Pictures", "Powershell", "Rust", "ewm_data"] {
        fs::create_dir_all(root.join(d))?;
        fs::write(root.join(d).join("Linux.txt"), b"x")?;
    }
    fs::write(root.join("Linux_guide.txt"), b"x")?;
    let plan = build_plan(&root, &rules, &opts(true))?;
    let sources: Vec<_> = plan.entries.iter().map(|e| e.source.display().to_string()).collect();
    assert_eq!(sources, vec!["Linux_guide.txt"]);
    // 고정 폴더를 원본으로 한 계획은 실행 단계에서도 거부한다.
    let guard = RouteGuard::new(&rules);
    assert!(guard.check(Path::new("EWM_Data"), Path::new("02_기술문서/Linux/EWM_Data")).is_err());
    assert!(guard.check(Path::new("Obsidian"), Path::new("02_기술문서/Linux/Obsidian")).is_err());
    Ok(())
}

#[test]
fn preview_writes_nothing() -> Result<()> {
    let rules = test_rules();
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    fs::create_dir(root.join("00_Inbox"))?;
    fs::write(root.join("00_Inbox/PowerEdge.txt"), b"x")?;
    let before = snapshot(&root);
    let plan = build_plan(&root, &rules, &opts(true))?;
    assert_eq!(plan.count().0, 1);
    assert_eq!(snapshot(&root), before, "미리보기는 폴더도 만들지 않는다");
    Ok(())
}

fn snapshot(root: &Path) -> Vec<String> {
    let mut v = vec![];
    fn walk(base: &Path, p: &Path, v: &mut Vec<String>) {
        for e in fs::read_dir(p).unwrap().flatten() {
            v.push(e.path().strip_prefix(base).unwrap().display().to_string());
            if e.path().is_dir() {
                walk(base, &e.path(), v);
            }
        }
    }
    walk(root, root, &mut v);
    v.sort();
    v
}

#[test]
fn preview_apply_collision_and_replay() -> Result<()> {
    let rules = test_rules();
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let state = tempfile::tempdir()?;
    initialize(&root, &rules)?;
    let target = root.join("02_기술문서/Dell/PowerEdge.txt");
    fs::write(&target, b"original")?;
    fs::write(root.join("00_Inbox/PowerEdge.txt"), b"from inbox")?;
    fs::write(root.join("PowerEdge.txt"), b"from root")?;
    fs::write(root.join("00_Inbox/ambiguous.txt"), b"review")?;
    let plan = build_plan(&root, &rules, &opts(true))?;
    let journal = Journal::open(&root, state.path(), RouteGuard::new(&rules))?;
    let r = plan::apply(&root, &journal, &plan, |_| true)?;
    assert_eq!(r.moved.len(), 2);
    let again = plan::apply(&root, &journal, &plan, |_| true)?;
    assert_eq!(again.already.len(), 2);
    assert_eq!(fs::read(&target)?, b"original");
    assert_eq!(fs::read(root.join("02_기술문서/Dell/PowerEdge_1.txt"))?, b"from inbox");
    assert_eq!(fs::read(root.join("02_기술문서/Dell/PowerEdge_2.txt"))?, b"from root");
    assert!(root.join("00_Inbox/ambiguous.txt").is_file());
    assert!(journal.pending()?.is_empty());
    Ok(())
}

#[test]
fn changed_child_blocks_entire_folder_move() -> Result<()> {
    let rules = test_rules();
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let state = tempfile::tempdir()?;
    initialize(&root, &rules)?;
    let folder = root.join("00_Inbox/ACME-project");
    fs::create_dir(&folder)?;
    fs::write(folder.join("file.txt"), b"old")?;
    let plan = build_plan(&root, &rules, &opts(false))?;
    fs::write(folder.join("file.txt"), b"new content")?;
    let journal = Journal::open(&root, state.path(), RouteGuard::new(&rules))?;
    let r = plan::apply(&root, &journal, &plan, |_| true)?;
    assert_eq!((r.moved.len(), r.changed.len()), (0, 1));
    assert_eq!(fs::read(folder.join("file.txt"))?, b"new content");
    assert!(journal.pending()?.is_empty());
    Ok(())
}

// ---- 서비스 (대시보드·주기 실행) ---------------------------------------

struct Env {
    _root: tempfile::TempDir,
    _state: tempfile::TempDir,
    root: std::path::PathBuf,
    svc: Service,
}

fn env() -> Result<Env> {
    let rt = tempfile::tempdir()?;
    let st = tempfile::tempdir()?;
    let root = rt.path().canonicalize()?;
    fs::create_dir_all(root.join("Powershell"))?;
    let rules_path = root.join("Powershell/OneDrive_Organizer_Rules.json");
    let legacy = test_rules().file.clone();
    let mut original = legacy.clone();
    original.organizer = None;
    fs::write(&rules_path, original.to_text()?)?;
    let svc = Service::new(ServiceConfig {
        root: root.clone(),
        rules_path,
        state_dir: st.path().join("organizer"),
        trash_dir: None,
    });
    initialize(&root, &svc.rules()?)?;
    let mut s = Settings::default();
    s.min_age_hours = 0;
    svc.save_settings(&s)?;
    Ok(Env {
        _root: rt,
        _state: st,
        root,
        svc,
    })
}

#[test]
fn manual_mode_previews_then_moves_only_approved() -> Result<()> {
    let e = env()?;
    fs::write(e.root.join("00_Inbox/PowerEdge.txt"), b"a")?;
    fs::write(e.root.join("00_Inbox/SOOP_회의록.docx"), b"b")?;
    // 수동 모드: 주기 실행은 미리보기만
    let run = e.svc.tick(i64::MAX / 2).expect("옮길 것이 있으면 이력에 남는다");
    assert!(run.report.moved.is_empty());
    assert!(e.root.join("00_Inbox/PowerEdge.txt").exists());
    let plan = e.svc.latest_plan().unwrap();
    assert_eq!(plan.plan.count().0, 2);
    let run = e.svc.approve(&plan.id, &["00_Inbox/PowerEdge.txt".into()]);
    assert!(run.ok(), "{run:?}");
    assert_eq!(run.report.moved.len(), 1);
    assert!(e.root.join("02_기술문서/Dell/PowerEdge.txt").exists());
    assert!(e.root.join("00_Inbox/SOOP_회의록.docx").exists());
    // 승인 뒤 미리보기가 새로 만들어져 남은 1건만 대기
    assert_eq!(e.svc.latest_plan().unwrap().plan.count().0, 1);
    assert_eq!(e.svc.runs(10).len(), 2);
    Ok(())
}

#[test]
fn mixed_mode_moves_only_chosen_kinds_and_never_reviews() -> Result<()> {
    let e = env()?;
    let mut s = e.svc.settings();
    s.mode = Mode::Mixed;
    s.auto_customer = false;
    s.auto_tech = true;
    e.svc.save_settings(&s)?;
    fs::write(e.root.join("00_Inbox/PowerEdge.txt"), b"a")?;
    fs::write(e.root.join("00_Inbox/SOOP_회의록.docx"), b"b")?;
    fs::write(e.root.join("00_Inbox/ACME_CONTOSO.txt"), b"c")?;
    fs::create_dir(e.root.join("00_Inbox/VMware_folder"))?;
    let run = e.svc.tick(i64::MAX / 2).unwrap();
    assert!(run.ok(), "{run:?}");
    let moved: Vec<_> = run.report.moved.iter().map(|l| l.source.clone()).collect();
    assert_eq!(moved, vec!["00_Inbox/PowerEdge.txt"]);
    assert!(e.root.join("00_Inbox/VMware_folder").is_dir(), "폴더는 기본적으로 승인 대기");
    assert!(e.root.join("00_Inbox/ACME_CONTOSO.txt").exists(), "검토 항목은 옮기지 않음");
    // 주기가 안 됐으면 다시 실행하지 않는다.
    assert!(e.svc.tick(0).is_none());
    Ok(())
}

#[test]
fn auto_mode_and_ignore_and_review_move() -> Result<()> {
    let e = env()?;
    let mut s = e.svc.settings();
    s.mode = Mode::Auto;
    e.svc.save_settings(&s)?;
    fs::write(e.root.join("00_Inbox/PowerEdge.txt"), b"a")?;
    fs::write(e.root.join("00_Inbox/VMware_old.txt"), b"b")?;
    fs::write(e.root.join("00_Inbox/ambiguous.txt"), b"c")?;
    e.svc.set_ignored("00_Inbox/VMware_old.txt", true)?;
    let run = e.svc.tick(i64::MAX / 2).unwrap();
    assert_eq!(run.report.moved.len(), 1);
    assert!(e.root.join("00_Inbox/VMware_old.txt").exists(), "그대로 두기 항목");
    // 검토 항목을 직접 고른 폴더로
    let run = e.svc.move_to("00_Inbox/ambiguous.txt", "02_기술문서/Linux");
    assert!(run.ok(), "{run:?}");
    assert!(e.root.join("02_기술문서/Linux/ambiguous.txt").exists());
    // 분류 폴더 밖이나 Inbox 로는 못 옮긴다.
    fs::write(e.root.join("00_Inbox/x.txt"), b"x")?;
    assert!(e.svc.move_to("00_Inbox/x.txt", "00_Inbox/a").error.is_some());
    assert!(e.svc.move_to("00_Inbox/x.txt", "../outside").error.is_some());
    assert!(e.svc.move_to("Powershell", "02_기술문서/Linux").error.is_some());
    Ok(())
}

#[test]
fn save_rules_backs_up_detects_conflicts_and_creates_folders() -> Result<()> {
    let e = env()?;
    let doc = e.svc.load_rules_doc()?;
    assert!(doc.file.organizer.is_none());
    let mut new = doc.file.migrated();
    new.customer_rules.push(KeywordRule::new("펀진", &["펀진"]));
    let backup = e.svc.save_rules(&new, &doc.version)?;
    assert!(backup.is_file());
    assert!(e.root.join("01_고객사/펀진/작업 계획서").is_dir());
    let saved = e.svc.load_rules_doc()?;
    assert!(saved.file.organizer.is_some());
    // PowerShell 이 읽는 세 항목은 그대로 들어 있다.
    let raw: serde_json::Value = serde_json::from_str(
        fs::read_to_string(&e.svc.config().rules_path)?.trim_start_matches('\u{feff}'),
    )?;
    for k in ["CustomerRules", "TechnologyRules", "MaintenanceRules"] {
        assert!(raw[k].as_array().is_some_and(|a| !a.is_empty()), "{k}");
    }
    // 예전 판으로 저장하려 하면 충돌
    assert!(e.svc.save_rules(&new, &doc.version).is_err());
    // 잘못된 규칙은 저장하지 않음
    let mut bad = saved.file.clone();
    bad.customer_rules.push(KeywordRule::new("a/b", &["x"]));
    assert!(e.svc.save_rules(&bad, &saved.version).is_err());
    let _ = RulesFile::parse(&fs::read_to_string(&e.svc.config().rules_path)?)?;
    Ok(())
}

#[test]
fn interrupted_move_is_recovered_by_service() -> Result<()> {
    let e = env()?;
    let rules = e.svc.rules()?;
    fs::write(e.root.join("00_Inbox/PowerEdge.txt"), b"a")?;
    let plan = e.svc.preview("test")?;
    let Action::Move { destination, stamp, .. } = &plan.plan.entries[0].action else {
        panic!()
    };
    // 이동 전 기록만 남기고 프로세스가 죽은 상태를 만든다.
    let state = e.svc.config().state_dir.join("journal");
    {
        let _j = Journal::open(&e.root, &state, RouteGuard::new(&rules))?;
    }
    let intent = serde_json::json!({
        "source": "00_Inbox/PowerEdge.txt",
        "destination": destination,
        "stamp": stamp,
    });
    fs::write(state.join("1-1.pending.json"), serde_json::to_vec(&intent)?)?;
    assert_eq!(e.svc.pending_count(), 1);
    let run = e.svc.recover();
    assert!(run.ok(), "{run:?}");
    assert_eq!(run.recover.recovered.len(), 1);
    assert_eq!(e.svc.pending_count(), 0);
    assert!(e.root.join(destination).exists());
    Ok(())
}
