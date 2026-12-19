//! 작성 플러그인.
//!
//! - `/a/doc-new`  : 기술 문서 새로 쓰기. 기본 정보·속성·본문 7개 섹션을 토글로 나눠 받고, 저장할 때 Markdown 한 파일로 합친다.
//! - `/a/doc-edit` : 기술 문서 고치기. 문서를 `##` 제목 기준으로 나눠 같은 토글로 보여 준다 (충돌 확인).
//!   양식에 없는 섹션과 첫 섹션 앞 내용도 그대로 남고, 고치지 않은 부분은 글자 하나 바뀌지 않는다.
//!   `?raw=1` 이면 예전처럼 파일 전체를 한 칸에서 고친다.
//!
//! 원본 쓰기는 코어의 `SourceWriter` 만 사용한다 (경로 검사·백업·충돌 확인은 코어가 맡음).
//! 문서 속성 목록은 설정에서 바꿀 수 있다: 원본 options 의 `doc_properties = "customer,model,serial,os"`.

use std::collections::{BTreeMap, BTreeSet};

use ewm_core_api::*;

pub struct AuthoringPlugin;

pub const ID: &str = "authoring";

/// 기술 문서 양식의 속성 (키, 화면 이름). 작성자는 넣지 않는다. 작성일·수정일은 저장할 때 자동으로 넣는다.
pub const DEFAULT_PROPERTIES: &[(&str, &str)] =
    &[("customer", "고객사"), ("model", "장비(모델)"), ("serial", "시리얼"), ("os", "OS / 버전")];

/// 본문 섹션 (이름, 안내, 고정 폭 글꼴 여부, 줄 수)
pub const SECTIONS: &[(&str, &str, bool, u32)] = &[
    ("개요", "작업 대상과 목적을 1~2문장으로 기술합니다.", false, 3),
    ("사전 조건", "작업에 필요한 계정, 파일, 매체(USB 등), 네트워크 조건과 사전 백업 여부를 기재합니다.", false, 5),
    ("작업 절차", "작업 순서를 번호 목록으로 기술합니다.\n\n```bash\n명령어는 코드 블록으로 작성합니다\n```", true, 12),
    ("확인 방법", "정상 동작 여부를 판단하는 명령과 기대 결과를 기재합니다.", true, 8),
    ("롤백", "작업 실패 시 원상 복구하는 절차를 기술합니다.", true, 6),
    ("문제와 해결", "작업 중 발생한 오류와 조치 내용을 기재합니다. 관련 장애 이력이 있으면 연결합니다.", false, 5),
    ("참고", "관련 문서 [[링크]]와 제조사(벤더) 문서를 기재합니다.", false, 3),
];

/// 작업 문서(체크리스트형) 본문 섹션 (이름, 안내, 고정 폭 글꼴 여부, 줄 수). 앞의 세 섹션은 줄마다 체크 항목이 된다.
pub const WORK_SECTIONS: &[(&str, &str, bool, u32)] = &[
    ("사전 작업", "작업 시작 전에 준비하고 확인할 항목을 한 줄에 하나씩 입력합니다. 저장하면 체크 항목으로 바뀝니다.", false, 6),
    ("작업 내용", "작업 단계를 순서대로 한 줄에 하나씩 입력합니다. 저장하면 체크 항목으로 바뀝니다.", false, 8),
    ("확인 및 점검", "작업 후 확인하고 점검할 항목을 한 줄에 하나씩 입력합니다. 저장하면 체크 항목으로 바뀝니다.", false, 5),
    ("작업 진행 내용", "작업하면서 진행한 내용을 기록합니다. [현재 시간] 버튼(Alt+T)을 누르면 줄 앞에 시각이 입력됩니다.", false, 8),
    ("특이 사항", "작업 중 확인한 값, 발생한 문제와 조치, 메모를 기재합니다.", false, 5),
];
/// 작업 진행 내용 섹션 위치 (WORK_SECTIONS 안)
const WORK_LOG: usize = 3;
/// 작성 방식 (속성 값, 화면 이름)
const WORK_FORMATS: &[(&str, &str)] = &[("checklist", "체크리스트형"), ("memo", "간단 메모형")];

/// 작업 계획서(앞의 세 섹션)·작업 진행 내용의 작성 방식. 비어 있으면 계획서는 체크리스트형, 진행 내용은 간단 메모형.
fn work_formats(get: &dyn Fn(&str) -> String) -> (bool, bool) {
    (get("plan_format") != "memo", get("log_format") == "checklist")
}

/// 이 섹션을 줄마다 체크 항목으로 바꾸는가 (작성 방식에 따라)
fn work_section_checks(idx: Option<usize>, plan_check: bool, log_check: bool) -> bool {
    match idx {
        Some(i) if i < WORK_CHECKLISTS => plan_check,
        Some(WORK_LOG) => log_check,
        _ => false,
    }
}

fn format_select(name: &str, label: &str, value: &str, default: &str, help: &str) -> FormField {
    let v = if WORK_FORMATS.iter().any(|(k, _)| *k == value) { value } else { default };
    FormField::new(name, label, FieldKind::Select(WORK_FORMATS.iter().map(|(k, l)| (k.to_string(), l.to_string())).collect()))
        .value(v)
        .help(help)
}

/// 작업 계획서 묶음 (작성 방식 고르기)
fn plan_group(get: &dyn Fn(&str) -> String) -> Vec<FormField> {
    vec![
        group("작업 계획서", true).help("사전 작업, 작업 내용, 확인 및 점검이 작업 계획서입니다."),
        format_select("prop_plan_format", "작업 계획서 작성 방식", &get("prop_plan_format"), "checklist", "체크리스트형은 한 줄이 체크 항목 하나가 됩니다. 바꾸면 아래 세 칸의 내용도 함께 바뀝니다."),
    ]
}

fn log_select(get: &dyn Fn(&str) -> String) -> FormField {
    format_select("prop_log_format", "작성 방식", &get("prop_log_format"), "memo", "간단 메모형은 입력한 그대로 저장됩니다.")
}
/// 줄마다 체크 항목으로 바꾸는 작업 문서 섹션 수 (WORK_SECTIONS 앞에서부터)
const WORK_CHECKLISTS: usize = 3;
/// 예전 이름 (이 이름으로 된 기존 문서도 같은 섹션으로 읽는다)
const WORK_OLD_NAMES: [&str; WORK_CHECKLISTS] = ["작업 전", "작업 중", "작업 후"];

/// 제목(번호 뗀 것)이 이 이름이거나 "이름 …" 꼴인가
fn heading_is(b: &str, name: &str) -> bool {
    b == name || b.starts_with(&format!("{name} "))
}

/// 작업 문서 섹션 제목 → 양식의 몇 번째 섹션인지 (예전 이름 포함)
fn work_section_index(h: &str) -> Option<usize> {
    let b = bare_heading(h);
    WORK_SECTIONS
        .iter()
        .position(|(n, ..)| heading_is(b, n))
        .or_else(|| WORK_OLD_NAMES.iter().position(|n| heading_is(b, n)))
}

/// 작업 문서 상태
pub const WORK_STATUSES: &[&str] = &["계획", "진행 중", "완료", "취소"];
/// 기술 문서 상태 (머리말 키 status, 작업 문서와 같은 키)
pub const DOC_STATUSES: &[&str] = &["작성 중", "완료"];

/// 작업 문서를 저장할 폴더 (원본 options `work_folder` 가 있으면 그것)
pub const DEFAULT_WORK_FOLDER: &str = "작업 기록";

/// 프로젝트명 선택지에서 프로젝트와 고객사를 나누는 표시 (화면이 data-c 로 바꾼다)
pub const PROJECT_MARK: char = '\u{1f}';

/// 선택지를 고를 수 있는 칸 (키, 화면 이름). 설정 '선택지 관리'에서 칸별로 더하고 뺀다.
pub const CHOICE_FIELDS: &[(&str, &str)] =
    &[("category", "분류"), ("os", "OS / 버전"), ("model", "장비(모델)"), ("customer", "고객사"), ("project", "프로젝트"), ("tags", "태그")];

/// 처음 쓰는 선택지.
pub fn default_choices() -> BTreeMap<String, Vec<String>> {
    let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    [
        ("category", v(&["설치", "점검", "장애조치", "설정", "매뉴얼"])),
        (
            "os",
            v(&["RHEL 8.10", "RHEL 9.4", "RHEL 9.6", "Rocky 9", "Ubuntu 22.04", "Windows Server 2022", "ESXi 8.0", "Proxmox VE 8"]),
        ),
        ("model", vec![]),
        ("customer", vec![]),
        ("tags", vec![]),
    ]
    .into_iter()
    .map(|(k, l)| (k.to_string(), l))
    .collect()
}

impl Plugin for AuthoringPlugin {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: ID.into(),
            name: "작성".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            requires_api: ApiVersion { major: 1, minor: 4 },
        }
    }

    fn register(&self, reg: &mut Registry) {
        reg.add_action("doc-new", Box::new(DocNew));
        reg.add_action("doc-edit", Box::new(DocEdit));
        reg.add_action("work-new", Box::new(WorkNew));
        reg.add_action("doc-check", Box::new(DocCheck));
        reg.add_dashboard_card(5, Box::new(QuickWriteCard));
    }
}

fn err(e: WriteError) -> QueryError {
    QueryError(e.to_string())
}

fn notice(tone: &str, text: impl Into<String>) -> Block {
    Block::Notice { tone: tone.into(), text: text.into() }
}

/// 문서를 쓸 Obsidian 원본 (첫 번째).
fn doc_source(w: &dyn SourceWriter) -> Option<WritableSource> {
    w.sources().into_iter().find(|s| s.adapter == "obsidian")
}

/// (속성 키, 화면 이름) 목록. 설정 `doc_properties` 가 있으면 그것을 쓴다 (`키` 또는 `키=이름`).
fn properties(src: &WritableSource) -> Vec<(String, String)> {
    match src.options.get("doc_properties") {
        Some(list) => list
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| match s.split_once('=') {
                Some((k, l)) => (k.trim().to_string(), l.trim().to_string()),
                None => (s.to_string(), s.to_string()),
            })
            .collect(),
        None => DEFAULT_PROPERTIES.iter().map(|(k, l)| (k.to_string(), l.to_string())).collect(),
    }
}

/// 파일 이름으로 쓸 수 없는 문자를 바꾼다.
pub fn safe_file_name(title: &str) -> String {
    let s: String = title
        .chars()
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '#' | '^' | '[' | ']') { '-' } else { c })
        .collect();
    let s = s.trim().trim_start_matches(['.', '~', '$']).trim();
    s.chars().take(80).collect::<String>().trim().to_string()
}

fn clean_folder(folder: &str) -> String {
    folder.split('/').map(str::trim).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/")
}

/// YAML 문자열 값 (항상 큰따옴표).
fn yq(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn parse_tags(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in s.split([',', ' ']).map(|t| t.trim().trim_start_matches('#')).filter(|t| !t.is_empty()) {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(t)) {
            out.push(t.to_string());
        }
    }
    out
}

/// 오늘 날짜 (YYYY-MM-DD, 한국 시간)
fn today() -> String {
    let z = (unix_now() + 9 * 3600).div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// 줄바꿈을 맞추고 앞뒤 빈 줄을 뗀 섹션 내용 (비교·화면용).
fn norm(s: &str) -> String {
    s.replace("\r\n", "\n").trim_start_matches('\n').trim_end().to_string()
}

fn section_heading(i: usize) -> String {
    format!("{}. {}", i + 1, SECTIONS[i].0)
}

type Sec = (&'static str, &'static str, bool, u32);

/// 양식의 섹션 목록 (기술 문서 / 작업 문서)
fn tpl_sections(work: bool) -> &'static [Sec] {
    if work { WORK_SECTIONS } else { SECTIONS }
}

/// 양식 섹션의 `##` 제목. 기술 문서는 번호를 붙이고 작업 문서는 이름만.
fn tpl_heading(work: bool, i: usize) -> String {
    if work { WORK_SECTIONS[i].0.to_string() } else { section_heading(i) }
}

/// 섹션 제목이 작업 문서의 체크리스트 섹션인가 ("작업 중 — test-db02" 처럼 뒤에 덧붙인 것도 포함)
fn is_checklist_heading(h: &str) -> bool {
    work_section_index(h).is_some_and(|i| i < WORK_CHECKLISTS)
}

/// 체크리스트 칸: 빈 줄이 아닌 줄을 `- [ ] 내용` 으로 바꾼다. 이미 체크 항목인 줄과 들여 쓴 줄은 그대로 둔다.
pub fn to_checklist(text: &str) -> String {
    norm(text)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let t = l.trim();
            let is_task = t.len() > 4 && (t.starts_with("- [") || t.starts_with("* [")) && t.as_bytes().get(4) == Some(&b']');
            if is_task || l.starts_with(' ') || l.starts_with('\t') || t.starts_with("```") || t.starts_with('#') {
                l.to_string()
            } else {
                let item = t.trim_start_matches(['-', '*', '•', '·']).trim_start();
                let digits = item.chars().take_while(char::is_ascii_digit).count();
                let item = if digits > 0 { item[digits..].trim_start_matches(['.', ')']).trim_start() } else { item };
                format!("- [ ] {item}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 섹션 제목에서 번호를 뗀 이름 ("3. 작업 절차" → "작업 절차").
fn bare_heading(h: &str) -> &str {
    h.trim_start_matches(|c: char| c.is_ascii_digit()).trim_start_matches(['.', ')']).trim()
}

// ---------------------------------------------------------------------------
// 선택지
// ---------------------------------------------------------------------------

/// 칸별 선택지: 설정에서 관리하는 목록 + 이미 색인된 값(캘린더·Excel·문서).
fn choice_options(ctx: &ActionCtx) -> BTreeMap<&'static str, Vec<String>> {
    let defaults = default_choices();
    let mut seen: BTreeMap<&'static str, BTreeSet<String>> = BTreeMap::new();
    let recs = ctx.query.list(&ListFilter::default(), ListOrder::Title, 5000).unwrap_or_default();
    for r in &recs {
        for (key, fields) in [("customer", &["customer"][..]), ("model", &["model", "모델"][..]), ("os", &["os"][..])] {
            for f in fields {
                if let Some(v) = r.fields.get(*f).map(|v| v.trim()) {
                    if !v.is_empty() && v.chars().count() <= 60 && !v.chars().any(char::is_control) {
                        seen.entry(key).or_default().insert(v.to_string());
                    }
                }
            }
        }
    }
    let tags: BTreeSet<String> = ctx.query.tags("doc").unwrap_or_default().into_iter().map(|(t, _)| t).collect();
    seen.insert("tags", tags);
    // 프로젝트명: 등록된 "고객사|프로젝트" 와 문서에 쓰인 (고객사, 프로젝트) 를 "프로젝트\u{1f}고객사" 로 넘긴다.
    // 화면은 고객사를 고르면 그 고객사의 프로젝트만 보인다.
    let mut projects: Vec<String> = Vec::new();
    let mut push = |c: &str, p: &str| {
        let (c, p) = (c.trim(), p.trim());
        if p.is_empty() || p.chars().count() > 60 || p.chars().any(char::is_control) || c.chars().any(char::is_control) {
            return;
        }
        let v = format!("{p}{PROJECT_MARK}{c}");
        if projects.len() < 500 && !projects.iter().any(|o| o.eq_ignore_ascii_case(&v)) {
            projects.push(v);
        }
    };
    for e in ctx.choices.get("project").cloned().unwrap_or_default() {
        match e.split_once('|') {
            Some((c, p)) => push(c, p),
            None => push("", &e),
        }
    }
    for r in &recs {
        if let Some(p) = r.fields.get("project") {
            push(r.fields.get("customer").map(String::as_str).unwrap_or(""), p);
        }
    }
    CHOICE_FIELDS
        .iter()
        .map(|(k, _)| {
            if *k == "project" {
                return (*k, std::mem::take(&mut projects));
            }
            let mut out: Vec<String> = ctx.choices.get(*k).or(defaults.get(*k)).cloned().unwrap_or_default();
            for v in seen.remove(k).unwrap_or_default() {
                if out.len() >= 300 {
                    break;
                }
                if !out.iter().any(|o| o.eq_ignore_ascii_case(&v)) {
                    out.push(v);
                }
            }
            (*k, out)
        })
        .collect()
}

fn field_kind(opts: &BTreeMap<&'static str, Vec<String>>, key: &str) -> FieldKind {
    match opts.get(key) {
        Some(o) => FieldKind::Choices { options: o.clone(), multi: key == "tags" },
        None => FieldKind::Text,
    }
}

fn group(label: &str, open: bool) -> FormField {
    FormField::new(&format!("_g_{label}"), label, FieldKind::Group(open))
}

/// 작업 계획서 안의 작은 묶음 (사전 작업·작업 내용·확인 및 점검)
fn sub_group(label: &str, open: bool) -> FormField {
    FormField::new(&format!("_g_{label}"), label, FieldKind::SubGroup(open))
}

/// 기본 정보·속성 칸 (새 문서와 고치기가 같이 쓴다).
fn meta_fields(ctx: &ActionCtx, src: &WritableSource, get: &dyn Fn(&str) -> String, folder: Option<Vec<String>>) -> Vec<FormField> {
    let opts = choice_options(ctx);
    let mut fields = vec![group("기본 정보", true)];
    let new = folder.is_some();
    if let Some(folders) = folder {
        fields.push(
            FormField::new("folder", "폴더", FieldKind::Suggest(folders))
                .value(get("folder"))
                .help("목록에 없는 폴더는 새로 생성됩니다.")
                .placeholder("비워 두면 최상위에 저장됩니다"),
        );
        fields.push(FormField::new("title", "제목", FieldKind::Text).value(get("title")).required().placeholder("파일 이름으로도 사용됩니다"));
    } else {
        fields.push(
            FormField::new("title", "제목", FieldKind::Text).value(get("title")).required().help("파일 이름은 유지되며 문서 내 제목만 변경됩니다."),
        );
    }
    fields.push(
        FormField::new("category", "분류", field_kind(&opts, "category"))
            .value(get("category"))
            .placeholder("선택하거나 직접 입력하십시오"),
    );
    // 상태: 새 문서는 '작성 중', 상태가 없는 예전 문서는 '완료'
    let status = {
        let s = get("prop_status");
        if !s.trim().is_empty() { s.trim().to_string() } else if new { DOC_STATUSES[0].to_string() } else { DOC_STATUSES[1].to_string() }
    };
    let mut statuses: Vec<(String, String)> = DOC_STATUSES.iter().map(|s| (s.to_string(), s.to_string())).collect();
    if !statuses.iter().any(|(v, _)| *v == status) {
        statuses.push((status.clone(), status.clone()));
    }
    fields.push(FormField::new("prop_status", "상태", FieldKind::Select(statuses)).value(status).help("작성 중인 문서는 목록에서 '작성 중'으로 거를 수 있습니다."));
    fields.push(group("속성", false).help("작성일과 수정일은 저장 시 자동으로 입력됩니다. 선택지는 설정의 '선택지 관리'에서 변경합니다."));
    for (k, label) in properties(src) {
        let name = format!("prop_{k}");
        let mut f = FormField::new(&name, &label, field_kind(&opts, &k)).value(get(&name));
        if k == "os" {
            f = f.placeholder("운영체제");
        }
        fields.push(f);
    }
    fields.push(
        FormField::new("tags", "태그", field_kind(&opts, "tags")).value(get("tags")).placeholder("쉼표로 구분하여 입력하십시오"),
    );
    fields
}

/// 작업 문서의 기본 정보·속성 칸 (새 작업 문서와 고치기가 같이 쓴다).
fn work_meta_fields(ctx: &ActionCtx, get: &dyn Fn(&str) -> String, new: bool) -> Vec<FormField> {
    let opts = choice_options(ctx);
    let status = {
        let s = get("prop_status");
        if s.is_empty() { WORK_STATUSES[0].to_string() } else { s }
    };
    let mut statuses: Vec<(String, String)> = WORK_STATUSES.iter().map(|s| (s.to_string(), s.to_string())).collect();
    if !statuses.iter().any(|(v, _)| *v == status) {
        statuses.push((status.clone(), status.clone()));
    }
    let mut title = FormField::new("title", "작업명", FieldKind::Text).value(get("title")).required();
    title = if new {
        title.placeholder("파일 이름에도 사용됩니다")
    } else {
        title.help("파일 이름은 유지되며 문서 내 제목만 변경됩니다.")
    };
    vec![
        group("기본 정보", true),
        FormField::new("prop_customer", "고객사", field_kind(&opts, "customer"))
            .value(get("prop_customer"))
            .placeholder("선택하거나 직접 입력하십시오"),
        FormField::new("prop_project", "프로젝트", field_kind(&opts, "project")).value(get("prop_project")).placeholder("해당 프로젝트가 있으면 입력하십시오"),
        title,
        FormField::new("prop_work_date", "작업일", FieldKind::Date).value(get("prop_work_date")),
        FormField::new("prop_target", "대상", FieldKind::Text).value(get("prop_target")).placeholder("장비 또는 호스트 이름을 입력하십시오"),
        FormField::new("prop_status", "상태", FieldKind::Select(statuses)).value(status),
        group("속성", false).help("작성일과 수정일은 저장 시 자동으로 입력됩니다."),
        FormField::new("tags", "태그", field_kind(&opts, "tags")).value(get("tags")).placeholder("쉼표로 구분하여 입력하십시오"),
    ]
}

/// 작업 문서 속성 키 (머리말 순서)
const WORK_PROPS: &[&str] = &["customer", "project", "work_date", "target", "status", "plan_format", "log_format"];

fn section_field(name: &str, sec: Option<&Sec>, value: String) -> FormField {
    let (code, rows, hint) = match sec {
        Some(s) => (s.2, s.3, Some(s.1)),
        None => (value.contains("```"), 8, None),
    };
    let rows = rows.max(value.lines().count() as u32 + 1).min(30);
    let kind = if code { FieldKind::Code(rows) } else { FieldKind::TextArea(rows) };
    let mut f = FormField::new(name, "", kind).value(value);
    if let Some(h) = hint {
        f = f.placeholder(h);
    }
    f
}

// ---------------------------------------------------------------------------
// Markdown 나누기·합치기
// ---------------------------------------------------------------------------

/// 문서 조각: 머리말(Properties), 첫 섹션 앞 내용, `##` 섹션들.
#[derive(Debug, Clone, PartialEq)]
pub struct DocParts {
    /// `---` 줄까지 포함한 머리말 원문. 없으면 빈 문자열.
    pub fm_raw: String,
    /// 머리말 안쪽 (구분선 제외)
    pub fm_inner: Option<String>,
    /// 첫 `##` 앞 원문 (# 제목 포함)
    pub pre_raw: String,
    /// 첫 줄의 `# 제목`
    pub h1: Option<String>,
    /// `# 제목` 을 뺀 첫 섹션 앞 내용
    pub pre: String,
    /// (제목, 원문(제목 줄 포함), 내용)
    pub sections: Vec<(String, String, String)>,
}

fn fence_marker(line: &str) -> Option<(char, usize)> {
    let t = line.trim_start_matches(' ');
    if line.len() - t.len() > 3 {
        return None;
    }
    let c = t.chars().next()?;
    if c != '`' && c != '~' {
        return None;
    }
    let n = t.chars().take_while(|x| *x == c).count();
    (n >= 3).then_some((c, n))
}

/// 문서를 머리말·첫 섹션 앞·`##` 섹션으로 나눈다. 코드 블록 안의 `##` 줄은 제목으로 보지 않는다.
pub fn split_doc(text: &str) -> DocParts {
    let text = text.replace("\r\n", "\n");
    let (fm_raw, fm_inner, rest) = split_frontmatter(&text);
    let mut pre_raw = String::new();
    let mut sections: Vec<(String, String, String)> = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    for line in rest.split_inclusive('\n') {
        if let Some((c, n)) = fence_marker(line) {
            match fence {
                None => fence = Some((c, n)),
                Some((fc, fnn)) if fc == c && n >= fnn && line.trim().chars().all(|x| x == c) => fence = None,
                _ => {}
            }
        } else if fence.is_none() && line.starts_with("## ") {
            sections.push((line[3..].trim().to_string(), line.to_string(), String::new()));
            continue;
        }
        match sections.last_mut() {
            Some(s) => {
                s.1.push_str(line);
                s.2.push_str(line);
            }
            None => pre_raw.push_str(line),
        }
    }
    let (h1, pre) = {
        let t = pre_raw.trim_start_matches('\n');
        match t.split_once('\n').map(|(a, b)| (a, b)).unwrap_or((t, "")) {
            (first, after) if first.starts_with("# ") => (Some(first[2..].trim().to_string()), norm(after)),
            _ => (None, norm(&pre_raw)),
        }
    };
    let sections = sections.into_iter().map(|(h, raw, body)| (h, raw, norm(&body))).collect();
    DocParts { fm_raw, fm_inner, pre_raw, h1, pre, sections }
}

fn split_frontmatter(text: &str) -> (String, Option<String>, String) {
    if let Some(after) = text.strip_prefix("---\n") {
        let mut pos = 0;
        for line in after.split_inclusive('\n') {
            if matches!(line.trim_end(), "---" | "...") {
                let end = 4 + pos + line.len();
                return (text[..end].to_string(), Some(after[..pos].to_string()), text[end..].to_string());
            }
            pos += line.len();
        }
    }
    (String::new(), None, text.to_string())
}

/// 머리말의 최상위 항목 (키, 원문 줄들). 주석처럼 키가 없는 줄은 키 None.
fn fm_blocks(inner: &str) -> Vec<(Option<String>, String)> {
    let mut out: Vec<(Option<String>, String)> = Vec::new();
    for line in inner.split_inclusive('\n') {
        let top = !line.starts_with([' ', '\t', '-']) && !line.starts_with('#');
        let key = if top { line.split_once(':').map(|(k, _)| k.trim().to_string()).filter(|k| !k.is_empty()) } else { None };
        match (key, out.last_mut()) {
            (Some(k), _) => out.push((Some(k), line.to_string())),
            (None, Some(last)) if !top => last.1.push_str(line),
            (None, _) => out.push((None, line.to_string())),
        }
    }
    out
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        s[1..s.len() - 1].replace("\\\"", "\"").replace("\\\\", "\\")
    } else if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        s[1..s.len() - 1].replace("''", "'")
    } else {
        s.to_string()
    }
}

/// 머리말 항목의 값 (목록은 쉼표로 이어서).
fn fm_value(raw: &str) -> String {
    let mut lines = raw.lines();
    let first = lines.next().unwrap_or("");
    let rest = first.split_once(':').map(|(_, v)| v.trim()).unwrap_or("");
    if rest.is_empty() {
        let items: Vec<String> = lines
            .filter_map(|l| l.trim().strip_prefix('-').map(|v| unquote(v)))
            .filter(|v| !v.is_empty())
            .collect();
        return items.join(", ");
    }
    if rest.starts_with('[') && rest.ends_with(']') {
        return rest[1..rest.len() - 1].split(',').map(unquote).filter(|v| !v.is_empty()).collect::<Vec<_>>().join(", ");
    }
    unquote(rest)
}

fn fm_render(key: &str, value: &str) -> String {
    match key {
        "tags" => {
            let mut s = String::from("tags:\n");
            for t in parse_tags(value) {
                s.push_str(&format!("  - {}\n", yq(&t)));
            }
            s
        }
        "created" | "updated" | "date" | "work_date" => format!("{key}: {}\n", value.trim()),
        _ => format!("{key}: {}\n", yq(value.trim())),
    }
}

/// 머리말에서 `updates` 의 키만 바꾼다. 값이 같으면 원문 그대로, 비우면 항목을 지운다. 다른 키는 건드리지 않는다.
fn apply_fm(inner: &str, updates: &[(String, String)]) -> String {
    let mut blocks = fm_blocks(inner);
    if !inner.is_empty() && !inner.ends_with('\n') {
        if let Some(b) = blocks.last_mut() {
            b.1.push('\n');
        }
    }
    for (k, v) in updates {
        let want = if k == "tags" { parse_tags(v).join(", ") } else { v.trim().to_string() };
        match blocks.iter().position(|(bk, _)| bk.as_deref() == Some(k.as_str())) {
            Some(i) if fm_value(&blocks[i].1) == want => {}
            Some(i) if want.is_empty() => {
                blocks.remove(i);
            }
            Some(i) => blocks[i].1 = fm_render(k, &want),
            None if want.is_empty() => {}
            None => blocks.push((Some(k.clone()), fm_render(k, &want))),
        }
    }
    blocks.into_iter().map(|(_, r)| r).collect()
}

fn fm_get(parts: &DocParts, key: &str) -> String {
    parts
        .fm_inner
        .as_deref()
        .map(|i| fm_blocks(i).into_iter().find(|(k, _)| k.as_deref() == Some(key)).map(|(_, r)| fm_value(&r)).unwrap_or_default())
        .unwrap_or_default()
}

/// 새 문서: 머리말(제목·분류·속성·작성일·수정일·태그) + `# 제목` + 7개 섹션.
pub fn build_new_doc(title: &str, category: &str, props: &[(String, String)], tags: &str, date: &str, sections: &[String]) -> String {
    let mut updates = vec![("title".to_string(), title.to_string()), ("category".to_string(), category.to_string())];
    updates.extend(props.iter().cloned());
    updates.push(("created".into(), date.into()));
    updates.push(("updated".into(), date.into()));
    updates.push(("tags".into(), tags.into()));
    let mut md = format!("---\n{}---\n# {title}\n", apply_fm("", &updates));
    for (i, _) in SECTIONS.iter().enumerate() {
        let body = norm(sections.get(i).map(String::as_str).unwrap_or(""));
        md.push_str(&format!("\n## {}\n\n", section_heading(i)));
        if !body.is_empty() {
            md.push_str(&body);
            md.push('\n');
        }
    }
    md
}

/// 새 작업 문서: 머리말 + `# 작업명` + 사전 작업·작업 내용·확인 및 점검 체크리스트 + 특이 사항.
pub fn build_new_work_doc(title: &str, props: &[(String, String)], tags: &str, date: &str, sections: &[String]) -> String {
    let mut updates = vec![("title".to_string(), title.to_string())];
    updates.extend(props.iter().cloned());
    updates.push(("created".into(), date.into()));
    updates.push(("updated".into(), date.into()));
    updates.push(("tags".into(), tags.into()));
    let mut md = format!("---\n{}---\n# {title}\n", apply_fm("", &updates));
    let prop = |k: &str| props.iter().find(|(pk, _)| pk == k).map(|(_, v)| v.clone()).unwrap_or_default();
    let (plan_check, log_check) = work_formats(&prop);
    for (i, (name, ..)) in WORK_SECTIONS.iter().enumerate() {
        let raw = sections.get(i).map(String::as_str).unwrap_or("");
        let body = if work_section_checks(Some(i), plan_check, log_check) { to_checklist(raw) } else { norm(raw) };
        md.push_str(&format!("\n## {name}\n\n"));
        if !body.is_empty() {
            md.push_str(&body);
            md.push('\n');
        }
    }
    md
}

/// 작업 문서 파일 이름: `고객사_프로젝트_작업명_작업일` (빈 값은 건너뜀)
pub fn work_file_name(date: &str, customer: &str, project: &str, title: &str) -> String {
    let parts: Vec<String> =
        [customer, project, title, date].iter().map(|p| safe_file_name(p)).filter(|p| !p.is_empty()).collect();
    safe_file_name(&parts.join("_"))
}

/// 고치기 화면에서 받은 값.
#[derive(Debug, Default, Clone)]
pub struct EditInput {
    pub meta: Vec<(String, String)>,
    pub pre: String,
    /// 원래 섹션 순서대로의 내용
    pub sections: Vec<String>,
    /// 양식에 있는데 문서에 없던 섹션 (제목, 내용). 내용이 있을 때만 붙인다.
    pub added: Vec<(String, String)>,
}

/// 원래 문서에 고친 값을 반영한다. 고치지 않은 부분은 원문 그대로. 바뀐 게 없으면 None.
pub fn apply_edit(original: &str, input: &EditInput, today: &str) -> Option<String> {
    let parts = split_doc(original);
    let old_title = {
        let t = fm_get(&parts, "title");
        if t.is_empty() { parts.h1.clone().unwrap_or_default() } else { t }
    };
    let new_title = input.meta.iter().find(|(k, _)| k == "title").map(|(_, v)| v.trim().to_string()).unwrap_or(old_title.clone());
    let mut changed = false;

    // 첫 섹션 앞 (# 제목 포함)
    let h1_change = parts.h1.as_deref().is_some_and(|h| h == old_title && new_title != old_title && !new_title.is_empty());
    let mut body = if norm(&input.pre) == parts.pre && !h1_change {
        parts.pre_raw.clone()
    } else {
        changed = true;
        let mut s = String::new();
        if let Some(h) = &parts.h1 {
            s.push_str(&format!("# {}\n\n", if h1_change { &new_title } else { h }));
        }
        let p = norm(&input.pre);
        if !p.is_empty() {
            s.push_str(&p);
            s.push_str("\n\n");
        }
        s
    };
    for (i, (h, raw, content)) in parts.sections.iter().enumerate() {
        let new = input.sections.get(i).map(|s| norm(s)).unwrap_or_else(|| content.clone());
        if new == *content {
            body.push_str(raw);
        } else {
            changed = true;
            body.push_str(&format!("## {h}\n\n"));
            if !new.is_empty() {
                body.push_str(&new);
                body.push_str("\n\n");
            }
        }
    }
    for (h, c) in &input.added {
        let c = norm(c);
        if c.is_empty() {
            continue;
        }
        changed = true;
        if !body.is_empty() && !body.ends_with("\n\n") {
            body.push_str(if body.ends_with('\n') { "\n" } else { "\n\n" });
        }
        body.push_str(&format!("## {h}\n\n{c}\n\n"));
    }
    if changed {
        body = format!("{}\n", body.trim_end());
    }

    let inner = parts.fm_inner.clone().unwrap_or_default();
    // 머리말에 title 이 없고 # 제목 에서 가져온 제목을 그대로 두었으면 머리말에 넣지 않는다
    let meta: Vec<(String, String)> = input
        .meta
        .iter()
        .filter(|(k, v)| !(k == "title" && fm_get(&parts, "title").is_empty() && v.trim() == old_title))
        .cloned()
        .collect();
    let mut new_inner = apply_fm(&inner, &meta);
    let fm_changed = new_inner != inner && !(parts.fm_inner.is_none() && new_inner.is_empty());
    if !changed && !fm_changed {
        return None;
    }
    new_inner = apply_fm(&new_inner, &[("updated".into(), today.into())]);
    let fm = if parts.fm_inner.is_some() && new_inner == inner { parts.fm_raw.clone() } else { format!("---\n{new_inner}---\n") };
    Some(format!("{fm}{body}"))
}

// ---------------------------------------------------------------------------
// AI 정리
// ---------------------------------------------------------------------------

/// 양식 안에서만 쓰는 값 (저장 단계, 정리본)
const STEP: &str = "_step";
const POLISHED: &str = "_polished";

/// 저장한 뒤 수정 화면에 머문다 (페이지 이동 없이 이어서 작성).
fn stay_button() -> FormField {
    FormField::new("stay", "저장 후 계속 작성", FieldKind::Submit("1".into())).help("저장 중…")
}

fn wants_stay(form: &Params) -> bool {
    form.get("stay").is_some_and(|v| v == "1")
}

/// 한국 시각 HH:MM
fn hhmm() -> String {
    let s = (unix_now() + 9 * 3600).rem_euclid(86_400);
    format!("{:02}:{:02}", s / 3600, s % 3600 / 60)
}

/// 저장 후 계속 작성: 같은 문서의 수정 화면으로, 저장 시각을 붙여 보낸다.
fn stay_url(uid: &str, raw: bool) -> String {
    format!("{}&saved={}", edit_url(uid, raw), url_encode(&hhmm()))
}

fn ai_button() -> FormField {
    FormField::new(STEP, "AI 정리 요청", FieldKind::Submit("ai".into())).help("AI 정리 중… (최대 2분)")
}

/// 문서에서 AI가 바꾸면 안 되는 부분: 코드 블록, `인라인 코드`, # / ## 제목, [[링크]].
pub fn protected_parts(md: &str) -> Vec<String> {
    let (_, _, body) = split_frontmatter(&md.replace("\r\n", "\n"));
    let mut out = Vec::new();
    let mut block: Option<(char, usize, String)> = None;
    for line in body.split_inclusive('\n') {
        if let Some((c, n, buf)) = block.as_mut() {
            buf.push_str(line);
            if fence_marker(line).is_some_and(|(fc, fnn)| fc == *c && fnn >= *n) && line.trim().chars().all(|x| x == *c) {
                out.push(buf.trim_end().to_string());
                block = None;
            }
            continue;
        }
        if let Some((c, n)) = fence_marker(line) {
            block = Some((c, n, line.to_string()));
            continue;
        }
        let t = line.trim_end();
        if t.starts_with("# ") || t.starts_with("## ") {
            out.push(t.to_string());
        }
        let mut rest = t;
        while let Some(i) = rest.find('`') {
            let after = &rest[i + 1..];
            match after.find('`') {
                Some(j) if j > 0 => {
                    out.push(format!("`{}`", &after[..j]));
                    rest = &after[j + 1..];
                }
                _ => break,
            }
        }
        let mut rest = t;
        while let Some(i) = rest.find("[[") {
            match rest[i..].find("]]") {
                Some(j) => {
                    out.push(rest[i..i + j + 2].to_string());
                    rest = &rest[i + j + 2..];
                }
                None => break,
            }
        }
    }
    if let Some((_, _, buf)) = block {
        out.push(buf.trim_end().to_string());
    }
    out
}

/// 원문에 있던 보호 대상 중 정리본에서 사라지거나 바뀐 것.
pub fn changed_protected(original: &str, polished: &str) -> Vec<String> {
    let mut have = protected_parts(polished);
    let mut missing = Vec::new();
    for p in protected_parts(original) {
        match have.iter().position(|h| *h == p) {
            Some(i) => {
                have.remove(i);
            }
            None => missing.push(p),
        }
    }
    missing
}

/// 머리말은 그대로 두고 본문만 AI에 보내 다듬는다.
pub fn polish_doc(polisher: &dyn TextPolisher, md: &str) -> Result<String, String> {
    let md = md.replace("\r\n", "\n");
    let (fm, _, body) = split_frontmatter(&md);
    if body.trim().is_empty() {
        return Err("정리할 본문이 없습니다.".into());
    }
    let mut out = polisher.polish(&body)?.replace("\r\n", "\n");
    // 답 전체를 ```markdown 으로 감싸 온 경우 벗긴다
    let t = out.trim();
    if t.starts_with("```") && t.ends_with("```") && t.lines().count() >= 2 {
        let inner = t.lines().skip(1).collect::<Vec<_>>();
        out = inner[..inner.len() - 1].join("\n");
    }
    let out = out.trim();
    if out.is_empty() {
        return Err("AI가 빈 결과를 돌려주었습니다.".into());
    }
    Ok(format!("{fm}{out}\n"))
}

/// 줄 단위 비교 (diff 형식). 같은 줄은 앞에 공백, 지운 줄은 -, 더한 줄은 +.
pub fn line_diff(a: &str, b: &str) -> String {
    let a: Vec<&str> = a.lines().collect();
    let b: Vec<&str> = b.lines().collect();
    if a.len() * b.len() > 4_000_000 {
        return format!("(문서가 길어 줄별 비교를 생략합니다: 원문 {}줄, 정리본 {}줄)", a.len(), b.len());
    }
    let mut lcs = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i][j] = if a[i] == b[j] { lcs[i + 1][j + 1] + 1 } else { lcs[i + 1][j].max(lcs[i][j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            out.push(format!("  {}", a[i]));
            i += 1;
            j += 1;
        } else if i < a.len() && (j == b.len() || lcs[i + 1][j] >= lcs[i][j + 1]) {
            out.push(format!("- {}", a[i]));
            i += 1;
        } else {
            out.push(format!("+ {}", b[j]));
            j += 1;
        }
    }
    out.join("\n")
}

fn fenced(lang: &str, text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}{lang}\n{text}\n{fence}")
}

/// 정리 결과 확인 화면: 변경 내용, 정리본 미리보기, 저장 방법 선택.
fn preview_page(title: &str, action: &str, form: &Params, original: &str, polished: &str, cancel: String) -> PageView {
    let mut blocks = vec![notice("ok", "AI가 문장을 정리하였습니다. 변경 내용을 확인하신 후 저장 방법을 선택하십시오.")];
    let missing = changed_protected(original, polished);
    if !missing.is_empty() {
        let list = missing.iter().take(5).map(|m| m.lines().next().unwrap_or("").to_string()).collect::<Vec<_>>().join(" / ");
        blocks.push(notice(
            "warning",
            format!("명령어·코드·제목·링크 중 {}건이 원문과 다릅니다 (예시: {list}). 정리본을 저장하기 전에 반드시 확인하십시오.", missing.len()),
        ));
    }
    if original == polished {
        blocks.push(notice("ok", "정리본이 원문과 같습니다."));
    }
    let mut fields: Vec<FormField> = form
        .iter()
        .filter(|(k, _)| k.as_str() != STEP && k.as_str() != POLISHED)
        .map(|(k, v)| FormField::new(k, "", FieldKind::Hidden).value(v))
        .collect();
    fields.push(FormField::new(POLISHED, "", FieldKind::Hidden).value(polished));
    fields.push(FormField::new(STEP, "정리본으로 저장", FieldKind::Submit("save_ai".into())));
    fields.push(FormField::new(STEP, "다시 편집", FieldKind::Submit("edit".into())));
    blocks.push(Block::Form(Form { action: action.into(), fields, submit: "원문으로 저장".into(), cancel: Some(cancel) }));
    blocks.push(Block::Heading("변경 내용 (- 원문, + 정리본)".into()));
    blocks.push(Block::Markdown(fenced("diff", &line_diff(original, polished))));
    blocks.push(Block::Heading("정리본 미리보기".into()));
    blocks.push(Block::Markdown(split_frontmatter(polished).2));
    PageView { title: format!("AI 정리 결과: {title}"), blocks }
}

fn no_polisher_notice() -> Block {
    notice("warning", "AI 정리를 사용하려면 설정 → 'AI 정리'에서 OpenAI API 키를 먼저 입력하십시오.")
}

// ---------------------------------------------------------------------------

struct DocNew;

impl DocNew {
    fn form(&self, ctx: &ActionCtx, src: &WritableSource, v: &Params) -> Result<Form, QueryError> {
        let get = |k: &str| v.get(k).cloned().unwrap_or_default();
        // '_템플릿/'·'_첨부/' 같은 '_' 로 시작하는 폴더와 할 일 폴더는 문서 저장 위치로 권하지 않는다
        let folders: Vec<String> = ctx
            .writer
            .folders(&src.id)
            .map_err(err)?
            .into_iter()
            .filter(|f| !f.split('/').any(|c| c.starts_with('_')) && f != "할 일" && !f.starts_with("할 일/"))
            .collect();
        let mut fields = meta_fields(ctx, src, &get, Some(folders));
        for (i, _) in SECTIONS.iter().enumerate() {
            let name = format!("sec_{}", i + 1);
            fields.push(group(&section_heading(i), i == 0));
            fields.push(section_field(&name, Some(&SECTIONS[i]), get(&name)));
        }
        fields.push(ai_button());
        Ok(Form { action: "/a/doc-new".into(), fields, submit: "바로 저장".into(), cancel: Some("/p/docs".into()) })
    }

    fn page(&self, ctx: &ActionCtx, v: &Params, msg: Option<Block>) -> Result<PageView, QueryError> {
        let Some(src) = doc_source(ctx.writer) else {
            return Ok(PageView {
                title: "기술 문서 작성".into(),
                blocks: vec![notice("critical", "설정에 Obsidian 원본이 없어 문서를 작성할 수 없습니다.")],
            });
        };
        let mut blocks: Vec<Block> = msg.into_iter().collect();
        blocks.push(Block::Form(self.form(ctx, &src, v)?));
        Ok(PageView { title: "기술 문서 작성".into(), blocks })
    }
}

impl ActionProvider for DocNew {
    fn render(&self, ctx: &ActionCtx, params: &Params) -> Result<PageView, QueryError> {
        self.page(ctx, params, None)
    }

    fn submit(&self, ctx: &ActionCtx, form: &Params) -> Result<ActionResult, QueryError> {
        let Some(src) = doc_source(ctx.writer) else {
            return Ok(ActionResult::Page(self.page(ctx, form, None)?));
        };
        let get = |k: &str| form.get(k).cloned().unwrap_or_default();
        let title = get("title").trim().to_string();
        let name = safe_file_name(&title);
        if name.is_empty() {
            return Ok(ActionResult::Page(self.page(ctx, form, Some(notice("critical", "제목을 입력하십시오.")))?));
        }
        let folder = clean_folder(&get("folder"));
        let rel = if folder.is_empty() { format!("{name}.md") } else { format!("{folder}/{name}.md") };
        let mut props: Vec<(String, String)> = properties(&src).into_iter().map(|(k, _)| (k.clone(), get(&format!("prop_{k}")))).collect();
        let status = get("prop_status");
        props.insert(0, ("status".into(), if status.trim().is_empty() { DOC_STATUSES[0].into() } else { status }));
        let mut sections: Vec<String> = (1..=SECTIONS.len()).map(|i| get(&format!("sec_{i}"))).collect();
        // 예전 양식(본문 한 칸)으로 온 값은 개요 대신 본문 전체로 쓴다
        let legacy = form.get("body").filter(|b| !b.trim().is_empty() && sections.iter().all(|s| s.trim().is_empty()));
        let step = form.get(STEP).map(String::as_str).unwrap_or("");
        if step == "edit" {
            return Ok(ActionResult::Page(self.page(ctx, form, None)?));
        }
        let md = match legacy {
            Some(b) => {
                let head = build_new_doc(&title, &get("category"), &props, &get("tags"), &today(), &[]);
                let fm_end = split_frontmatter(&head).0;
                sections.clear();
                format!("{fm_end}# {title}\n\n{}\n", norm(b))
            }
            None => build_new_doc(&title, &get("category"), &props, &get("tags"), &today(), &sections),
        };
        let md = match step {
            "ai" => {
                let Some(p) = ctx.polisher else {
                    return Ok(ActionResult::Page(self.page(ctx, form, Some(no_polisher_notice()))?));
                };
                return Ok(ActionResult::Page(match polish_doc(p, &md) {
                    Ok(polished) => preview_page(&title, "/a/doc-new", form, &md, &polished, "/p/docs".into()),
                    Err(e) => self.page(ctx, form, Some(notice("critical", format!("AI 정리에 실패하였습니다: {e}"))))?,
                }));
            }
            "save_ai" => form.get(POLISHED).map(|p| p.replace("\r\n", "\n")).filter(|p| !p.trim().is_empty()).unwrap_or(md),
            _ => md,
        };
        match ctx.writer.write(&src.id, &rel, md.as_bytes(), None) {
            Ok(_) => Ok(ActionResult::Saved { redirect: format!("/p/doc?uid={}", url_encode(&format!("doc:{rel}"))) }),
            Err(WriteError::AlreadyExists(_)) => Ok(ActionResult::Page(self.page(
                ctx,
                form,
                Some(notice("warning", format!("'{rel}' 파일이 이미 존재합니다. 제목 또는 폴더를 변경하십시오."))),
            )?)),
            Err(e) => Ok(ActionResult::Page(self.page(ctx, form, Some(notice("critical", format!("저장하지 못하였습니다: {e}"))))?)),
        }
    }
}

// ---------------------------------------------------------------------------

struct WorkNew;

fn work_folder(src: &WritableSource) -> String {
    clean_folder(src.options.get("work_folder").map(String::as_str).unwrap_or(DEFAULT_WORK_FOLDER))
}

impl WorkNew {
    fn page(&self, ctx: &ActionCtx, v: &Params, msg: Option<Block>) -> Result<PageView, QueryError> {
        let Some(src) = doc_source(ctx.writer) else {
            return Ok(PageView {
                title: "작업 문서 작성".into(),
                blocks: vec![notice("critical", "설정에 Obsidian 원본이 없어 문서를 작성할 수 없습니다.")],
            });
        };
        let mut v = v.clone();
        v.entry("prop_work_date".into()).or_insert_with(today);
        let get = |k: &str| v.get(k).cloned().unwrap_or_default();
        let mut fields = work_meta_fields(ctx, &get, true);
        for (i, sec) in WORK_SECTIONS.iter().enumerate() {
            let name = format!("sec_{}", i + 1);
            if i == 0 {
                fields.extend(plan_group(&get));
            }
            if i < WORK_CHECKLISTS {
                fields.push(sub_group(sec.0, true));
            } else {
                fields.push(group(sec.0, i == WORK_LOG));
            }
            if i == WORK_LOG {
                fields.push(log_select(&get));
            }
            fields.push(section_field(&name, Some(sec), get(&name)));
        }
        fields.push(stay_button());
        fields.push(ai_button());
        let mut blocks: Vec<Block> = msg.into_iter().collect();
        blocks.push(Block::Text(format!("'{}/' 폴더에 '고객사_프로젝트_작업명_작업일.md' 이름으로 저장됩니다. 비어 있는 항목은 빠집니다.", work_folder(&src))));
        blocks.push(Block::Form(Form { action: "/a/work-new".into(), fields, submit: "바로 저장".into(), cancel: Some("/p/workdocs".into()) }));
        Ok(PageView { title: "작업 문서 작성".into(), blocks })
    }
}

impl ActionProvider for WorkNew {
    fn render(&self, ctx: &ActionCtx, params: &Params) -> Result<PageView, QueryError> {
        self.page(ctx, params, None)
    }

    fn submit(&self, ctx: &ActionCtx, form: &Params) -> Result<ActionResult, QueryError> {
        let Some(src) = doc_source(ctx.writer) else {
            return Ok(ActionResult::Page(self.page(ctx, form, None)?));
        };
        let get = |k: &str| form.get(k).cloned().unwrap_or_default();
        let title = get("title").trim().to_string();
        let step = form.get(STEP).map(String::as_str).unwrap_or("");
        if step == "edit" {
            return Ok(ActionResult::Page(self.page(ctx, form, None)?));
        }
        let name = work_file_name(get("prop_work_date").trim(), get("prop_customer").trim(), get("prop_project").trim(), &title);
        if safe_file_name(&title).is_empty() {
            return Ok(ActionResult::Page(self.page(ctx, form, Some(notice("critical", "작업명을 입력하십시오.")))?));
        }
        let folder = work_folder(&src);
        let rel = if folder.is_empty() { format!("{name}.md") } else { format!("{folder}/{name}.md") };
        let props: Vec<(String, String)> = WORK_PROPS.iter().map(|k| (k.to_string(), get(&format!("prop_{k}")))).collect();
        let sections: Vec<String> = (1..=WORK_SECTIONS.len()).map(|i| get(&format!("sec_{i}"))).collect();
        let md = build_new_work_doc(&title, &props, &get("tags"), &today(), &sections);
        let md = match step {
            "ai" => {
                let Some(p) = ctx.polisher else {
                    return Ok(ActionResult::Page(self.page(ctx, form, Some(no_polisher_notice()))?));
                };
                return Ok(ActionResult::Page(match polish_doc(p, &md) {
                    Ok(polished) => preview_page(&title, "/a/work-new", form, &md, &polished, "/p/workdocs".into()),
                    Err(e) => self.page(ctx, form, Some(notice("critical", format!("AI 정리에 실패하였습니다: {e}"))))?,
                }));
            }
            "save_ai" => form.get(POLISHED).map(|p| p.replace("\r\n", "\n")).filter(|p| !p.trim().is_empty()).unwrap_or(md),
            _ => md,
        };
        // 같은 이름의 파일이 있으면 " (2)", " (3)" … 을 붙여 새 파일로 저장한다
        let mut rel = rel;
        let mut n = 1;
        let res = loop {
            match ctx.writer.write(&src.id, &rel, md.as_bytes(), None) {
                Err(WriteError::AlreadyExists(_)) if n < 50 => {
                    n += 1;
                    rel = if folder.is_empty() { format!("{name} ({n}).md") } else { format!("{folder}/{name} ({n}).md") };
                }
                r => break r,
            }
        };
        match res {
            Ok(_) if wants_stay(form) => Ok(ActionResult::Saved { redirect: stay_url(&format!("doc:{rel}"), false) }),
            Ok(_) => Ok(ActionResult::Saved { redirect: format!("/p/doc?uid={}", url_encode(&format!("doc:{rel}"))) }),
            Err(WriteError::AlreadyExists(_)) => Ok(ActionResult::Page(self.page(
                ctx,
                form,
                Some(notice("warning", format!("'{rel}' 파일이 이미 존재합니다. 작업명 또는 작업일을 변경하십시오."))),
            )?)),
            Err(e) => Ok(ActionResult::Page(self.page(ctx, form, Some(notice("critical", format!("저장하지 못하였습니다: {e}"))))?)),
        }
    }
}

/// 문서 보기에서 체크 항목을 누르면 원본의 그 줄만 `[ ]` ↔ `[x]` 로 바꾼다 (백업·충돌 확인은 코어).
struct DocCheck;

/// 본문에서 `index` 번째(0부터) 체크 항목 줄의 표시를 바꾼다. 머리말과 코드 블록 안은 세지 않는다.
pub fn set_task(text: &str, index: usize, done: bool) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut n = 0;
    let mut fence: Option<(char, usize)> = None;
    let mut in_fm = text.starts_with("---\n") || text.starts_with("---\r\n");
    let mut first = true;
    let mut hit = false;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        if in_fm {
            if !first && bare == "---" {
                in_fm = false;
            }
            first = false;
            out.push_str(line);
            continue;
        }
        first = false;
        if let Some((c, k)) = fence {
            if fence_marker(bare).is_some_and(|(c2, k2)| c2 == c && k2 >= k) {
                fence = None;
            }
            out.push_str(line);
            continue;
        }
        if let Some(f) = fence_marker(bare) {
            fence = Some(f);
            out.push_str(line);
            continue;
        }
        if let Some(pos) = task_mark_pos(bare) {
            if n == index {
                let mut l = line.to_string();
                l.replace_range(pos..pos + 1, if done { "x" } else { " " });
                out.push_str(&l);
                hit = true;
            } else {
                out.push_str(line);
            }
            n += 1;
            continue;
        }
        out.push_str(line);
    }
    hit.then_some(out)
}

/// 체크 항목 줄이면 `[` 다음 글자(표시)의 바이트 위치.
fn task_mark_pos(line: &str) -> Option<usize> {
    let indent = line.len() - line.trim_start().len();
    let t = &line[indent..];
    let after = if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") {
        2
    } else {
        let d = t.chars().take_while(char::is_ascii_digit).count();
        if d > 0 && (t[d..].starts_with(". ") || t[d..].starts_with(") ")) { d + 2 } else { return None }
    };
    let rest = &t[after..];
    let sp = rest.len() - rest.trim_start_matches(' ').len();
    let r = &rest[sp..];
    let b = r.as_bytes();
    if b.len() >= 3 && b[0] == b'[' && b[2] == b']' && matches!(b[1], b' ' | b'x' | b'X') {
        Some(indent + after + sp + 1)
    } else {
        None
    }
}

impl ActionProvider for DocCheck {
    fn render(&self, _ctx: &ActionCtx, _params: &Params) -> Result<PageView, QueryError> {
        Ok(PageView { title: "체크 항목".into(), blocks: vec![notice("warning", "문서 화면에서 체크 항목을 누르십시오.")] })
    }

    fn submit(&self, ctx: &ActionCtx, form: &Params) -> Result<ActionResult, QueryError> {
        let uid = form.get("uid").cloned().unwrap_or_default();
        let back = format!("/p/doc?uid={}", url_encode(&uid));
        let fail = |m: &str| Ok(ActionResult::Saved { redirect: format!("{back}&msg={}", url_encode(m)) });
        let Some(rec) = locate(ctx, &uid)? else { return fail("문서를 찾을 수 없습니다.") };
        let Ok(index) = form.get("i").map(String::as_str).unwrap_or("").parse::<usize>() else { return fail("잘못된 요청입니다.") };
        let done = form.get("done").is_some_and(|v| v == "1");
        let (data, version) = ctx.writer.read(&rec.source.source_id, &rec.source.path).map_err(err)?;
        let text = String::from_utf8_lossy(&data).to_string();
        let Some(new) = set_task(&text, index, done) else {
            return fail("체크 항목을 찾지 못하였습니다. 화면을 새로고침한 후 다시 시도하십시오.");
        };
        if new == text {
            return Ok(ActionResult::Saved { redirect: back });
        }
        match ctx.writer.write(&rec.source.source_id, &rec.source.path, new.as_bytes(), Some(&version)) {
            Ok(_) => Ok(ActionResult::Saved { redirect: back }),
            Err(e) => fail(&format!("저장하지 못하였습니다: {e}")),
        }
    }
}

struct DocEdit;

fn edit_url(uid: &str, raw: bool) -> String {
    format!("/a/doc-edit?uid={}{}", url_encode(uid), if raw { "&raw=1" } else { "" })
}

impl DocEdit {
    /// 파일 전체를 한 칸에서 고치는 화면.
    fn raw_page(&self, title: &str, uid: &str, version: &FileVersion, content: &str, mut pre: Vec<Block>, post: Vec<Block>) -> PageView {
        pre.push(Block::Form(Form {
            action: "/a/doc-edit".into(),
            fields: vec![
                FormField::new("uid", "", FieldKind::Hidden).value(uid),
                FormField::new("version", "", FieldKind::Hidden).value(&version.0),
                FormField::new("content", "문서 전체 (속성 포함)", FieldKind::Code(28))
                    .value(content)
                    .help("저장 시 수정 전 내용은 Mac mini에 백업됩니다."),
                stay_button(),
                ai_button(),
            ],
            submit: "저장".into(),
            cancel: Some(format!("/p/doc?uid={}", url_encode(uid))),
        }));
        pre.extend(post);
        pre.push(Block::Actions(vec![("섹션별로 수정".into(), edit_url(uid, false))]));
        PageView { title: format!("문서 수정: {title}"), blocks: pre }
    }

    /// `##` 섹션을 토글로 나눈 화면.
    #[allow(clippy::too_many_arguments)]
    fn section_page(
        &self,
        ctx: &ActionCtx,
        work: bool,
        title: &str,
        uid: &str,
        version: &FileVersion,
        text: &str,
        over: Option<&Params>,
        msg: Option<Block>,
    ) -> Result<PageView, QueryError> {
        let src = doc_source(ctx.writer).ok_or_else(|| QueryError("Obsidian 원본이 없습니다".into()))?;
        let parts = split_doc(text);
        let mut meta: BTreeMap<String, String> = BTreeMap::new();
        meta.insert("title".into(), {
            let t = fm_get(&parts, "title");
            if t.is_empty() { parts.h1.clone().unwrap_or_else(|| title.to_string()) } else { t }
        });
        meta.insert("tags".into(), fm_get(&parts, "tags"));
        if work {
            for k in WORK_PROPS {
                meta.insert(format!("prop_{k}"), fm_get(&parts, k));
            }
        } else {
            meta.insert("category".into(), fm_get(&parts, "category"));
            meta.insert("prop_status".into(), fm_get(&parts, "status"));
            for (k, _) in properties(&src) {
                meta.insert(format!("prop_{k}"), fm_get(&parts, &k));
            }
        }
        let pick = |k: &str, orig: String| over.and_then(|o| o.get(k).cloned()).unwrap_or(orig);
        let get = |k: &str| pick(k, meta.get(k).cloned().unwrap_or_default());
        let mut fields = vec![
            FormField::new("uid", "", FieldKind::Hidden).value(uid),
            FormField::new("version", "", FieldKind::Hidden).value(&version.0),
            FormField::new("n", "", FieldKind::Hidden).value(parts.sections.len().to_string()),
            FormField::new("work", "", FieldKind::Hidden).value(if work { "1" } else { "" }),
        ];
        let tpl = tpl_sections(work);
        if work {
            fields.extend(work_meta_fields(ctx, &get, false));
        } else {
            fields.extend(meta_fields(ctx, &src, &get, None));
            // 상태가 없는 예전 문서: '완료'로 보여 주되, 바꾸지 않으면 파일에 쓰지 않는다
            if fm_get(&parts, "status").is_empty() {
                fields.push(FormField::new("status_missing", "", FieldKind::Hidden).value("1"));
            }
        }
        let find = |h: &str| {
            if work {
                return work_section_index(h).map(|i| &tpl[i]);
            }
            let b = bare_heading(h);
            tpl.iter().find(|(name, ..)| b == *name)
        };
        let mut plan_shown = false;
        // 지금 열려 있는 큰 묶음이 작업 계획서인가 (그렇다면 계획서 섹션은 그 안에 넣는다)
        let mut in_plan = false;
        for (i, (h, _, content)) in parts.sections.iter().enumerate() {
            let idx = if work { work_section_index(h) } else { None };
            let plan_sec = idx.is_some_and(|x| x < WORK_CHECKLISTS);
            if plan_sec && !plan_shown {
                fields.extend(plan_group(&get));
                plan_shown = true;
                in_plan = true;
            }
            let open = i == 0 || (work && (is_checklist_heading(h) || idx == Some(WORK_LOG)));
            if plan_sec && in_plan {
                fields.push(sub_group(h, open));
            } else {
                fields.push(group(h, open));
                in_plan = false;
            }
            if idx == Some(WORK_LOG) {
                fields.push(log_select(&get));
            }
            fields.push(section_field(&format!("s_{i}"), find(h), pick(&format!("s_{i}"), content.clone())));
        }
        let mut added = 0;
        for (t, sec) in tpl.iter().enumerate() {
            if parts.sections.iter().any(|(h, ..)| find(h).is_some_and(|f| f.0 == sec.0)) {
                continue;
            }
            let h = tpl_heading(work, t);
            let plan_sec = work && t < WORK_CHECKLISTS;
            if plan_sec && !plan_shown {
                fields.extend(plan_group(&get));
                plan_shown = true;
                in_plan = true;
            }
            let help = "내용을 입력하면 문서 끝에 이 섹션이 추가됩니다.";
            if plan_sec && in_plan {
                fields.push(sub_group(&format!("{h} · 추가"), false).help(help));
            } else {
                fields.push(group(&format!("{h} · 추가"), work && t == WORK_LOG).help(help));
                in_plan = false;
            }
            if work && t == WORK_LOG {
                fields.push(log_select(&get));
            }
            fields.push(FormField::new(&format!("ah_{added}"), "", FieldKind::Hidden).value(&h));
            fields.push(section_field(&format!("a_{added}"), Some(sec), pick(&format!("a_{added}"), String::new())));
            added += 1;
        }
        fields.push(FormField::new("na", "", FieldKind::Hidden).value(added.to_string()));
        fields.push(group("기타 (첫 섹션 앞 내용)", false).help("문서 제목(#)과 첫 번째 섹션(##) 사이의 내용입니다. 양식에 없는 내용도 이곳에서 그대로 보존됩니다."));
        fields.push(section_field("pre", None, pick("pre", parts.pre.clone())));
        fields.push(stay_button());
        fields.push(ai_button());
        Ok(PageView {
            title: format!("문서 수정: {title}"),
            blocks: msg.into_iter().chain([
                Block::Form(Form {
                    action: "/a/doc-edit".into(),
                    fields,
                    submit: "바로 저장".into(),
                    cancel: Some(format!("/p/doc?uid={}", url_encode(uid))),
                }),
                Block::Actions(vec![("문서 전체를 한 번에 수정".into(), edit_url(uid, true))]),
            ]).collect(),
        })
    }
}

fn edit_input(form: &Params, src: &WritableSource) -> EditInput {
    let get = |k: &str| form.get(k).cloned().unwrap_or_default();
    let mut meta = vec![("title".to_string(), get("title"))];
    if get("work") == "1" {
        for k in WORK_PROPS {
            meta.push((k.to_string(), get(&format!("prop_{k}"))));
        }
    } else {
        meta.push(("category".to_string(), get("category")));
        let untouched = get("status_missing") == "1" && get("prop_status").trim() == DOC_STATUSES[1];
        if form.contains_key("prop_status") && !untouched {
            meta.push(("status".to_string(), get("prop_status")));
        }
        for (k, _) in properties(src) {
            meta.push((k.clone(), get(&format!("prop_{k}"))));
        }
    }
    meta.push(("tags".into(), get("tags")));
    let n: usize = get("n").parse().unwrap_or(0).min(500);
    let na: usize = get("na").parse().unwrap_or(0).min(50);
    EditInput {
        meta,
        pre: get("pre"),
        sections: (0..n).map(|i| get(&format!("s_{i}"))).collect(),
        added: (0..na).map(|i| (get(&format!("ah_{i}")), get(&format!("a_{i}")))).collect(),
    }
}

/// 작업 문서: 고친 체크리스트 섹션의 새 줄을 체크 항목으로 바꾼다 (고치지 않은 섹션은 원문 그대로).
fn work_checklists(original: &str, input: &mut EditInput) {
    let meta = input.meta.clone();
    let get = |k: &str| meta.iter().find(|(mk, _)| mk == k).map(|(_, v)| v.clone()).unwrap_or_default();
    let (plan_check, log_check) = work_formats(&get);
    let parts = split_doc(original);
    for (i, (h, _, content)) in parts.sections.iter().enumerate() {
        if let Some(s) = input.sections.get_mut(i) {
            if work_section_checks(work_section_index(h), plan_check, log_check) && norm(s) != *content {
                *s = to_checklist(s);
            }
        }
    }
    for (h, c) in input.added.iter_mut() {
        if work_section_checks(work_section_index(h), plan_check, log_check) {
            *c = to_checklist(c);
        }
    }
}

fn locate(ctx: &ActionCtx, uid: &str) -> Result<Option<Record>, QueryError> {
    Ok(ctx.query.get(uid)?.filter(|r| r.kind == "doc" || r.kind == "workdoc"))
}

impl ActionProvider for DocEdit {
    fn render(&self, ctx: &ActionCtx, params: &Params) -> Result<PageView, QueryError> {
        let uid = params.get("uid").cloned().unwrap_or_default();
        let Some(rec) = locate(ctx, &uid)? else {
            return Ok(PageView { title: "문서를 찾을 수 없음".into(), blocks: vec![notice("critical", "수정할 문서를 찾을 수 없습니다.")] });
        };
        let (data, version) = ctx.writer.read(&rec.source.source_id, &rec.source.path).map_err(err)?;
        let text = String::from_utf8_lossy(&data);
        // 저장 후 계속 작성으로 돌아온 화면: 저장 시각을 알린다
        let saved = params
            .get("saved")
            .filter(|t| t.len() == 5 && t.chars().all(|c| c.is_ascii_digit() || c == ':'))
            .map(|t| notice("ok", format!("저장됨 {t} · 이어서 작성할 수 있습니다.")));
        if params.get("raw").is_some_and(|v| v == "1") {
            return Ok(self.raw_page(&rec.title, &uid, &version, &text, saved.into_iter().collect(), vec![]));
        }
        self.section_page(ctx, rec.kind == "workdoc", &rec.title, &uid, &version, &text, None, saved)
    }

    fn submit(&self, ctx: &ActionCtx, form: &Params) -> Result<ActionResult, QueryError> {
        let uid = form.get("uid").cloned().unwrap_or_default();
        let version = FileVersion(form.get("version").cloned().unwrap_or_default());
        let Some(rec) = locate(ctx, &uid)? else {
            return Ok(ActionResult::Page(PageView {
                title: "문서를 찾을 수 없음".into(),
                blocks: vec![notice("critical", "원본에서 삭제되었거나 이름이 변경되었습니다. 저장하지 않았습니다.")],
            }));
        };
        let (sid, path) = (&rec.source.source_id, &rec.source.path);
        let stay = wants_stay(form);
        let raw_form = form.contains_key("content") && !form.contains_key("n");
        let saved = || ActionResult::Saved {
            redirect: if stay { stay_url(&uid, raw_form) } else { format!("/p/doc?uid={}", url_encode(&uid)) },
        };
        let conflict_msg = || {
            notice(
                "warning",
                "편집하는 동안 다른 곳(다른 PC 또는 Obsidian)에서 이 문서가 변경되어 저장하지 않았습니다. \
                 아래 '현재 원본'을 참고하여 내용을 병합한 후 다시 저장하십시오.",
            )
        };
        let current_block = |data: &[u8], mine: &str| {
            let fence = "`".repeat(mine.matches("```").count().max(1) + 3);
            vec![Block::Heading("현재 원본".into()), Block::Markdown(format!("{fence}markdown\n{}\n{fence}", String::from_utf8_lossy(data)))]
        };

        let step = form.get(STEP).map(String::as_str).unwrap_or("");
        // 정리본으로 저장: 확인 화면에서 본 그대로 쓴다 (버전이 다르면 아래에서 충돌로 처리)
        let polished = form.get(POLISHED).filter(|_| step == "save_ai").map(|p| p.replace("\r\n", "\n"));
        // 섹션별 화면에서 온 값: 지금 원본에 고친 부분만 반영한다
        let content = match (polished, form.get("content")) {
            (Some(p), _) => p,
            (None, Some(c)) if step != "ai" && step != "edit" => c.replace("\r\n", "\n"),
            (None, raw) => {
                let (data, current) = ctx.writer.read(sid, path).map_err(err)?;
                let text = String::from_utf8_lossy(&data).to_string();
                if raw.is_none() && step == "edit" {
                    return Ok(ActionResult::Page(self.section_page(ctx, rec.kind == "workdoc", &rec.title, &uid, &version, &text, Some(form), None)?));
                }
                if raw.is_some() && step == "edit" {
                    return Ok(ActionResult::Page(self.raw_page(&rec.title, &uid, &version, raw.unwrap(), vec![], vec![])));
                }
                if step == "ai" {
                    let src = doc_source(ctx.writer).ok_or_else(|| QueryError("Obsidian 원본이 없습니다".into()))?;
                    // 고친 내용을 먼저 반영한 문서를 정리한다 (안 고쳤으면 원문 그대로)
                    let draft = match raw {
                        Some(c) => c.replace("\r\n", "\n"),
                        None => {
                            let mut input = edit_input(form, &src);
                            if rec.kind == "workdoc" {
                                work_checklists(&text, &mut input);
                            }
                            apply_edit(&text, &input, &today()).unwrap_or_else(|| text.clone())
                        }
                    };
                    let back = |m: Block| -> Result<PageView, QueryError> {
                        match raw {
                            Some(c) => Ok(self.raw_page(&rec.title, &uid, &version, c, vec![m], vec![])),
                            None => self.section_page(ctx, rec.kind == "workdoc", &rec.title, &uid, &version, &text, Some(form), Some(m)),
                        }
                    };
                    let Some(p) = ctx.polisher else { return Ok(ActionResult::Page(back(no_polisher_notice())?)) };
                    return Ok(ActionResult::Page(match polish_doc(p, &draft) {
                        Ok(pol) => {
                            let mut keep = form.clone();
                            keep.insert("content".into(), draft.clone());
                            keep.retain(|k, _| k == "uid" || k == "version" || k == "content");
                            preview_page(&rec.title, "/a/doc-edit", &keep, &draft, &pol, format!("/p/doc?uid={}", url_encode(&uid)))
                        }
                        Err(e) => back(notice("critical", format!("AI 정리에 실패하였습니다: {e}")))?,
                    }));
                }
                let src = doc_source(ctx.writer).ok_or_else(|| QueryError("Obsidian 원본이 없습니다".into()))?;
                let mut input = edit_input(form, &src);
                if rec.kind == "workdoc" {
                    work_checklists(&text, &mut input);
                }
                if current != version {
                    // 내 수정본을 지금 원본 위에 다시 만들어 전체 편집 화면으로 보여 준다
                    let mine = rebuild_full(&text, &input);
                    return Ok(ActionResult::Page(self.raw_page(
                        &rec.title,
                        &uid,
                        &current,
                        &mine,
                        vec![conflict_msg()],
                        current_block(&data, &mine),
                    )));
                }
                match apply_edit(&text, &input, &today()) {
                    None => return Ok(saved()),
                    Some(new) => new,
                }
            }
        };
        match ctx.writer.write(sid, path, content.as_bytes(), Some(&version)) {
            Ok(_) => Ok(saved()),
            Err(WriteError::Conflict(_)) => {
                // 다른 곳에서 바뀜: 내 수정본은 그대로 두고, 지금 원본을 아래에 보여준다.
                let (data, current) = ctx.writer.read(sid, path).map_err(err)?;
                Ok(ActionResult::Page(self.raw_page(
                    &rec.title,
                    &uid,
                    &current,
                    &content,
                    vec![conflict_msg()],
                    current_block(&data, &content),
                )))
            }
            Err(e) => Ok(ActionResult::Page(self.raw_page(
                &rec.title,
                &uid,
                &version,
                &content,
                vec![notice("critical", format!("저장하지 못하였습니다: {e}"))],
                vec![],
            ))),
        }
    }
}

/// 충돌 때 보여 줄 내 수정본: 지금 원본의 머리말에 내 속성을 넣고, 본문은 내가 쓴 섹션으로 다시 만든다.
fn rebuild_full(current: &str, input: &EditInput) -> String {
    let parts = split_doc(current);
    let inner = apply_fm(&parts.fm_inner.clone().unwrap_or_default(), &input.meta);
    let title = input.meta.iter().find(|(k, _)| k == "title").map(|(_, v)| v.clone()).unwrap_or_default();
    let mut md = format!("---\n{inner}---\n# {title}\n\n");
    let p = norm(&input.pre);
    if !p.is_empty() {
        md.push_str(&format!("{p}\n\n"));
    }
    // 섹션 제목은 내가 보던 문서 기준이라 알 수 없으므로 지금 원본의 제목을 순서대로 쓰고, 모자라면 번호만 붙인다.
    for (i, s) in input.sections.iter().enumerate() {
        let h = parts.sections.get(i).map(|x| x.0.clone()).unwrap_or_else(|| format!("섹션 {}", i + 1));
        md.push_str(&format!("## {h}\n\n{}\n\n", norm(s)));
    }
    for (h, c) in &input.added {
        if !norm(c).is_empty() {
            md.push_str(&format!("## {h}\n\n{}\n\n", norm(c)));
        }
    }
    format!("{}\n", md.trim_end())
}

// ---------------------------------------------------------------------------

struct QuickWriteCard;

impl DashboardCardProvider for QuickWriteCard {
    fn card(&self, _q: &dyn Query) -> Result<Card, QueryError> {
        Ok(Card {
            title: "문서 작성".into(),
            content: CardContent::List(vec![
                Item {
                    title: "기술 문서 작성".into(),
                    subtitle: Some("Obsidian 보관함에 저장".into()),
                    href: Some("/a/doc-new".into()),
                    badge: None,
                },
                Item {
                    title: "작업 문서 작성".into(),
                    subtitle: Some("Obsidian 보관함(작업 기록)에 저장".into()),
                    href: Some("/a/work-new".into()),
                    badge: None,
                },
            ]),
            href: None,
            tone: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stay_redirects_to_edit_with_time() {
        let t = hhmm();
        assert_eq!(t.len(), 5);
        assert!(t.as_bytes()[2] == b':' && t[..2].parse::<u32>().unwrap() < 24 && t[3..].parse::<u32>().unwrap() < 60);
        let u = stay_url("doc:작업/a b.md", false);
        assert!(u.starts_with("/a/doc-edit?uid=") && u.contains("&saved=") && !u.contains("raw=1"), "{u}");
        assert!(stay_url("doc:x.md", true).contains("&raw=1&saved="));
        let mut f = Params::new();
        assert!(!wants_stay(&f));
        f.insert("stay".into(), "1".into());
        assert!(wants_stay(&f));
    }

    const SAMPLE: &str = "---\ntitle: \"[테스트] 커널\"\ncategory: \"점검\"\nvendor: HPE\ncustomer: \"테스트고객사\"\ndate: 2026-12-01\ncreated: 2026-12-17\nupdated: 2026-12-17\ntags:\n  - \"테스트\"\n  - \"커널\"\n---\n# [테스트] 커널\n\n> 안내 문구\n\n## 1. 개요\n\n커널을 올린다.\n\n## 3. 작업 절차\n\n```bash\n## 이건 코드 속 주석\nuname -r\n```\n\n## 메모 (양식 밖)\n\n자유 메모\n";

    fn input_from(parts: &DocParts, meta: &[(&str, &str)]) -> EditInput {
        EditInput {
            meta: meta.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            pre: parts.pre.clone(),
            sections: parts.sections.iter().map(|s| s.2.clone()).collect(),
            added: vec![],
        }
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(safe_file_name("  RHEL 9: GRUB/복구?  "), "RHEL 9- GRUB-복구-");
        assert_eq!(safe_file_name("..hidden"), "hidden");
        assert_eq!(safe_file_name("   "), "");
    }

    #[test]
    fn doc_status_written_only_when_chosen() {
        let src = WritableSource { id: "v".into(), adapter: "obsidian".into(), options: Default::default() };
        let mut f: Params = [("title", "[테스트] 커널"), ("prop_status", "완료"), ("status_missing", "1"), ("n", "0")]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        // 상태가 없던 문서를 '완료' 그대로 저장: 상태 줄을 넣지 않는다
        assert!(!edit_input(&f, &src).meta.iter().any(|(k, _)| k == "status"));
        f.insert("prop_status".into(), "작성 중".into());
        let input = edit_input(&f, &src);
        assert!(input.meta.iter().any(|(k, v)| k == "status" && v == "작성 중"));
        let out = apply_edit(SAMPLE, &input, "2026-12-20").unwrap();
        assert!(out.contains("status: 작성 중") || out.contains("status: \"작성 중\""), "{out}");
        // 새 문서: 상태가 분류 다음에
        let md = build_new_doc("t", "점검", &[("status".into(), "작성 중".into())], "", "2026-12-19", &[]);
        let fm = split_frontmatter(&md).0;
        assert!(fm.find("category").unwrap() < fm.find("status").unwrap(), "{fm}");
    }

    #[test]
    fn new_doc_has_properties_and_all_sections() {
        let md = build_new_doc(
            "제목 \"따옴표\"",
            "점검",
            &[("customer".into(), "가나다".into()), ("serial".into(), "".into())],
            "#linux, rhel",
            "2026-12-17",
            &["개요 내용".into(), "".into(), "1. 단계\r\n```bash\nls\n```".into()],
        );
        assert!(md.starts_with(
            "---\ntitle: \"제목 \\\"따옴표\\\"\"\ncategory: \"점검\"\ncustomer: \"가나다\"\ncreated: 2026-12-17\nupdated: 2026-12-17\ntags:\n  - \"linux\"\n  - \"rhel\"\n---\n# 제목"
        ));
        assert!(!md.contains("serial") && !md.contains('\r'));
        assert!(md.contains("\n## 1. 개요\n\n개요 내용\n\n## 2. 사전 조건\n\n\n## 3. 작업 절차\n\n1. 단계\n```bash\nls\n```\n"));
        assert!(md.trim_end().ends_with("## 7. 참고"));
    }

    #[test]
    fn split_keeps_code_fences_and_preamble() {
        let p = split_doc(SAMPLE);
        assert_eq!(p.h1.as_deref(), Some("[테스트] 커널"));
        assert_eq!(p.pre, "> 안내 문구");
        let heads: Vec<&str> = p.sections.iter().map(|s| s.0.as_str()).collect();
        assert_eq!(heads, vec!["1. 개요", "3. 작업 절차", "메모 (양식 밖)"]);
        assert!(p.sections[1].2.contains("## 이건 코드 속 주석"));
        // 조각을 이으면 원문 그대로
        let joined: String = std::iter::once(p.fm_raw.clone())
            .chain(std::iter::once(p.pre_raw.clone()))
            .chain(p.sections.iter().map(|s| s.1.clone()))
            .collect();
        assert_eq!(joined, SAMPLE);
        assert_eq!(fm_get(&p, "tags"), "테스트, 커널");
        assert_eq!(fm_get(&p, "vendor"), "HPE");
    }

    #[test]
    fn unchanged_edit_writes_nothing() {
        let p = split_doc(SAMPLE);
        let input = input_from(&p, &[("title", "[테스트] 커널"), ("category", "점검"), ("customer", "테스트고객사"), ("tags", "테스트, 커널")]);
        assert_eq!(apply_edit(SAMPLE, &input, "2026-12-20"), None);
        // 브라우저가 줄바꿈을 \r\n 으로 보내고 끝 공백이 붙어도 같은 내용으로 본다
        let mut input2 = input.clone();
        input2.sections[1] = format!("\r\n{}\r\n  ", p.sections[1].2.replace('\n', "\r\n"));
        assert_eq!(apply_edit(SAMPLE, &input2, "2026-12-20"), None);
    }

    #[test]
    fn edit_changes_only_what_was_touched() {
        let p = split_doc(SAMPLE);
        let mut input = input_from(&p, &[("title", "[테스트] 커널"), ("category", "장애조치"), ("customer", "테스트고객사"), ("model", "DL380"), ("tags", "테스트, 커널, rhel")]);
        input.sections[0] = "커널을 올리고 재부팅한다.".into();
        input.added = vec![("5. 롤백".into(), "이전 커널로 부팅".into()), ("6. 문제와 해결".into(), "  ".into())];
        let out = apply_edit(SAMPLE, &input, "2026-12-20").unwrap();
        // 관리하지 않는 키는 그대로, 고친 키만 바뀜
        assert!(out.contains("vendor: HPE\n") && out.contains("date: 2026-12-01\n") && out.contains("created: 2026-12-17\n"));
        assert!(out.contains("category: \"장애조치\"\n") && out.contains("model: \"DL380\"\n") && out.contains("updated: 2026-12-20\n"));
        assert!(out.contains("tags:\n  - \"테스트\"\n  - \"커널\"\n  - \"rhel\"\n"));
        // 본문: 고친 섹션만 바뀌고, 코드 블록·양식 밖 섹션·안내 문구는 그대로
        assert!(out.contains("# [테스트] 커널\n\n> 안내 문구\n\n## 1. 개요\n\n커널을 올리고 재부팅한다.\n\n## 3. 작업 절차\n\n```bash\n## 이건 코드 속 주석\nuname -r\n```\n\n## 메모 (양식 밖)\n\n자유 메모\n\n## 5. 롤백\n\n이전 커널로 부팅\n"));
        assert!(!out.contains("문제와 해결"));
        // 다시 나눠도 같은 섹션
        let again = split_doc(&out);
        assert_eq!(again.sections.len(), 4);
        assert_eq!(again.sections[1].2, p.sections[1].2);
    }

    #[test]
    fn title_change_updates_h1_and_doc_without_frontmatter() {
        let doc = "# 옛 제목\n\n본문\n";
        let p = split_doc(doc);
        assert!(p.fm_inner.is_none() && p.sections.is_empty() && p.pre == "본문");
        let input = input_from(&p, &[("title", "새 제목"), ("category", "")]);
        let out = apply_edit(doc, &input, "2026-12-20").unwrap();
        assert_eq!(out, "---\ntitle: \"새 제목\"\nupdated: 2026-12-20\n---\n# 새 제목\n\n본문\n");
        // 아무것도 안 바꾸면 머리말도 안 생긴다
        let same = input_from(&p, &[("title", "옛 제목"), ("category", "")]);
        assert_eq!(apply_edit(doc, &same, "2026-12-20"), None);
    }

    #[test]
    fn frontmatter_values() {
        assert_eq!(fm_value("tags: [a, \"b c\"]\n"), "a, b c");
        assert_eq!(fm_value("title: 'it''s'\n"), "it's");
        assert_eq!(fm_value("os: RHEL 9.6\n"), "RHEL 9.6");
        assert_eq!(apply_fm("a: 1\n# 주석\nb: \"x\"\n", &[("b".into(), "".into()), ("c".into(), "새".into())]), "a: 1\n# 주석\nc: \"새\"\n");
    }

    struct Mock(fn(&str) -> String);
    impl TextPolisher for Mock {
        fn polish(&self, md: &str) -> Result<String, String> {
            Ok((self.0)(md))
        }
    }

    #[test]
    fn polish_keeps_frontmatter_and_checks_code() {
        let doc = "---\ntitle: \"t\"\n---\n# t\n\n## 1. 개요\n\n커널 올림\n\n```bash\nuname -r\n```\n\n`dnf` 사용, [[환영합니다!]]\n";
        let good = Mock(|md| md.replace("커널 올림", "커널을 업데이트합니다."));
        let out = polish_doc(&good, doc).unwrap();
        assert!(out.starts_with("---\ntitle: \"t\"\n---\n# t\n") && out.contains("커널을 업데이트합니다."));
        assert!(changed_protected(doc, &out).is_empty());
        // 답 전체를 코드 블록으로 감싸 와도 벗긴다
        let wrapped = Mock(|md| format!("```markdown\n{md}```"));
        assert_eq!(polish_doc(&wrapped, doc).unwrap(), doc);
        // 명령어를 바꾸면 경고 대상
        let bad = Mock(|md| md.replace("uname -r", "uname -a").replace("[[환영합니다!]]", "환영 문서"));
        let missing = changed_protected(doc, &polish_doc(&bad, doc).unwrap());
        assert_eq!(missing, vec!["```bash\nuname -r\n```".to_string(), "[[환영합니다!]]".to_string()]);
        assert!(polish_doc(&good, "---\na: 1\n---\n  \n").is_err());
    }

    #[test]
    fn diff_lines() {
        assert_eq!(line_diff("a\nb\nc", "a\nB\nc"), "  a\n- b\n+ B\n  c");
        assert_eq!(fenced("diff", "x ``` y"), "````diff\nx ``` y\n````");
    }

    #[test]
    fn tags_and_properties_config() {
        assert_eq!(parse_tags("#linux, rhel  Linux patch"), vec!["linux", "rhel", "patch"]);
        let src = WritableSource {
            id: "v".into(),
            adapter: "obsidian".into(),
            options: [("doc_properties".to_string(), "customer=고객사, ticket".to_string())].into(),
        };
        assert_eq!(properties(&src), vec![("customer".into(), "고객사".into()), ("ticket".into(), "ticket".into())]);
        assert_eq!(bare_heading("3. 작업 절차"), "작업 절차");
        assert_eq!(today().len(), 10);
    }

    #[test]
    fn checklist_lines_become_tasks() {
        let got = to_checklist("백업 확인\n- 승인 메일\n\n1. 서비스 중지\n- [x] 이미 완료\n  들여 쓴 메모");
        assert_eq!(got, "- [ ] 백업 확인\n- [ ] 승인 메일\n- [ ] 서비스 중지\n- [x] 이미 완료\n  들여 쓴 메모");
        assert_eq!(to_checklist(""), "");
        assert!(is_checklist_heading("작업 내용 — test-db02"));
        assert!(is_checklist_heading("확인 및 점검"));
        // 예전 이름으로 된 문서도 체크리스트 섹션으로 읽는다
        assert!(is_checklist_heading("작업 중 — test-db02") && is_checklist_heading("작업 전") && is_checklist_heading("작업 후"));
        assert_eq!(work_section_index("작업 전"), Some(0));
        assert_eq!(work_section_index("사전 작업"), Some(0));
        assert!(!is_checklist_heading("특이 사항"));
    }

    #[test]
    fn new_work_doc_and_file_name() {
        let props = vec![("customer".to_string(), "KCB".to_string()), ("work_date".into(), "2026-12-22".into()), ("status".into(), "계획".into())];
        let md = build_new_work_doc("OS 업그레이드", &props, "정기점검", "2026-12-18", &["백업\n승인".into(), "업그레이드".into(), String::new(), "- 10:00 시작\n진행 메모".into(), "메모".into()]);
        assert!(md.starts_with("---\ntitle: \"OS 업그레이드\"\ncustomer: \"KCB\"\nwork_date: 2026-12-22\nstatus: \"계획\"\n"));
        assert!(md.contains("## 사전 작업\n\n- [ ] 백업\n- [ ] 승인\n"));
        assert!(md.contains("## 작업 내용\n\n- [ ] 업그레이드\n"));
        assert!(md.contains("## 확인 및 점검\n\n\n## 작업 진행 내용\n\n- 10:00 시작\n진행 메모\n\n## 특이 사항\n\n메모\n"), "진행 내용은 간단 메모형 그대로");
        // 작성 방식을 바꾸면: 계획서는 메모 그대로, 진행 내용은 체크 항목
        let mut props2 = props.clone();
        props2.push(("plan_format".into(), "memo".into()));
        props2.push(("log_format".into(), "checklist".into()));
        let md2 = build_new_work_doc("T", &props2, "", "2026-12-18", &["백업".into(), String::new(), String::new(), "시작".into()]);
        assert!(md2.contains("## 사전 작업\n\n백업\n") && md2.contains("## 작업 진행 내용\n\n- [ ] 시작\n"));
        assert!(md2.contains("plan_format: \"memo\"\n"));
        assert_eq!(work_file_name("2026-12-22", "KCB", "차세대", "OS/업그레이드"), "KCB_차세대_OS-업그레이드_2026-12-22");
        assert_eq!(work_file_name("2026-12-22", "KCB", "", "점검"), "KCB_점검_2026-12-22");
        assert_eq!(work_file_name("", "A[B]", "", "점검"), "A-B-_점검");
        assert_eq!(work_file_name("", "", "", "점검"), "점검");
    }

    #[test]
    fn set_task_toggles_nth_item_only() {
        let text = "---\ntitle: \"- [ ] 머리말\"\n---\n# T\n- [ ] a\n```\n- [ ] 코드\n```\n  * [x] b\n3. [ ] c\n";
        let t = set_task(text, 0, true).unwrap();
        assert!(t.contains("- [x] a\n") && t.contains("- [ ] 코드") && t.contains("title: \"- [ ] 머리말\""));
        let t = set_task(text, 1, false).unwrap();
        assert!(t.contains("  * [ ] b\n"));
        let t = set_task(text, 2, true).unwrap();
        assert!(t.contains("3. [x] c\n"));
        assert!(set_task(text, 3, true).is_none());
    }

    #[test]
    fn work_edit_converts_only_changed_checklists() {
        let orig = build_new_work_doc("T", &[], "", "2026-12-18", &["a".into(), "메모 줄".into(), String::new(), String::new()]);
        let parts = split_doc(&orig);
        let mut input = EditInput {
            meta: vec![],
            pre: parts.pre.clone(),
            sections: parts.sections.iter().map(|(_, _, c)| c.clone()).collect(),
            added: vec![],
        };
        input.sections[0] = "- [ ] a\n새 항목".into();
        work_checklists(&orig, &mut input);
        assert_eq!(input.sections[0], "- [ ] a\n- [ ] 새 항목");
        assert_eq!(input.sections[1], "- [ ] 메모 줄");
    }

    #[test]
    fn old_section_names_still_work() {
        // 예전 이름(작업 전/중/후)으로 된 기존 문서: 고친 체크리스트 섹션은 체크 항목으로, 특이 사항은 그대로
        let orig = "# T

## 작업 전

- [ ] a

## 작업 후


## 특이 사항

메모
";
        let parts = split_doc(orig);
        let mut input = EditInput { meta: vec![], pre: parts.pre.clone(), sections: parts.sections.iter().map(|(_, _, c)| c.clone()).collect(), added: vec![] };
        input.sections[0] = "- [ ] a
b".into();
        input.sections[1] = "c".into();
        input.sections[2] = "메모
둘째".into();
        work_checklists(orig, &mut input);
        assert_eq!(input.sections[0], "- [ ] a\n- [ ] b");
        assert_eq!(input.sections[1], "- [ ] c");
        assert_eq!(input.sections[2], "메모\n둘째");
        assert_eq!(set_task(orig, 0, true).map(|t| t.contains("- [x] a")), Some(true));
    }
}
