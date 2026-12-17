//! OneDrive 자동 분류.
//!
//! - [`config`]   규칙 파일 (PowerShell 과 같이 쓰는 JSON + 정리기 전용 `Organizer` 항목)
//! - [`classify`] 이름으로 분류
//! - [`plan`]     미리보기(디스크를 바꾸지 않음)와 실행
//! - [`journal`]  이동 전 기록, 중단 후 복구
//! - [`runlog`]   사람이 읽는 실행 로그 (OneDrive `98_Logs/OneDrive_정리/YYYY-MM.md`)
//! - [`service`]  대시보드·주기 실행용 기능 (승인 방식, 이력, 규칙 저장)

pub mod backup_cleanup;
pub mod classify;
pub mod config;
pub mod filesystem;
pub mod journal;
pub mod plan;
pub mod runlog;
pub mod service;

pub use classify::{Decision, Rules};
pub use config::RulesFile;
pub use service::{Mode, Service, ServiceConfig, Settings};

#[cfg(test)]
pub(crate) fn test_rules() -> Rules {
    Rules::from_file(
        &RulesFile::parse(
            r#"{"CustomerRules":[{"Name":"SOOP","Keywords":["SOOP"]},{"Name":"KCB","Keywords":["KCB"]},{"Name":"A","Keywords":["ACME"]},{"Name":"B","Keywords":["CONTOSO"]}],"TechnologyRules":[{"Name":"Linux","Keywords":["Linux","KVM"]},{"Name":"VMware","Keywords":["VMware","ESXi"]},{"Name":"Network","Keywords":["Network","NIC"]}],"MaintenanceRules":[{"Name":"MAINTENANCE","Keywords":["정기점검","유지보수"]}]}"#,
        )
        .unwrap(),
    )
    .unwrap()
}

#[cfg(test)]
pub(crate) fn test_guard() -> plan::RouteGuard {
    plan::RouteGuard::new(&test_rules())
}

#[cfg(test)]
mod tests;
