//! 규칙 파일 (`OneDrive_Organizer_Rules.json`).
//!
//! - `CustomerRules`, `TechnologyRules`, `MaintenanceRules` 는 Windows PowerShell 정리 스크립트와 같이 쓴다.
//!   PowerShell 은 이 세 항목만 읽고 나머지는 무시한다.
//! - `Organizer` 항목은 이 정리기 전용 설정이다: 폴더 구조, 고정 폴더, 고객사 문서 유형, 폴더 유형 규칙,
//!   검토 규칙, 기술 키워드 가중치. 예전에는 코드에 고정되어 있었다.
//! - `Organizer` 항목이 없는 예전 파일은 예전 코드와 똑같이 동작한다 (코드에 있던 보정 규칙을 덧붙임).
//!   대시보드에서 처음 저장할 때 보정 규칙과 기본 설정이 파일에 그대로 기록된다.

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;
use unicode_normalization::UnicodeNormalization;

pub const LAYOUT_VERSION: u32 = 1;

/// 고객사·기술·유지보수 규칙 한 줄 (PowerShell 과 같은 형식).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct KeywordRule {
    pub name: String,
    pub keywords: Vec<String>,
    /// 모르는 항목은 그대로 보존한다.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl KeywordRule {
    pub fn new(name: &str, keywords: &[&str]) -> Self {
        Self {
            name: name.into(),
            keywords: keywords.iter().map(|k| (*k).to_owned()).collect(),
            extra: Map::new(),
        }
    }
}

/// 규칙 파일 전체.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct RulesFile {
    pub customer_rules: Vec<KeywordRule>,
    pub technology_rules: Vec<KeywordRule>,
    pub maintenance_rules: Vec<KeywordRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organizer: Option<Layout>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct FolderNode {
    pub name: String,
    #[serde(default)]
    pub children: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct DocType {
    pub name: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    /// 유지보수 규칙(`MaintenanceRules`)의 키워드도 이 유형으로 본다.
    #[serde(default, skip_serializing_if = "is_false")]
    pub use_maintenance_rules: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Target {
    #[default]
    Any,
    File,
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CustomerCond {
    /// 고객사 일치 여부와 상관없음
    #[default]
    Any,
    /// 고객사가 하나도 일치하지 않을 때만
    None,
    /// 고객사가 일치할 때만
    Required,
}

/// 규칙이 적용될 조건. 비어 있는 조건은 검사하지 않는다.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Condition {
    /// 이 중 하나가 이름에 들어 있어야 함
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
    /// `Keywords` 와 함께, 이 중 하나도 들어 있어야 함
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also_keywords: Vec<String>,
    /// 파일 확장자 (점 없이). 폴더에는 적용하지 않음.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extensions: Vec<String>,
    /// 이름 전체가 이 중 하나와 같아야 함 (대소문자·구분자 무시)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    #[serde(default)]
    pub target: Target,
    #[serde(default)]
    pub customer: CustomerCond,
    /// OneDrive 최상위 항목에만 적용
    #[serde(default, skip_serializing_if = "is_false")]
    pub root_only: bool,
}

/// 조건이 맞으면 이 폴더로 옮긴다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct RouteRule {
    pub name: String,
    pub folder: String,
    pub reason: String,
    #[serde(flatten)]
    pub when: Condition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ReviewStage {
    /// 폴더 유형 규칙보다 먼저
    #[default]
    BeforeRoutes,
    /// 고객사 판정 뒤, 기술 분류보다 먼저
    AfterCustomer,
}

/// 조건이 맞으면 옮기지 않고 검토함으로 보낸다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ReviewRule {
    pub name: String,
    pub reason: String,
    #[serde(default)]
    pub stage: ReviewStage,
    #[serde(flatten)]
    pub when: Condition,
}

/// 정리기 전용 설정 (`Organizer` 항목).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Layout {
    pub version: u32,
    /// 최상위 분류 폴더와 하위 폴더. 고객사 폴더와 기술 분류 폴더는 규칙에서 자동으로 더해진다.
    pub folders: Vec<FolderNode>,
    pub inbox: String,
    pub customer_root: String,
    pub tech_root: String,
    /// 정리기가 절대 옮기지 않는 최상위 폴더 (분류 폴더는 자동으로 포함)
    pub protected_roots: Vec<String>,
    /// 고객사 문서 유형. 위에서부터 먼저 맞는 것.
    pub customer_doc_types: Vec<DocType>,
    /// 어느 유형에도 맞지 않는 고객사 파일
    pub customer_default_doc_type: String,
    /// 고객사 폴더(디렉터리)
    pub customer_folder_doc_type: String,
    /// 이름만 맞아도 우선하는 기술 분류 (벤더·제품)
    pub vendor_tech_rules: Vec<String>,
    /// 점수를 낮게 주는 일반 용어 (예: NIC)
    #[serde(default)]
    pub tech_weak_keywords: Vec<String>,
    /// 기술 분류에서 세지 않는 키워드 (예: SUM, switch)
    #[serde(default)]
    pub tech_ignored_keywords: Vec<String>,
    /// 1등과 2등 기술 점수가 이만큼 차이나면 1등으로 분류
    pub tech_margin: usize,
    /// 건너뛰는 확장자 (바로가기, 임시 파일)
    pub ignored_extensions: Vec<String>,
    pub route_rules: Vec<RouteRule>,
    pub review_rules: Vec<ReviewRule>,
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn route(name: &str, folder: &str, reason: &str, when: Condition) -> RouteRule {
    RouteRule {
        name: name.into(),
        folder: folder.into(),
        reason: reason.into(),
        when,
    }
}

fn kw(words: &[&str]) -> Condition {
    Condition {
        keywords: strings(words),
        ..Default::default()
    }
}

const ARCHIVES: &[&str] = &["zip", "tar", "tgz", "gz", "7z", "cab"];
const INSTALLERS: &[&str] = &[
    "zip", "tar", "tgz", "gz", "7z", "cab", "exe", "msi", "pkg", "dmg", "bin", "fwpkg",
];

impl Default for Layout {
    /// 예전 코드에 고정되어 있던 값과 같다.
    fn default() -> Self {
        let folder = |name: &str, children: &[&str]| FolderNode {
            name: name.into(),
            children: strings(children),
        };
        let mut route_rules = vec![
            route(
                "ISO",
                "05_설치파일/ISO",
                "ISO 디스크 이미지",
                Condition {
                    extensions: strings(&["iso"]),
                    target: Target::File,
                    ..Default::default()
                },
            ),
            route(
                "RPM",
                "05_설치파일/RPM",
                "RPM 패키지",
                Condition {
                    extensions: strings(&["rpm"]),
                    target: Target::File,
                    ..Default::default()
                },
            ),
            route(
                "기존 백업 폴더",
                "06_자동화/Backup",
                "기존 백업 폴더",
                Condition {
                    names: strings(&["backup"]),
                    target: Target::Folder,
                    root_only: true,
                    ..Default::default()
                },
            ),
            route(
                "CVE 패치",
                "05_설치파일/CVE_Patch",
                "CVE 패치 묶음",
                Condition {
                    keywords: strings(&["CVE Patch", "CVE 패치", "CVE Patch 파일", "CVE"]),
                    extensions: strings(ARCHIVES),
                    ..Default::default()
                },
            ),
            route(
                "펌웨어",
                "05_설치파일/Firmware",
                "펌웨어 설치 파일",
                Condition {
                    keywords: strings(&["Firmware", "펌웨어"]),
                    extensions: strings(INSTALLERS),
                    target: Target::File,
                    ..Default::default()
                },
            ),
            route(
                "드라이버",
                "05_설치파일/Driver",
                "드라이버 설치 파일",
                Condition {
                    keywords: strings(&["Driver", "드라이버"]),
                    extensions: strings(INSTALLERS),
                    target: Target::File,
                    ..Default::default()
                },
            ),
        ];
        for (name, folder, reason, ext) in [
            (
                "설치 패키지",
                "05_설치파일/Utility",
                "실행 파일 또는 설치 패키지",
                &["exe", "msi", "pkg", "dmg"][..],
            ),
            (
                "PowerShell",
                "06_자동화/PowerShell",
                "PowerShell 스크립트",
                &["ps1", "psm1", "psd1"][..],
            ),
            ("Shell", "06_자동화/Shell", "셸 스크립트", &["sh", "bash", "zsh"][..]),
            ("Python", "06_자동화/Python", "Python 스크립트", &["py"][..]),
        ] {
            route_rules.push(route(
                name,
                folder,
                reason,
                Condition {
                    extensions: strings(ext),
                    target: Target::File,
                    ..Default::default()
                },
            ));
        }
        route_rules.push(route(
            "교육 폴더",
            "08_교육/벤더교육",
            "교육 폴더",
            Condition {
                keywords: strings(&["엔지니어교육", "엔지니어 교육", "벤더교육", "벤더 교육"]),
                target: Target::Folder,
                ..Default::default()
            },
        ));
        for (folder, words) in [
            ("작업계획서", &["작업계획서", "작업 계획서"][..]),
            ("검수보고서", &["검수보고서", "검수 보고서"][..]),
            ("정기점검표", &["정기점검", "정기 점검"][..]),
            ("장애보고서", &["장애보고서", "장애 보고서", "장애처리보고서"][..]),
            ("납품확인서", &["납품확인서", "납품 확인서"][..]),
        ] {
            route_rules.push(route(
                &format!("공용 양식: {folder}"),
                &format!("07_표준양식/{folder}"),
                "공용 양식과 문서 유형 일치",
                Condition {
                    keywords: strings(&["양식", "서식", "템플릿", "template"]),
                    also_keywords: strings(words),
                    customer: CustomerCond::None,
                    ..Default::default()
                },
            ));
        }
        for (folder, words) in [
            ("04_사내업무/공지사항", &["공지사항", "최신공지"][..]),
            ("04_사내업무/기술팀", &["기술팀"][..]),
            ("04_사내업무/업무보고", &["업무보고", "업무 보고"][..]),
            ("04_사내업무/견적서", &["견적서"][..]),
            ("04_사내업무/회의록", &["회의록"][..]),
            ("08_교육/벤더교육", &["벤더교육", "벤더 교육"][..]),
            ("08_교육/사내교육", &["사내교육", "사내 교육"][..]),
            ("08_교육/자격증", &["자격증"][..]),
            ("08_교육/세미나", &["세미나"][..]),
            ("09_자산관리/Serial_Number", &["Serial Number", "시리얼 번호"][..]),
            ("09_자산관리/License", &["라이선스", "License"][..]),
            ("09_자산관리/장비목록", &["장비목록", "장비 목록"][..]),
            ("02_기술문서/Security", &["보안 가이드", "취약점 분석", "취약점 점검"][..]),
            ("02_기술문서/Troubleshooting", &["Troubleshooting", "트러블슈팅"][..]),
        ] {
            let name = folder.rsplit('/').next().unwrap_or(folder);
            route_rules.push(route(
                name,
                folder,
                "폴더 유형 키워드 일치",
                Condition {
                    customer: CustomerCond::None,
                    ..kw(words)
                },
            ));
        }
        let review_rules = vec![
            ReviewRule {
                name: "섞인 양식 폴더".into(),
                reason: "기존 양식, 고객사 자료와 보관본이 섞인 폴더의 분류 확인".into(),
                stage: ReviewStage::BeforeRoutes,
                when: Condition {
                    names: strings(&["template"]),
                    target: Target::Folder,
                    root_only: true,
                    ..Default::default()
                },
            },
            ReviewRule {
                name: "고객사 + 별도 유형 폴더".into(),
                reason: "고객사와 별도 폴더 유형이 함께 일치합니다.".into(),
                stage: ReviewStage::BeforeRoutes,
                when: Condition {
                    keywords: strings(&["CVE", "벤더교육", "사내교육", "양식", "템플릿"]),
                    target: Target::Folder,
                    customer: CustomerCond::Required,
                    ..Default::default()
                },
            },
            ReviewRule {
                name: "Sangfor 보안 제품".into(),
                reason: "Sangfor 보안 제품 문서의 분류 확인".into(),
                stage: ReviewStage::AfterCustomer,
                when: Condition {
                    keywords: strings(&["Sangfor"]),
                    also_keywords: strings(&["NGAF", "Network Secure", "Cyber Command"]),
                    ..Default::default()
                },
            },
            ReviewRule {
                name: "HP-UX".into(),
                reason: "HP-UX 문서에 사용할 기술 분류 확인".into(),
                stage: ReviewStage::AfterCustomer,
                when: kw(&["HP-UX"]),
            },
        ];
        Self {
            version: LAYOUT_VERSION,
            folders: vec![
                folder("00_Inbox", &[]),
                folder("01_고객사", &["기타 고객사"]),
                folder("02_기술문서", &["Security", "Troubleshooting"]),
                folder("03_개인", &[]),
                folder("04_사내업무", &["공지사항", "기술팀", "업무보고", "견적서", "회의록"]),
                folder(
                    "05_설치파일",
                    &["ISO", "Firmware", "Driver", "CVE_Patch", "RPM", "Utility"],
                ),
                folder("06_자동화", &["PowerShell", "Shell", "Python", "AI", "Backup"]),
                folder(
                    "07_표준양식",
                    &["작업계획서", "검수보고서", "정기점검표", "장애보고서", "납품확인서"],
                ),
                folder("08_교육", &["벤더교육", "사내교육", "자격증", "세미나"]),
                folder("09_자산관리", &["Serial_Number", "License", "장비목록"]),
                folder("90_Archive", &["2024", "2025", "2026"]),
                folder("98_Logs", &[]),
                folder("99_미분류", &["검토 필요", "민감정보 검토"]),
            ],
            inbox: "00_Inbox".into(),
            customer_root: "01_고객사".into(),
            tech_root: "02_기술문서".into(),
            protected_roots: strings(&[
                "Powershell",
                "Rust",
                "EOS",
                crate::backup_cleanup::HOLD,
                "EWM_Data",
                "Obsidian",
                "Pictures",
            ]),
            customer_doc_types: vec![
                DocType {
                    name: "작업 계획서".into(),
                    keywords: strings(&[
                        "작업계획",
                        "작업 계획",
                        "패치계획서",
                        "점검계획서",
                        "작업_계획",
                        "작업-계획",
                    ]),
                    use_maintenance_rules: false,
                },
                DocType {
                    name: "장애처리보고서".into(),
                    keywords: strings(&[
                        "장애처리보고서",
                        "장애 처리 보고서",
                        "장애조치보고서",
                        "장애 조치 보고서",
                        "장애보고서",
                        "장애 보고서",
                    ]),
                    use_maintenance_rules: false,
                },
                DocType {
                    name: "유지보수".into(),
                    keywords: vec![],
                    use_maintenance_rules: true,
                },
            ],
            customer_default_doc_type: "기타 문서".into(),
            customer_folder_doc_type: "프로젝트".into(),
            vendor_tech_rules: strings(&["Dell", "Sangfor HCI"]),
            tech_weak_keywords: strings(&["NIC"]),
            tech_ignored_keywords: strings(&["bond", "switch", "horizon", "sum"]),
            tech_margin: 10,
            ignored_extensions: strings(&[
                "lnk",
                "url",
                "tmp",
                "temp",
                "part",
                "download",
                "crdownload",
            ]),
            route_rules,
            review_rules,
        }
    }
}

impl Layout {
    pub fn top_names(&self) -> impl Iterator<Item = &str> {
        self.folders.iter().map(|f| f.name.as_str())
    }

    /// 고객사 폴더 하나에 만드는 하위 폴더 (중복 없이, 순서 유지).
    pub fn customer_subfolders(&self) -> Vec<String> {
        let mut out: Vec<String> = vec![self.customer_folder_doc_type.clone()];
        out.extend(self.customer_doc_types.iter().map(|d| d.name.clone()));
        out.push(self.customer_default_doc_type.clone());
        let mut seen = HashSet::new();
        out.retain(|n| seen.insert(n.clone()));
        out
    }
}

impl RulesFile {
    pub fn parse(text: &str) -> Result<Self> {
        let file: Self = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .context("OneDrive 규칙 JSON 형식 확인")?;
        Ok(file)
    }

    /// PowerShell 이 읽던 형식을 유지해 저장한다: UTF-8 BOM, 들여쓰기 4칸.
    pub fn to_text(&self) -> Result<String> {
        let mut out = Vec::new();
        let fmt = serde_json::ser::PrettyFormatter::with_indent(b"    ");
        let mut ser = serde_json::Serializer::with_formatter(&mut out, fmt);
        self.serialize(&mut ser)?;
        let mut text = String::from('\u{feff}');
        text.push_str(std::str::from_utf8(&out)?);
        text.push('\n');
        Ok(text)
    }

    /// 실제로 쓰는 규칙. `Organizer` 항목이 없으면 예전 코드의 보정 규칙을 덧붙인다.
    pub fn effective(&self) -> (Self, Layout) {
        match &self.organizer {
            Some(layout) => (self.clone(), layout.clone()),
            None => {
                let mut file = self.clone();
                apply_legacy_patches(&mut file);
                (file, Layout::default())
            }
        }
    }

    /// 예전 형식이면 보정 규칙과 기본 설정을 파일 내용에 그대로 기록한 형태로 바꾼다.
    pub fn migrated(&self) -> Self {
        let (mut file, layout) = self.effective();
        file.organizer = Some(layout);
        file
    }

    pub fn validate(&self) -> Result<()> {
        for (group, list) in [
            ("고객사", &self.customer_rules),
            ("기술", &self.technology_rules),
            ("유지보수", &self.maintenance_rules),
        ] {
            ensure!(!list.is_empty(), "{group} 규칙이 비어 있습니다.");
            let mut names = HashSet::new();
            for rule in list {
                ensure!(
                    safe_component(&rule.name),
                    "{group} 규칙에 쓸 수 없는 이름: {:?} (폴더 이름으로 쓰입니다)",
                    rule.name
                );
                ensure!(
                    names.insert(crate::classify::normalize(&rule.name)),
                    "{group} 규칙 이름이 겹칩니다: {}",
                    rule.name
                );
                ensure!(
                    !rule.keywords.is_empty()
                        && rule
                            .keywords
                            .iter()
                            .all(|w| !crate::classify::normalize(w).is_empty()),
                    "{group} 규칙 '{}' 에 비어 있는 키워드가 있습니다.",
                    rule.name
                );
            }
        }
        if let Some(layout) = &self.organizer {
            validate_layout(layout)?;
        }
        Ok(())
    }
}

fn validate_layout(l: &Layout) -> Result<()> {
    ensure!(
        l.version == LAYOUT_VERSION,
        "Organizer.Version 은 {LAYOUT_VERSION} 이어야 합니다."
    );
    let mut tops = HashSet::new();
    for f in &l.folders {
        ensure!(safe_component(&f.name), "쓸 수 없는 폴더 이름: {:?}", f.name);
        ensure!(
            tops.insert(f.name.clone()),
            "최상위 폴더가 겹칩니다: {}",
            f.name
        );
        for c in &f.children {
            ensure!(safe_component(c), "쓸 수 없는 폴더 이름: {:?}", c);
        }
    }
    for (what, name) in [
        ("Inbox", &l.inbox),
        ("CustomerRoot", &l.customer_root),
        ("TechRoot", &l.tech_root),
    ] {
        ensure!(
            tops.contains(name),
            "Organizer.{what} ({name}) 이 Folders 에 없습니다."
        );
    }
    for p in &l.protected_roots {
        ensure!(safe_component(p), "쓸 수 없는 고정 폴더 이름: {:?}", p);
        ensure!(
            !tops.contains(p),
            "고정 폴더 '{p}' 는 분류 폴더와 이름이 같습니다."
        );
    }
    for name in l.customer_subfolders() {
        ensure!(safe_component(&name), "쓸 수 없는 문서 유형 이름: {:?}", name);
    }
    ensure!(l.tech_margin <= 100, "TechMargin 은 0~100 사이여야 합니다.");
    for r in &l.route_rules {
        ensure!(!r.name.trim().is_empty(), "이름 없는 폴더 유형 규칙이 있습니다.");
        check_folder(l, &r.folder).with_context(|| format!("폴더 유형 규칙 '{}'", r.name))?;
        check_condition(&r.when).with_context(|| format!("폴더 유형 규칙 '{}'", r.name))?;
    }
    for r in &l.review_rules {
        ensure!(!r.name.trim().is_empty(), "이름 없는 검토 규칙이 있습니다.");
        check_condition(&r.when).with_context(|| format!("검토 규칙 '{}'", r.name))?;
    }
    Ok(())
}

/// 목적지 폴더는 분류 폴더 아래여야 한다 (Inbox, 98_Logs 제외).
pub fn check_folder(l: &Layout, folder: &str) -> Result<()> {
    let parts: Vec<&str> = folder.split('/').collect();
    ensure!(
        parts.len() >= 2,
        "목적지는 '최상위 폴더/하위 폴더' 형식이어야 합니다: {folder}"
    );
    for p in &parts {
        ensure!(safe_component(p), "쓸 수 없는 폴더 이름: {folder}");
    }
    ensure!(
        l.top_names().any(|t| t == parts[0]) && parts[0] != l.inbox && parts[0] != "98_Logs",
        "목적지 최상위 폴더 '{}' 는 분류 폴더가 아닙니다.",
        parts[0]
    );
    Ok(())
}

fn check_condition(c: &Condition) -> Result<()> {
    if c.keywords.is_empty() && c.extensions.is_empty() && c.names.is_empty() {
        bail!("Keywords, Extensions, Names 중 하나는 있어야 합니다.");
    }
    for e in &c.extensions {
        ensure!(
            !e.is_empty() && !e.starts_with('.') && e.chars().all(|c| c.is_ascii_alphanumeric()),
            "확장자는 점 없이 영문·숫자로 적습니다: {e:?}"
        );
    }
    Ok(())
}

/// 예전 코드에서 덧붙이던 보정 규칙.
fn apply_legacy_patches(file: &mut RulesFile) {
    add_rule(
        &mut file.customer_rules,
        "애큐온저축은행",
        &["애큐온저축은행", "애큐온 저축은행"],
    );
    add_rule(
        &mut file.customer_rules,
        "CJ올리브네트웍스",
        &["CJ 올리브네트웍스"],
    );
    add_rule(&mut file.customer_rules, "SK이노베이션", &["SKI-VDI", "SKI VDI"]);
    add_rule(
        &mut file.technology_rules,
        "Dell",
        &[
            "Dell",
            "Dell EMC",
            "PowerEdge",
            "iDRAC",
            "DRAC5",
            "OpenManage",
            "OMSA",
            "OME",
            "PERC",
            "PowerStore",
            "PowerScale",
            "Isilon",
            "OneFS",
            "PowerMax",
            "PowerFlex",
            "PowerVault",
            "Unity XT",
            "VxRail",
            "PowerProtect",
            "Data Domain",
            "ObjectScale",
            "CloudIQ",
        ],
    );
    add_rule(
        &mut file.technology_rules,
        "Sangfor HCI",
        &[
            "Sangfor HCI",
            "HCI aSV",
            "aSV",
            "aSAN",
            "aNET",
            "aSEC",
            "aServer",
        ],
    );
    // 브랜드 이름만으로는 Sangfor 보안 제품도 걸린다.
    for rule in &mut file.technology_rules {
        if rule.name.eq_ignore_ascii_case("Sangfor HCI") {
            rule.keywords.retain(|word| {
                !matches!(crate::classify::normalize(word).as_str(), "sangfor" | "hci")
            });
        }
    }
}

fn add_rule(rules: &mut Vec<KeywordRule>, name: &str, keywords: &[&str]) {
    if let Some(rule) = rules.iter_mut().find(|rule| rule.name == name) {
        for word in keywords {
            if !rule.keywords.iter().any(|k| k == word) {
                rule.keywords.push((*word).to_owned());
            }
        }
    } else {
        rules.push(KeywordRule::new(name, keywords));
    }
}

/// 폴더 이름으로 쓸 수 있는지 (Windows 에서도 동기화되도록 Windows 규칙까지 검사).
pub fn safe_component(name: &str) -> bool {
    let normalized: String = name.nfkc().collect();
    let stem = normalized
        .split('.')
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();
    let reserved_number = ["COM", "LPT"].iter().any(|prefix| {
        stem.strip_prefix(prefix)
            .is_some_and(|suffix| suffix.len() == 1 && matches!(suffix.as_bytes()[0], b'1'..=b'9'))
    });
    !name.is_empty()
        && !name.starts_with('.')
        && name.trim() == name
        && !normalized.ends_with(['.', ' '])
        && !normalized
            .chars()
            .any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
        && !matches!(stem.as_str(), "CON" | "AUX" | "PRN" | "NUL")
        && !reserved_number
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEGACY: &str = "\u{feff}{\"CustomerRules\":[{\"Name\":\"A\",\"Keywords\":[\"ACME\"]}],\"TechnologyRules\":[{\"Name\":\"Linux\",\"Keywords\":[\"Linux\"]},{\"Name\":\"Sangfor HCI\",\"Keywords\":[\"Sangfor\",\"aSV\"]}],\"MaintenanceRules\":[{\"Name\":\"M\",\"Keywords\":[\"정기점검\"]}],\"Note\":\"keep\"}";

    #[test]
    fn legacy_file_round_trips_and_migrates() -> Result<()> {
        let file = RulesFile::parse(LEGACY)?;
        file.validate()?;
        assert!(file.organizer.is_none());
        assert_eq!(file.extra["Note"], "keep");
        let (eff, layout) = file.effective();
        assert!(eff.technology_rules.iter().any(|r| r.name == "Dell"));
        let sangfor = eff.technology_rules.iter().find(|r| r.name == "Sangfor HCI").unwrap();
        assert!(!sangfor.keywords.iter().any(|k| k == "Sangfor"));
        assert_eq!(layout, Layout::default());

        let migrated = file.migrated();
        migrated.validate()?;
        let text = migrated.to_text()?;
        assert!(text.starts_with('\u{feff}'));
        assert!(text.contains("\n    \"CustomerRules\""));
        let back = RulesFile::parse(&text)?;
        assert_eq!(back, migrated);
        // 기록된 뒤에는 보정 규칙을 다시 덧붙이지 않는다 (삭제가 유지됨).
        let mut edited = back.clone();
        edited.technology_rules.retain(|r| r.name != "Dell");
        assert!(!edited.effective().0.technology_rules.iter().any(|r| r.name == "Dell"));
        Ok(())
    }

    #[test]
    fn rejects_bad_names_and_destinations() {
        let mut file = RulesFile::parse(LEGACY).unwrap().migrated();
        file.customer_rules.push(KeywordRule::new("../x", &["x"]));
        assert!(file.validate().is_err());
        let mut file = RulesFile::parse(LEGACY).unwrap().migrated();
        file.organizer.as_mut().unwrap().route_rules[0].folder = "00_Inbox/x".into();
        assert!(file.validate().is_err());
        let mut file = RulesFile::parse(LEGACY).unwrap().migrated();
        file.organizer.as_mut().unwrap().protected_roots.push("02_기술문서".into());
        assert!(file.validate().is_err());
    }
}
