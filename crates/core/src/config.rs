use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Context;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub server: ServerConfig,
    /// 검색 DB 등 프로그램 데이터를 둘 폴더. 동기화 폴더(OneDrive) 밖이어야 한다.
    pub data_dir: PathBuf,
    #[serde(default)]
    pub index: IndexConfig,
    #[serde(default)]
    pub sources: Vec<SourceConfig>,
    #[serde(default)]
    pub plugins: PluginsConfig,
    /// OneDrive 자동 정리 (없으면 메뉴에 설정 안내만 나온다)
    #[serde(default)]
    pub organizer: Option<OrganizerConfig>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OrganizerConfig {
    /// 회사 OneDrive 계정 폴더. 예: ~/Library/CloudStorage/OneDrive-회사
    pub root: PathBuf,
    /// 규칙 파일. 없으면 `root/Powershell/OneDrive_Organizer_Rules.json`
    #[serde(default)]
    pub rules: Option<PathBuf>,
    /// 상태 폴더 (복구 기록, 미리보기, 이력). 없으면 `data_dir/organizer`. OneDrive 밖이어야 한다.
    #[serde(default)]
    pub state_dir: Option<PathBuf>,
}

impl OrganizerConfig {
    pub fn rules_path(&self) -> PathBuf {
        self.rules
            .clone()
            .unwrap_or_else(|| self.root.join("Powershell").join("OneDrive_Organizer_Rules.json"))
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ServerConfig {
    #[serde(default = "default_bind")]
    pub bind: String,
    #[serde(default = "default_port")]
    pub port: u16,
    /// 이 이름으로 온 요청만 받는다 (DNS 바꿔치기 막기). 127.0.0.1·localhost·*.ts.net 은 늘 허용.
    #[serde(default)]
    pub allowed_hosts: Vec<String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self { bind: default_bind(), port: default_port(), allowed_hosts: Vec::new() }
    }
}

fn default_bind() -> String {
    // Tailscale serve가 앞에서 HTTPS로 받아 넘겨주므로 서버는 이 컴퓨터 안에서만 듣는다.
    "127.0.0.1".into()
}
fn default_port() -> u16 {
    8080
}

#[derive(Debug, Clone, Deserialize)]
pub struct IndexConfig {
    /// 원본 폴더를 다시 훑는 주기(초).
    #[serde(default = "default_rescan")]
    pub rescan_seconds: u64,
}

impl Default for IndexConfig {
    fn default() -> Self {
        Self { rescan_seconds: default_rescan() }
    }
}

fn default_rescan() -> u64 {
    30
}

#[derive(Debug, Clone, Deserialize)]
pub struct SourceConfig {
    pub id: String,
    /// 사용할 어댑터 이름. 예: "obsidian"
    pub adapter: String,
    pub path: PathBuf,
    /// 어댑터별 추가 설정. 예: vault_name
    #[serde(default)]
    pub options: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PluginsConfig {
    /// 끌 플러그인 ID 목록.
    #[serde(default)]
    pub disabled: Vec<String>,
}

impl Config {
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("설정 파일을 읽을 수 없음: {}", path.display()))?;
        let mut cfg: Config = toml::from_str(&text)
            .with_context(|| format!("설정 파일 형식 오류: {}", path.display()))?;
        let base = path.parent().unwrap_or(Path::new("."));
        cfg.data_dir = expand(&cfg.data_dir, base);
        for s in &mut cfg.sources {
            s.path = expand(&s.path, base);
        }
        if let Some(o) = &mut cfg.organizer {
            o.root = expand(&o.root, base);
            o.rules = o.rules.as_ref().map(|p| expand(p, base));
            o.state_dir = Some(match &o.state_dir {
                Some(p) => expand(p, base),
                None => cfg.data_dir.join("organizer"),
            });
        }
        Ok(cfg)
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("search.db")
    }
}

/// `~` 를 홈 폴더로, 상대 경로를 설정 파일 기준으로 바꾼다.
fn expand(p: &Path, base: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    if p.is_relative() {
        base.join(p)
    } else {
        p.to_path_buf()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_example_and_resolves_relative_paths() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            r#"
data_dir = "data"
[[sources]]
id = "vault"
adapter = "obsidian"
path = "vault"
options = { vault_name = "Engineering" }
"#,
        )
        .unwrap();
        let cfg = Config::load(&path).unwrap();
        assert_eq!(cfg.server.port, 8080);
        assert_eq!(cfg.server.bind, "127.0.0.1");
        assert_eq!(cfg.data_dir, dir.path().join("data"));
        assert_eq!(cfg.sources[0].path, dir.path().join("vault"));
        assert_eq!(cfg.sources[0].options["vault_name"], "Engineering");
    }
}
