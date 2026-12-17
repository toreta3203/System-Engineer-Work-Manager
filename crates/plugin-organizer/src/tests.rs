use super::*;
use ewm_organizer::service::ServiceConfig;
use std::fs;

struct NoQuery;
impl Query for NoQuery {
    fn search(&self, _: &SearchRequest) -> Result<Vec<SearchHit>, QueryError> {
        Ok(vec![])
    }
    fn list(&self, _: &ListFilter, _: ListOrder, _: usize) -> Result<Vec<RecordSummary>, QueryError> {
        Ok(vec![])
    }
    fn get(&self, _: &str) -> Result<Option<Record>, QueryError> {
        Ok(None)
    }
    fn linked(&self, _: &str) -> Result<Vec<RecordSummary>, QueryError> {
        Ok(vec![])
    }
    fn count(&self, _: Option<&str>) -> Result<usize, QueryError> {
        Ok(0)
    }
    fn tags(&self, _: &str) -> Result<Vec<(String, usize)>, QueryError> {
        Ok(vec![])
    }
    fn folders(&self, _: &str) -> Result<Vec<(String, usize)>, QueryError> {
        Ok(vec![])
    }
}

struct NoWriter;
impl SourceWriter for NoWriter {
    fn sources(&self) -> Vec<WritableSource> {
        vec![]
    }
    fn folders(&self, _: &str) -> Result<Vec<String>, WriteError> {
        Ok(vec![])
    }
    fn exists(&self, _: &str, _: &str) -> Result<bool, WriteError> {
        Ok(false)
    }
    fn read(&self, _: &str, _: &str) -> Result<(Vec<u8>, FileVersion), WriteError> {
        unimplemented!()
    }
    fn write(&self, _: &str, _: &str, _: &[u8], _: Option<&FileVersion>) -> Result<FileVersion, WriteError> {
        unimplemented!()
    }
}

fn setup() -> (tempfile::TempDir, std::path::PathBuf, Arc<Service>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("od");
    fs::create_dir_all(root.join("Powershell")).unwrap();
    fs::create_dir_all(root.join("00_Inbox")).unwrap();
    fs::write(
        root.join("Powershell/OneDrive_Organizer_Rules.json"),
        "\u{feff}{\"CustomerRules\":[{\"Name\":\"수협은행\",\"Keywords\":[\"수협은행\"]}],\"TechnologyRules\":[{\"Name\":\"Linux\",\"Keywords\":[\"Linux\",\"KVM\"]}],\"MaintenanceRules\":[{\"Name\":\"MAINTENANCE\",\"Keywords\":[\"정기점검\"]}]}",
    )
    .unwrap();
    let root = root.canonicalize().unwrap();
    let svc = Arc::new(Service::new(ServiceConfig {
        root: root.clone(),
        rules_path: root.join("Powershell/OneDrive_Organizer_Rules.json"),
        state_dir: dir.path().join("state"),
        trash_dir: Some(dir.path().join("trash")),
    }));
    let s = Settings { min_age_hours: 0, ..Settings::default() };
    svc.save_settings(&s).unwrap();
    (dir, root, svc)
}

fn reg(svc: &Arc<Service>) -> Registry {
    let mut r = Registry::default();
    OrganizerPlugin::new(Some(svc.clone())).register(&mut r);
    r
}

fn params(kv: &[(&str, &str)]) -> Params {
    kv.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn act(r: &Registry, id: &str, form: Params) -> ActionResult {
    let ctx = ActionCtx { query: &NoQuery, writer: &NoWriter, choices: &Default::default(), polisher: None };
    r.actions[id].submit(&ctx, &form).unwrap()
}

#[test]
fn every_tab_renders_and_get_writes_nothing() {
    let (_d, root, svc) = setup();
    fs::write(root.join("00_Inbox/Linux_가이드.txt"), b"x").unwrap();
    let r = reg(&svc);
    for (tab, _) in TABS {
        let v = r.pages["org"].render(&NoQuery, &params(&[("tab", tab)])).unwrap();
        assert!(!v.blocks.is_empty(), "{tab}");
    }
    let ctx = ActionCtx { query: &NoQuery, writer: &NoWriter, choices: &Default::default(), polisher: None };
    for id in [
        "org-customer",
        "org-tech",
        "org-techopts",
        "org-doctypes",
        "org-protected",
        "org-advanced",
        "org-settings",
        "org-recover",
        "org-preview",
    ] {
        r.actions[id].render(&ctx, &Params::new()).unwrap();
    }
    r.actions["org-customer"].render(&ctx, &params(&[("name", "수협은행")])).unwrap();
    // 화면을 열기만 해서는 OneDrive 에 아무것도 생기지 않는다.
    let names: Vec<_> = fs::read_dir(&root).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(names.len(), 2, "{names:?}");
    // 설정 전 안내
    let mut r2 = Registry::default();
    OrganizerPlugin::new(None).register(&mut r2);
    assert!(r2.pages["org"].render(&NoQuery, &Params::new()).is_ok());
    assert!(r2.actions.is_empty());
}

#[test]
fn preview_approve_review_flow() {
    let (_d, root, svc) = setup();
    fs::write(root.join("00_Inbox/KVM_설치.txt"), b"x").unwrap();
    fs::write(root.join("00_Inbox/모호한.txt"), b"x").unwrap();
    let r = reg(&svc);
    assert!(matches!(act(&r, "org-preview", Params::new()), ActionResult::Saved { .. }));
    let plan = svc.latest_plan().unwrap();
    let card = OrgCard { svc: svc.clone() }.card(&NoQuery).unwrap();
    assert!(matches!(card.content, CardContent::Stat { ref value, .. } if value == "1"));
    // 아무것도 고르지 않으면 다시 묻는다
    assert!(matches!(act(&r, "org-approve", params(&[("plan", &plan.id)])), ActionResult::Page(_)));
    assert!(root.join("00_Inbox/KVM_설치.txt").exists());
    act(&r, "org-approve", params(&[("plan", &plan.id), ("pick_0", "1")]));
    assert!(root.join("02_기술문서/Linux/KVM_설치.txt").exists());
    // 검토 항목을 직접 옮기기
    act(&r, "org-review", params(&[("src", "00_Inbox/모호한.txt"), ("folder", "04_사내업무/회의록"), ("op", "move")]));
    assert!(root.join("04_사내업무/회의록/모호한.txt").exists());
    assert_eq!(svc.runs(10).len(), 2);
    let v = r.pages["org"].render(&NoQuery, &params(&[("tab", "history")])).unwrap();
    assert!(format!("{:?}", v.blocks).contains("승인 이동"));
    // 옮긴 내용은 OneDrive 98_Logs 의 달별 Markdown 로그에도 남고, 로그 탭에서 보인다.
    let months = svc.log_months();
    assert_eq!(months.len(), 1);
    let text = svc.log_text(&months[0]).unwrap();
    assert!(text.contains("| 옮김 | 00_Inbox/KVM_설치.txt | 02_기술문서/Linux |"));
    assert!(text.contains("검토함 이동"));
    let v = r.pages["org"].render(&NoQuery, &params(&[("tab", "log")])).unwrap();
    let shown = format!("{:?}", v.blocks);
    assert!(shown.contains("KVM_설치.txt") && shown.contains("04_사내업무/회의록"));
}

#[test]
fn customer_add_check_then_save_then_delete() {
    let (_d, root, svc) = setup();
    fs::write(root.join("00_Inbox/[에오스] 20250307_펀진_서버_작업계획서.doc"), b"x").unwrap();
    let r = reg(&svc);
    let version = svc.load_rules_doc().unwrap().version;
    let form = params(&[
        ("version", &version),
        ("op", "check"),
        ("orig", ""),
        ("new_name", "펀진"),
        ("keywords", "펀진\n펀진코리아"),
    ]);
    // 확인 단계: 저장하지 않고 분류 변화를 보여 준다
    let ActionResult::Page(v) = act(&r, "org-customer", form.clone()) else { panic!() };
    assert!(svc.load_rules_doc().unwrap().file.organizer.is_none());
    let shown = format!("{:?}", v.blocks);
    assert!(shown.contains("01_고객사/펀진/작업 계획서"), "{shown}");
    // 저장
    let mut save = form.clone();
    save.insert("op".into(), "save".into());
    assert!(matches!(act(&r, "org-customer", save.clone()), ActionResult::Saved { .. }));
    let doc = svc.load_rules_doc().unwrap();
    assert!(doc.file.customer_rules.iter().any(|c| c.name == "펀진" && c.keywords.len() == 2));
    assert!(doc.file.organizer.is_some());
    assert!(root.join("01_고객사/펀진/작업 계획서").is_dir());
    assert_eq!(svc.rule_backups().len(), 1);
    // 예전 판으로 다시 저장하면 거부 (충돌)
    let ActionResult::Page(v) = act(&r, "org-customer", save) else { panic!() };
    assert!(format!("{:?}", v.blocks).contains("다른 곳에서 바뀌었습니다"));
    // 삭제: 규칙에서만 빠지고 폴더는 남는다
    let del = params(&[("version", &doc.version), ("op", "save"), ("orig", "펀진"), ("delete", "1")]);
    assert!(matches!(act(&r, "org-customer", del), ActionResult::Saved { .. }));
    assert!(!svc.load_rules_doc().unwrap().file.customer_rules.iter().any(|c| c.name == "펀진"));
    assert!(root.join("01_고객사/펀진").is_dir());
}

#[test]
fn tech_vendor_and_doctypes_and_protected() {
    let (_d, root, svc) = setup();
    let r = reg(&svc);
    let v = svc.load_rules_doc().unwrap().version;
    act(&r, "org-tech", params(&[("version", &v), ("op", "save"), ("orig", ""), ("new_name", "Nutanix"), ("keywords", "Nutanix, AHV, Prism"), ("vendor", "1")]));
    let doc = svc.load_rules_doc().unwrap();
    assert!(doc.file.organizer.as_ref().unwrap().vendor_tech_rules.iter().any(|n| n == "Nutanix"));
    assert!(root.join("02_기술문서/Nutanix").is_dir());
    act(&r, "org-doctypes", params(&[
        ("version", &doc.version),
        ("op", "save"),
        ("types", "작업 계획서 = 작업계획\n작업결과보고서 = 작업결과보고서, 결과보고서\n유지보수 = @유지보수"),
        ("default_type", "기타 문서"),
        ("folder_type", "프로젝트"),
        ("maintenance", "정기점검\n유지보수"),
    ]));
    assert!(root.join("01_고객사/수협은행/작업결과보고서").is_dir());
    let rules = svc.rules().unwrap();
    assert!(matches!(
        rules.classify("수협은행_HP-UX_작업결과보고서.pdf", false),
        ewm_organizer::Decision::Move { ref folder, .. } if folder == "01_고객사/수협은행/작업결과보고서"
    ));
    let doc = svc.load_rules_doc().unwrap();
    act(&r, "org-protected", params(&[("version", &doc.version), ("op", "save"), ("protected", "EWM_Data\nObsidian\nPictures\n내자료")]));
    let layout = svc.load_rules_doc().unwrap().file.organizer.unwrap();
    assert_eq!(layout.protected_roots, vec!["EWM_Data", "Obsidian", "Pictures", "내자료"]);
}

#[test]
fn invalid_edits_are_refused() {
    let (_d, _root, svc) = setup();
    let r = reg(&svc);
    let version = svc.load_rules_doc().unwrap().version;
    for (id, form) in [
        ("org-customer", params(&[("version", &version), ("op", "save"), ("new_name", "a/b"), ("keywords", "x")])),
        ("org-customer", params(&[("version", &version), ("op", "save"), ("new_name", "수협은행"), ("keywords", "x")])),
        ("org-advanced", params(&[("version", &version), ("op", "save"), ("layout", "{not json")])),
        ("org-protected", params(&[("version", &version), ("op", "save"), ("protected", "02_기술문서")])),
        ("org-doctypes", params(&[("version", &version), ("op", "save"), ("types", "잘못된 줄"), ("default_type", "x"), ("folder_type", "y"), ("maintenance", "z")])),
    ] {
        assert!(matches!(act(&r, id, form), ActionResult::Page(_)), "{id}");
    }
    assert!(svc.load_rules_doc().unwrap().file.organizer.is_none(), "아무것도 저장되지 않음");
}

#[test]
fn settings_save_and_validate() {
    let (_d, _root, svc) = setup();
    let r = reg(&svc);
    act(&r, "org-settings", params(&[("mode", "mixed"), ("interval_minutes", "30"), ("min_age_hours", "24"), ("auto_tech", "1")]));
    let s = svc.settings();
    assert_eq!(
        (s.mode, s.interval_minutes, s.schedule_enabled, s.auto_tech, s.auto_customer),
        (Mode::Mixed, 30, false, true, false)
    );
    let ActionResult::Page(_) = act(&r, "org-settings", params(&[("mode", "auto"), ("interval_minutes", "1"), ("min_age_hours", "0")])) else {
        panic!()
    };
    assert_eq!(svc.settings().mode, Mode::Mixed, "잘못된 값은 저장하지 않음");
}

#[test]
fn review_delete_asks_then_sends_to_trash() {
    let (d, root, svc) = setup();
    fs::create_dir_all(d.path().join("trash")).unwrap();
    fs::write(root.join("00_Inbox/모호한.txt"), b"x").unwrap();
    fs::write(d.path().join("trash/모호한.txt"), b"old").unwrap();
    let r = reg(&svc);
    act(&r, "org-preview", Params::new());
    // 처음에는 확인 화면만, 파일은 그대로
    let first = act(&r, "org-review", params(&[("src", "00_Inbox/모호한.txt"), ("op", "delete")]));
    assert!(matches!(first, ActionResult::Page(ref v) if v.title == "삭제 확인"));
    assert!(root.join("00_Inbox/모호한.txt").exists());
    act(&r, "org-review", params(&[("src", "00_Inbox/모호한.txt"), ("op", "delete"), ("confirm", "1")]));
    assert!(!root.join("00_Inbox/모호한.txt").exists());
    // 휴지통에 같은 이름이 있으면 덮어쓰지 않고 이름을 바꾼다
    assert_eq!(fs::read(d.path().join("trash/모호한.txt")).unwrap(), b"old");
    assert_eq!(fs::read(d.path().join("trash/모호한 (1).txt")).unwrap(), b"x");
    let text = svc.log_text(&svc.log_months()[0]).unwrap();
    assert!(text.contains("삭제(휴지통) · 삭제 1건"));
    assert!(text.contains("| 삭제 | 00_Inbox/모호한.txt | 휴지통/모호한 (1).txt |"));
    // 정리 대상이 아닌 파일은 지우지 않는다
    fs::create_dir_all(root.join("04_사내업무")).unwrap();
    fs::write(root.join("04_사내업무/a.txt"), b"x").unwrap();
    act(&r, "org-review", params(&[("src", "04_사내업무/a.txt"), ("op", "delete"), ("confirm", "1")]));
    assert!(root.join("04_사내업무/a.txt").exists());
    assert!(svc.runs(1)[0].error.is_some());
}
