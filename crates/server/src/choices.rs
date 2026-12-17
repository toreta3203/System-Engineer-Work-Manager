//! 선택지 관리: 문서 작성 화면의 분류·OS/버전·장비(모델)·고객사·태그 칸에 보일 선택지.
//!
//! 설정 화면에서 칸별로 더하고 뺀다. `data_dir/choices.json` 에 저장한다 (비밀 아님).
//! 파일에 없는 칸은 기본 선택지를 쓴다. 이미 색인된 값(캘린더·Excel·문서)은 작성 화면에서 따로 함께 보여 준다.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::RwLock;

use ewm_plugin_authoring::{default_choices, CHOICE_FIELDS};

pub const MAX_LEN: usize = 60;
pub const MAX_PER_FIELD: usize = 200;

pub struct Choices {
    path: PathBuf,
    map: RwLock<BTreeMap<String, Vec<String>>>,
}

impl Choices {
    pub fn new(data_dir: &std::path::Path) -> Self {
        let path = data_dir.join("choices.json");
        let mut map = default_choices();
        if let Ok(text) = std::fs::read_to_string(&path) {
            match serde_json::from_str::<BTreeMap<String, Vec<String>>>(&text) {
                Ok(saved) => {
                    for (k, v) in saved {
                        if map.contains_key(&k) {
                            map.insert(k, v);
                        }
                    }
                }
                Err(e) => tracing::warn!("선택지 파일을 읽지 못하였습니다 (기본값 사용): {e}"),
            }
        }
        Self { path, map: RwLock::new(map) }
    }

    pub fn snapshot(&self) -> BTreeMap<String, Vec<String>> {
        self.map.read().unwrap().clone()
    }

    fn save(&self, map: &BTreeMap<String, Vec<String>>) -> Result<(), String> {
        let text = serde_json::to_string_pretty(map).map_err(|e| e.to_string())?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }

    fn check_field(field: &str) -> Result<&'static str, String> {
        CHOICE_FIELDS.iter().find(|(k, _)| *k == field).map(|(_, l)| *l).ok_or_else(|| "알 수 없는 항목입니다.".to_string())
    }

    /// 선택지 더하기. 쉼표로 여러 개를 한 번에 넣을 수 있다.
    pub fn add(&self, field: &str, value: &str) -> Result<String, String> {
        let label = Self::check_field(field)?;
        let mut map = self.map.write().unwrap();
        let list = map.entry(field.to_string()).or_default();
        let mut added = Vec::new();
        for v in value.split(',').map(|v| v.split_whitespace().collect::<Vec<_>>().join(" ")) {
            let v = if field == "tags" { v.trim_start_matches('#').replace(' ', "-") } else { v };
            if v.is_empty() {
                continue;
            }
            if v.chars().count() > MAX_LEN || v.chars().any(char::is_control) {
                return Err(format!("선택지는 {MAX_LEN}자 이내로 입력하십시오."));
            }
            if list.iter().any(|o| o.eq_ignore_ascii_case(&v)) {
                continue;
            }
            if list.len() >= MAX_PER_FIELD {
                return Err(format!("한 항목에 최대 {MAX_PER_FIELD}개까지 등록할 수 있습니다."));
            }
            list.push(v.clone());
            added.push(v);
        }
        if added.is_empty() {
            return Ok(format!("{label}: 추가할 새 선택지가 없습니다 (이미 등록되었거나 비어 있음)"));
        }
        let snapshot = map.clone();
        drop(map);
        self.save(&snapshot)?;
        Ok(format!("{label}에 '{}'을(를) 추가하였습니다", added.join(", ")))
    }

    pub fn remove(&self, field: &str, value: &str) -> Result<String, String> {
        let label = Self::check_field(field)?;
        let mut map = self.map.write().unwrap();
        let list = map.entry(field.to_string()).or_default();
        let before = list.len();
        list.retain(|o| o != value);
        if list.len() == before {
            return Ok(format!("{label}에 '{value}' 선택지가 없습니다"));
        }
        let snapshot = map.clone();
        drop(map);
        self.save(&snapshot)?;
        Ok(format!("{label}에서 '{value}'을(를) 삭제하였습니다"))
    }

    /// 칸을 기본 선택지로 되돌린다.
    pub fn reset(&self, field: &str) -> Result<String, String> {
        let label = Self::check_field(field)?;
        let mut map = self.map.write().unwrap();
        map.insert(field.to_string(), default_choices().remove(field).unwrap_or_default());
        let snapshot = map.clone();
        drop(map);
        self.save(&snapshot)?;
        Ok(format!("{label} 선택지를 기본값으로 복원하였습니다"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_remove_persist() {
        let dir = tempfile::tempdir().unwrap();
        let c = Choices::new(dir.path());
        assert!(c.snapshot()["os"].contains(&"RHEL 9.6".to_string()));
        assert!(c.add("os", " RHEL  10.0 , rhel 9.6,").unwrap().contains("RHEL 10.0"));
        assert!(c.add("tags", "#보안 패치").unwrap().contains("보안-패치"));
        assert!(c.add("nope", "x").is_err());
        assert!(c.add("model", &"가".repeat(61)).is_err());
        c.remove("os", "Rocky 9").unwrap();
        let again = Choices::new(dir.path());
        let os = &again.snapshot()["os"];
        assert!(os.contains(&"RHEL 10.0".to_string()) && !os.contains(&"Rocky 9".to_string()));
        assert_eq!(os.iter().filter(|o| o.eq_ignore_ascii_case("rhel 9.6")).count(), 1);
        again.reset("os").unwrap();
        assert!(again.snapshot()["os"].contains(&"Rocky 9".to_string()));
    }
}
