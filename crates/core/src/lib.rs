//! 코어 엔진.
//!
//! - [`config`]: TOML 설정 읽기
//! - [`store`]: 검색 DB(SQLite FTS5, trigram). 원본에서 언제든 다시 만들 수 있는 파생 데이터
//! - [`indexer`]: 원본 폴더를 훑어 바뀐 파일만 어댑터로 읽어 검색 DB에 반영
//! - [`plugins`]: 플러그인 버전 확인, 켜기·끄기, 오류 격리
//! - [`events`]: 플러그인에 알리는 이벤트

pub mod config;
pub mod events;
pub mod indexer;
pub mod plugins;
pub mod store;
pub mod writer;

pub use config::Config;
pub use store::Store;
