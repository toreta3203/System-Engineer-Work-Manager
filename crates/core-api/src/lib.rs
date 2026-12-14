//! 코어 API: 플러그인과 어댑터가 의존하는 유일한 crate.
//!
//! 규칙
//! - 기능은 추가만 한다(마이너 버전 증가). 기존 타입·함수를 바꾸거나 지우면 메이저 버전을 올린다.
//! - 플러그인은 `Manifest::requires_api`로 필요한 버전을 밝히고, 코어는 맞지 않는 플러그인을 켜지 않는다.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// 현재 코어 API 버전 (major, minor).
pub const CORE_API_VERSION: ApiVersion = ApiVersion { major: 1, minor: 0 };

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
        let core = ApiVersion { major: 1, minor: 2 };
        assert!(core.satisfies(ApiVersion { major: 1, minor: 0 }));
        assert!(core.satisfies(ApiVersion { major: 1, minor: 2 }));
        assert!(!core.satisfies(ApiVersion { major: 1, minor: 3 }));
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
