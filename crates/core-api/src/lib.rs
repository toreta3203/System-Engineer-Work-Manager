//! 코어 API: 플러그인과 어댑터가 의존하는 유일한 crate.
//!
//! 규칙
//! - 기능은 추가만 한다(마이너 버전 증가). 기존 타입·함수를 바꾸거나 지우면 메이저 버전을 올린다.
//! - 플러그인은 `Manifest::requires_api`로 필요한 버전을 밝히고, 코어는 맞지 않는 플러그인을 켜지 않는다.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// 현재 코어 API 버전 (major, minor).
/// - 1.1: 원본 쓰기(`SourceWriter`), 입력 화면(`ActionProvider`, `Block::Form`, `Block::Notice`) 추가
/// - 1.2: 입력 칸 `FieldKind::Checkbox` 추가
/// - 1.3: 체크 목록 `CardContent::Checklist`, `Block::Checklist` 추가
/// - 1.4: 입력 칸 묶음 `FieldKind::Group` (접고 펴는 토글), 걸러 보이는 선택지 `FieldKind::Choices`,
///        `ActionCtx::choices` (설정에서 관리하는 칸별 선택지)
/// - 1.5: 다른 값을 보내는 저장 버튼 `FieldKind::Submit`, 문서 다듬기 `TextPolisher` (`ActionCtx::polisher`)
/// - 1.6: 묶음 안의 작은 묶음 `FieldKind::SubGroup`
pub const CORE_API_VERSION: ApiVersion = ApiVersion { major: 1, minor: 6 };

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiVersion {
    pub major: u32,
    pub minor: u32,
}

impl ApiVersion {
    /// `required` 버전을 요구하는 플러그인을 이 코어가 실행할 수 있는지.
    pub fn satisfies(self, required: ApiVersion) -> bool {
        self.major == required.major && self.minor >= required.minor
    }
}

impl std::fmt::Display for ApiVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

// ---------------------------------------------------------------------------
// 공통 레코드
// ---------------------------------------------------------------------------

/// 모든 원본(Obsidian, Excel …)이 어댑터를 거쳐 바뀌는 공통 형태.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// 전체에서 유일한 ID. 예: `DOC-000001`, `doc:Linux/RHEL/GRUB.md`
    pub uid: String,
    /// 레코드 종류. 예: `doc`, `command`, `device`, `schedule`, `incident`
    pub kind: String,
    pub title: String,
    /// 전문 검색 대상 본문.
    pub body: String,
    pub tags: Vec<String>,
    /// 필터용 속성. 예: vendor=HPE, version=9.6
    pub fields: BTreeMap<String, String>,
    pub links: Vec<Link>,
    pub source: SourceRef,
    /// 원본 수정 시각(UNIX 초).
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub to_uid: String,
    pub relation: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRef {
    /// 설정 파일의 원본 ID.
    pub source_id: String,
    /// 원본 루트 기준 상대 경로 (`/` 구분).
    pub path: String,
    /// 파일 안 위치 (Excel 시트·행, 문서 안 코드 블록 번호 등).
    pub location: Option<String>,
}

/// 목록·검색 결과에 쓰는 가벼운 형태.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordSummary {
    pub uid: String,
    pub kind: String,
    pub title: String,
    pub tags: Vec<String>,
    pub fields: BTreeMap<String, String>,
    pub source: SourceRef,
    pub updated_at: i64,
}

// ---------------------------------------------------------------------------
// 어댑터
// ---------------------------------------------------------------------------

#[derive(Debug, thiserror::Error)]
pub enum AdapterError {
    #[error("파일을 읽을 수 없음: {0}")]
    Io(#[from] std::io::Error),
    #[error("형식 오류: {0}")]
    Format(String),
}

/// 원본 파일을 공통 레코드로 바꾸는 부품.
pub trait Adapter: Send + Sync {
    /// 설정의 `adapter = "..."` 값과 같은 이름.
    fn name(&self) -> &str;
    /// 이 어댑터가 읽을 파일인지 (원본 루트 기준 상대 경로).
    fn accepts(&self, rel_path: &Path) -> bool;
    /// 파일 하나를 읽어 레코드 목록으로 돌려준다.
    fn read(&self, ctx: &SourceContext, rel_path: &Path) -> Result<Vec<Record>, AdapterError>;
}

/// 어댑터가 파일을 읽을 때 받는 원본 정보.
#[derive(Debug, Clone)]
pub struct SourceContext {
    pub source_id: String,
    pub root: std::path::PathBuf,
    /// 원본별 추가 설정 (예: Obsidian vault 이름).
    pub options: BTreeMap<String, String>,
}

/// 어댑터를 만드는 팩토리. 설정에 적힌 이름으로 찾는다.
pub trait AdapterFactory: Send + Sync {
    fn name(&self) -> &str;
    fn create(&self) -> Box<dyn Adapter>;
}

// ---------------------------------------------------------------------------
// 조회 (플러그인이 데이터를 받는 유일한 통로)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct SearchRequest {
    pub query: String,
    pub kind: Option<String>,
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub record: RecordSummary,
    /// 검색어 주변 문장. 강조 구간은 `\u{1}` … `\u{2}` 로 감싼다.
    pub snippet: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListOrder {
    RecentlyUpdated,
    Title,
}

#[derive(Debug, Clone, Default)]
pub struct ListFilter {
    pub kind: Option<String>,
    pub tag: Option<String>,
    /// 경로 접두사 (폴더).
    pub path_prefix: Option<String>,
    pub text: Option<String>,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct QueryError(pub String);

pub trait Query: Send + Sync {
    fn search(&self, req: &SearchRequest) -> Result<Vec<SearchHit>, QueryError>;
    fn list(&self, filter: &ListFilter, order: ListOrder, limit: usize) -> Result<Vec<RecordSummary>, QueryError>;
    fn get(&self, uid: &str) -> Result<Option<Record>, QueryError>;
    /// `uid`에서 나가는 링크와 들어오는 링크로 연결된 레코드.
    fn linked(&self, uid: &str) -> Result<Vec<RecordSummary>, QueryError>;
    fn count(&self, kind: Option<&str>) -> Result<usize, QueryError>;
    /// 종류별 태그 목록과 개수.
    fn tags(&self, kind: &str) -> Result<Vec<(String, usize)>, QueryError>;
    /// 종류별 최상위 폴더 목록과 개수.
    fn folders(&self, kind: &str) -> Result<Vec<(String, usize)>, QueryError>;
}

// ---------------------------------------------------------------------------
// 화면 조각 (플러그인은 HTML을 모르고 이 구조만 돌려준다)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub title: String,
    pub subtitle: Option<String>,
    pub href: Option<String>,
    pub badge: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CardContent {
    Stat { value: String, label: String },
    List(Vec<Item>),
    Text(String),
    /// 일정처럼 한 줄씩 읽는 목록. 대시보드 한 줄 전체 폭을 쓴다.
    /// 한 줄 = `subtitle`(날짜·시간, 앞에 고정 폭) + `title` + `badge`(상태).
    Timeline(Vec<Item>),
    /// 체크 목록 (1.3). 한 줄 입력으로 추가, 체크로 완료.
    Checklist(Checklist),
}

/// 체크 목록 (1.3). 할 일처럼 화면에서 바로 추가·완료하는 목록.
#[derive(Debug, Clone, PartialEq)]
pub struct Checklist {
    /// 한 줄 추가 칸. `POST <action>` 으로 `text` 와 `hidden` 값을 보낸다.
    pub add: Option<QuickAdd>,
    pub items: Vec<CheckItem>,
    /// 목록이 비었을 때 문구
    pub empty: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuickAdd {
    pub action: String,
    pub placeholder: String,
    pub hidden: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CheckItem {
    pub title: String,
    /// 마감일·고객사 같은 보조 정보
    pub subtitle: Option<String>,
    pub done: bool,
    /// 강조 (마감 지남)
    pub alert: bool,
    /// 체크하면 `POST <action>` 으로 `hidden` 값을 보낸다.
    pub action: String,
    pub hidden: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub title: String,
    pub content: CardContent,
    pub href: Option<String>,
    /// 강조 색: "accent", "critical", "warning"
    pub tone: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Heading(String),
    Text(String),
    Items(Vec<Item>),
    /// (이름, 링크, 선택됨)
    Chips(Vec<(String, String, bool)>),
    /// Markdown 본문. 화면에서 HTML로 바뀐다.
    Markdown(String),
    /// (버튼 이름, 링크)
    Actions(Vec<(String, String)>),
    Properties(Vec<(String, String)>),
    /// 입력 양식 (1.1)
    Form(Form),
    /// 알림 상자 (1.1). tone: "ok", "warning", "critical"
    Notice { tone: String, text: String },
    /// 월 달력 (1.1). 칸은 일요일부터 7개씩.
    Calendar(CalendarView),
    /// 체크 목록 (1.3)
    Checklist(Checklist),
    /// 카드 격자 (1.4). 한 줄에 여러 개. 카드 = 제목(굵게) + subtitle + badge(둘째 줄).
    Grid(Vec<Item>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CalendarView {
    /// 예: "2026.12"
    pub title: String,
    pub prev_href: String,
    pub next_href: String,
    pub today_href: String,
    /// 일요일부터 7의 배수 개
    pub days: Vec<CalendarDay>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CalendarDay {
    /// YYYY-MM-DD
    pub date: String,
    pub day: u32,
    /// 이번 달 날짜인지 (앞뒤 달은 흐리게)
    pub in_month: bool,
    pub today: bool,
    pub events: Vec<CalendarEvent>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CalendarEvent {
    /// "10:00" 같은 시작 시각. 종일 일정은 None.
    pub time: Option<String>,
    pub title: String,
    pub href: Option<String>,
    /// 지난 일정은 흐리게
    pub past: bool,
}

/// 입력 양식. 화면에서 `POST <action>` 으로 보낸다.
#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    pub action: String,
    pub fields: Vec<FormField>,
    pub submit: String,
    /// 취소 버튼 링크
    pub cancel: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FormField {
    pub name: String,
    pub label: String,
    pub kind: FieldKind,
    pub value: String,
    pub required: bool,
    pub help: Option<String>,
    pub placeholder: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FieldKind {
    Text,
    Date,
    /// 여러 줄. 숫자는 줄 수.
    TextArea(u32),
    /// 고정 폭 글꼴의 여러 줄 (Markdown, 명령어)
    Code(u32),
    /// 보기 목록에서 고르거나 직접 입력
    Suggest(Vec<String>),
    Select(Vec<(String, String)>),
    Hidden,
    /// 체크 상자 (1.2). 켜져 있으면 `value` 가 "1", 보낼 때도 켜져 있으면 "1" 이 간다.
    Checkbox,
    /// 묶음 시작 (1.4). 이 칸부터 다음 묶음 전까지를 접고 펴는 토글로 묶는다. 제목은 `label`, 값은 보내지 않는다.
    /// `true` 면 처음에 펼쳐 둔다. 안의 칸에 내용이 있으면 제목 옆에 '작성됨'이 보인다.
    Group(bool),
    /// 묶음 안의 작은 묶음 (1.6). 바로 앞 `Group` 안에 들어가며, 다음 `SubGroup`·`Group` 전까지를 접고 편다.
    /// `true` 면 처음에 펼쳐 둔다.
    SubGroup(bool),
    /// 직접 입력하면서 아래에 일치하는 선택지가 걸러져 보이는 칸 (1.4). 목록에 없는 값도 그대로 쓸 수 있다.
    /// `multi` 면 쉼표로 여러 개 (태그).
    Choices { options: Vec<String>, multi: bool },
    /// 양식 아래에 놓이는 또 하나의 보내기 버튼 (1.5). 누르면 `name=value` 가 함께 간다. 글자는 `label`.
    Submit(String),
}

impl FormField {
    pub fn new(name: &str, label: &str, kind: FieldKind) -> Self {
        Self {
            name: name.into(),
            label: label.into(),
            kind,
            value: String::new(),
            required: false,
            help: None,
            placeholder: None,
        }
    }
    pub fn value(mut self, v: impl Into<String>) -> Self {
        self.value = v.into();
        self
    }
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }
    pub fn help(mut self, h: impl Into<String>) -> Self {
        self.help = Some(h.into());
        self
    }
    pub fn placeholder(mut self, p: impl Into<String>) -> Self {
        self.placeholder = Some(p.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageView {
    pub title: String,
    pub blocks: Vec<Block>,
}

pub type Params = BTreeMap<String, String>;

pub trait DashboardCardProvider: Send + Sync {
    fn card(&self, q: &dyn Query) -> Result<Card, QueryError>;
}

pub trait PageProvider: Send + Sync {
    fn render(&self, q: &dyn Query, params: &Params) -> Result<PageView, QueryError>;
}

// ---------------------------------------------------------------------------
// 원본 쓰기 (1.1)
// ---------------------------------------------------------------------------

/// 파일 버전. 읽을 때 받은 값을 쓸 때 돌려주면, 그사이 다른 곳에서 바뀐 경우 쓰기를 거절한다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileVersion(pub String);

#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error("원본을 찾을 수 없음: {0}")]
    NoSource(String),
    #[error("허용되지 않는 경로: {0}")]
    BadPath(String),
    #[error("이미 같은 이름의 파일이 있음: {0}")]
    AlreadyExists(String),
    #[error("파일이 없음: {0}")]
    NotFound(String),
    #[error("그사이 다른 곳에서 파일이 바뀌었음: {0}")]
    Conflict(String),
    #[error("다른 곳에서 파일을 열고 있음 (Excel 등): {0}")]
    Locked(String),
    #[error("쓰기 실패: {0}")]
    Io(String),
}

/// 원본 정보 (쓰기용).
#[derive(Debug, Clone, PartialEq)]
pub struct WritableSource {
    pub id: String,
    pub adapter: String,
    pub options: BTreeMap<String, String>,
}

/// 플러그인이 원본 파일을 쓰는 유일한 통로. 코어가 경로 검사, 백업, 충돌 확인, 기록을 맡는다.
pub trait SourceWriter: Send + Sync {
    fn sources(&self) -> Vec<WritableSource>;
    /// 원본 안의 폴더 목록 (숨김 폴더 제외, `/` 구분).
    fn folders(&self, source_id: &str) -> Result<Vec<String>, WriteError>;
    fn exists(&self, source_id: &str, rel_path: &str) -> Result<bool, WriteError>;
    fn read(&self, source_id: &str, rel_path: &str) -> Result<(Vec<u8>, FileVersion), WriteError>;
    /// `expected = None` 이면 새 파일 만들기(있으면 거절), `Some` 이면 그 버전일 때만 덮어쓰기(덮어쓰기 전 백업).
    fn write(
        &self,
        source_id: &str,
        rel_path: &str,
        content: &[u8],
        expected: Option<&FileVersion>,
    ) -> Result<FileVersion, WriteError>;
}

pub struct ActionCtx<'a> {
    pub query: &'a dyn Query,
    pub writer: &'a dyn SourceWriter,
    /// 설정 '선택지 관리'의 칸별 선택지 (1.4). 키 예: category, os, model, customer, tags
    pub choices: &'a BTreeMap<String, Vec<String>>,
    /// 문서 문장 다듬기 (1.5). 설정에서 켜지 않았으면 None.
    pub polisher: Option<&'a dyn TextPolisher>,
}

/// 문서 본문(Markdown)의 문장과 구성을 다듬는다 (1.5). 사실·명령어·코드는 바꾸지 않아야 한다.
/// 서버가 외부 AI(예: Claude API)나 로컬 모델로 구현한다.
pub trait TextPolisher: Send + Sync {
    fn polish(&self, markdown: &str) -> Result<String, String>;
}

pub enum ActionResult {
    /// 저장 성공. 색인을 바로 갱신한 뒤 이 주소로 보낸다.
    Saved { redirect: String },
    /// 입력 오류나 충돌. 이 화면을 다시 보여준다.
    Page(PageView),
}

/// 입력 화면 (`/a/<id>`). GET 은 `render`, POST 는 `submit`.
pub trait ActionProvider: Send + Sync {
    fn render(&self, ctx: &ActionCtx, params: &Params) -> Result<PageView, QueryError>;
    fn submit(&self, ctx: &ActionCtx, form: &Params) -> Result<ActionResult, QueryError>;
}

// ---------------------------------------------------------------------------
// 플러그인과 등록소
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub requires_api: ApiVersion,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MenuItem {
    pub title: String,
    /// 화면 주소. 플러그인 화면은 `/p/<page id>`.
    pub path: String,
    pub order: i32,
    /// 휴대폰 하단 탭에 보일지.
    pub mobile_tab: bool,
}

/// 레코드 종류를 화면에 어떻게 보일지.
#[derive(Debug, Clone, PartialEq)]
pub struct KindInfo {
    pub kind: String,
    pub label: String,
    /// 상세 화면 주소 접두사. `{uid}` 자리에 레코드 uid가 들어간다.
    pub detail_href: String,
    /// 통합 검색 탭에 보일지.
    pub search_tab: bool,
}

#[derive(Default)]
pub struct Registry {
    pub menus: Vec<MenuItem>,
    pub dashboard_cards: Vec<(i32, Box<dyn DashboardCardProvider>)>,
    pub pages: BTreeMap<String, Box<dyn PageProvider>>,
    pub kinds: Vec<KindInfo>,
    pub adapter_factories: Vec<Box<dyn AdapterFactory>>,
    /// 입력 화면 (1.1)
    pub actions: BTreeMap<String, Box<dyn ActionProvider>>,
}

impl Registry {
    pub fn add_menu(&mut self, item: MenuItem) {
        self.menus.push(item);
    }
    pub fn add_dashboard_card(&mut self, order: i32, card: Box<dyn DashboardCardProvider>) {
        self.dashboard_cards.push((order, card));
    }
    pub fn add_page(&mut self, id: impl Into<String>, page: Box<dyn PageProvider>) {
        self.pages.insert(id.into(), page);
    }
    pub fn add_kind(&mut self, info: KindInfo) {
        self.kinds.push(info);
    }
    pub fn add_adapter_factory(&mut self, f: Box<dyn AdapterFactory>) {
        self.adapter_factories.push(f);
    }
    pub fn add_action(&mut self, id: impl Into<String>, a: Box<dyn ActionProvider>) {
        self.actions.insert(id.into(), a);
    }
    pub fn kind(&self, kind: &str) -> Option<&KindInfo> {
        self.kinds.iter().find(|k| k.kind == kind)
    }
}

pub trait Plugin: Send + Sync {
    fn manifest(&self) -> Manifest;
    fn register(&self, reg: &mut Registry);
}

// ---------------------------------------------------------------------------
// 화면용 도우미
// ---------------------------------------------------------------------------

/// "3분 전", "2일 전" 같은 상대 시간. 시간대와 무관하게 읽힌다.
pub fn relative_time(ts: i64, now: i64) -> String {
    let d = (now - ts).max(0);
    match d {
        0..=59 => "방금".into(),
        60..=3599 => format!("{}분 전", d / 60),
        3600..=86_399 => format!("{}시간 전", d / 3600),
        86_400..=2_591_999 => format!("{}일 전", d / 86_400),
        2_592_000..=31_535_999 => format!("{}개월 전", d / 2_592_000),
        _ => format!("{}년 전", d / 31_536_000),
    }
}

/// 현재 시각 (UNIX 초).
pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// URL 쿼리 값 인코딩.
pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_compat() {
        let core = ApiVersion { major: 1, minor: 5 };
        assert!(core.satisfies(ApiVersion { major: 1, minor: 0 }));
        assert!(core.satisfies(ApiVersion { major: 1, minor: 5 }));
        assert!(!core.satisfies(ApiVersion { major: 1, minor: 6 }));
        assert!(!core.satisfies(ApiVersion { major: 2, minor: 0 }));
    }

    #[test]
    fn helpers() {
        assert_eq!(relative_time(100, 100), "방금");
        assert_eq!(relative_time(0, 7200), "2시간 전");
        assert_eq!(relative_time(0, 3 * 86_400), "3일 전");
        assert_eq!(url_encode("doc:a b/한"), "doc%3Aa%20b%2F%ED%95%9C");
    }
}
