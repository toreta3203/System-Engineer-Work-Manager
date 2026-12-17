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

/// 제품 × 버전 표로 보여 주는 칸 (OS·버전, 장비 모델)
pub const TABLE_FIELDS: &[&str] = &["os", "model", "project"];

/// 프로젝트명은 "고객사|프로젝트" 로 저장한다 (고객사 없이 등록한 것은 프로젝트만)
pub const PROJECT_SEP: char = '|';

/// 표 칸의 값 → (줄 이름, 칸 안 값). 프로젝트명은 (고객사, 프로젝트), 그 밖은 (제품, 버전).
pub fn split_entry(field: &str, v: &str) -> (String, Option<String>) {
    if field == "project" {
        return match v.split_once(PROJECT_SEP) {
            Some((c, p)) => (c.trim().to_string(), Some(p.trim().to_string())),
            None => (String::new(), Some(v.trim().to_string())),
        };
    }
    split_product(v)
}

/// 정렬 방식 (값, 화면 이름)
pub const SORT_MODES: &[(&str, &str)] = &[("name", "이름순"), ("usage", "사용 많은 순"), ("manual", "직접 정렬")];

pub struct Choices {
    path: PathBuf,
    map: RwLock<BTreeMap<String, Vec<String>>>,
    sort_path: PathBuf,
    /// 칸별 정렬 방식 (없으면 이름순)
    sort: RwLock<BTreeMap<String, String>>,
}

/// "RHEL 9.6" → ("RHEL", Some("9.6")), "DL380 Gen11" → ("DL380", Some("Gen11")), "Proxmox VE 8" → ("Proxmox VE", Some("8")).
/// 마지막 낱말이 버전처럼 생기지 않았으면 버전 없는 제품.
pub fn split_product(v: &str) -> (String, Option<String>) {
    let v = v.trim();
    let Some((head, last)) = v.rsplit_once(' ') else { return (v.to_string(), None) };
    let first = last.chars().next().unwrap_or(' ');
    let lower = last.to_ascii_lowercase();
    let prefixed = ["gen", "g", "v", "r"].iter().any(|p| lower.strip_prefix(p).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit())));
    if (first.is_ascii_digit() || prefixed) && !head.trim().is_empty() {
        (head.trim().to_string(), Some(last.to_string()))
    } else {
        (v.to_string(), None)
    }
}

/// 숫자는 숫자로 비교하는 정렬 (9.4 < 9.10, Gen10 < Gen11). 대소문자 무시.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    fn chunks(s: &str) -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = Vec::new();
        for c in s.to_lowercase().chars() {
            let d = c.is_ascii_digit();
            match out.last_mut() {
                Some((kd, t)) if *kd == d => t.push(c),
                _ => out.push((d, c.to_string())),
            }
        }
        out
    }
    let (ca, cb) = (chunks(a), chunks(b));
    for (x, y) in ca.iter().zip(cb.iter()) {
        let o = match (x.0, y.0) {
            (true, true) => {
                let (nx, ny) = (x.1.trim_start_matches('0'), y.1.trim_start_matches('0'));
                nx.len().cmp(&ny.len()).then_with(|| nx.cmp(ny))
            }
            _ => x.1.cmp(&y.1),
        };
        if o != std::cmp::Ordering::Equal {
            return o;
        }
    }
    ca.len().cmp(&cb.len())
}

/// 정렬한 목록. `usage` 는 값(소문자) → 사용 횟수.
pub fn sorted(field: &str, list: &[String], mode: &str, usage: &BTreeMap<String, usize>) -> Vec<String> {
    let mut out = list.to_vec();
    let used = |v: &String| usage.get(&v.to_lowercase()).copied().unwrap_or(0);
    match mode {
        "manual" => {}
        "usage" => out.sort_by(|a, b| used(b).cmp(&used(a)).then_with(|| natural_cmp(a, b))),
        _ if field == "project" => {
            // 고객사 이름순 (미지정은 끝), 프로젝트 이름순
            out.sort_by(|a, b| {
                let (ca, pa) = split_entry(field, a);
                let (cb, pb) = split_entry(field, b);
                ca.is_empty().cmp(&cb.is_empty()).then_with(|| natural_cmp(&ca, &cb)).then_with(|| natural_cmp(&pa.unwrap_or_default(), &pb.unwrap_or_default()))
            });
        }
        _ if TABLE_FIELDS.contains(&field) => {
            // 제품 이름순, 같은 제품의 버전은 최신(큰 버전) 먼저
            out.sort_by(|a, b| {
                let (pa, va) = split_product(a);
                let (pb, vb) = split_product(b);
                natural_cmp(&pa, &pb).then_with(|| natural_cmp(&vb.unwrap_or_default(), &va.unwrap_or_default()))
            });
        }
        _ => out.sort_by(|a, b| natural_cmp(a, b)),
    }
    out
}

/// 표 칸의 목록을 (제품, [(버전, 원래 값)]) 줄로 묶는다. 제품 순서는 목록에서 처음 나온 순서.
pub fn product_rows(field: &str, list: &[String]) -> Vec<(String, Vec<(Option<String>, String)>)> {
    let mut rows: Vec<(String, Vec<(Option<String>, String)>)> = Vec::new();
    for v in list {
        let (p, ver) = split_entry(field, v);
        match rows.iter_mut().find(|(rp, _)| rp.eq_ignore_ascii_case(&p)) {
            Some((_, vs)) => vs.push((ver, v.clone())),
            None => rows.push((p, vec![(ver, v.clone())])),
        }
    }
    rows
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
        let sort_path = data_dir.join("choices_sort.json");
        let sort = std::fs::read_to_string(&sort_path)
            .ok()
            .and_then(|t| serde_json::from_str::<BTreeMap<String, String>>(&t).ok())
            .unwrap_or_default();
        Self { path, map: RwLock::new(map), sort_path, sort: RwLock::new(sort) }
    }

    /// 칸의 정렬 방식 (name, usage, manual)
    pub fn sort_mode(&self, field: &str) -> String {
        self.sort.read().unwrap().get(field).cloned().unwrap_or_else(|| "name".into())
    }

    /// 칸별로 정렬 방식을 적용한 선택지. `usage` 는 칸 → (값 소문자 → 사용 횟수).
    pub fn sorted_snapshot(&self, usage: &BTreeMap<String, BTreeMap<String, usize>>) -> BTreeMap<String, Vec<String>> {
        let empty = BTreeMap::new();
        self.snapshot()
            .into_iter()
            .map(|(k, list)| {
                let mode = self.sort_mode(&k);
                let l = sorted(&k, &list, &mode, usage.get(&k).unwrap_or(&empty));
                (k, l)
            })
            .collect()
    }

    pub fn set_sort(&self, field: &str, mode: &str) -> Result<String, String> {
        let label = Self::check_field(field)?;
        let name = SORT_MODES.iter().find(|(m, _)| *m == mode).map(|(_, n)| *n).ok_or("알 수 없는 정렬 방식입니다.")?;
        let mut sort = self.sort.write().unwrap();
        // 직접 정렬로 바꿀 때는 지금 보이던 순서를 시작 순서로 삼는다 (화면에서 보낸 순서가 있으면 그것)
        sort.insert(field.to_string(), mode.to_string());
        let snapshot = sort.clone();
        drop(sort);
        let text = serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())?;
        let tmp = self.sort_path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.sort_path).map_err(|e| e.to_string())?;
        Ok(format!("{label} 선택지를 '{name}'(으)로 정렬합니다"))
    }

    /// 직접 정렬: 화면에서 끌어 놓은 순서로 저장한다. 목록에 없는 값은 무시하고, 빠진 값은 뒤에 붙인다.
    pub fn set_order(&self, field: &str, order: &[String]) -> Result<String, String> {
        let label = Self::check_field(field)?;
        let mut map = self.map.write().unwrap();
        let list = map.entry(field.to_string()).or_default();
        let mut out: Vec<String> = Vec::with_capacity(list.len());
        for v in order {
            if list.contains(v) && !out.contains(v) {
                out.push(v.clone());
            }
        }
        for v in list.iter() {
            if !out.contains(v) {
                out.push(v.clone());
            }
        }
        *list = out;
        let snapshot = map.clone();
        drop(map);
        self.save(&snapshot)?;
        Ok(format!("{label} 선택지 순서를 저장하였습니다"))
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
    fn project_rows_group_by_customer() {
        let l: Vec<String> = ["공통 점검", "우리은행|망분리", "KCB|차세대", "KCB|DR 훈련"].iter().map(|s| s.to_string()).collect();
        let rows = product_rows("project", &sorted("project", &l, "name", &BTreeMap::new()));
        let names: Vec<&str> = rows.iter().map(|(c, _)| c.as_str()).collect();
        assert_eq!(names, ["KCB", "우리은행", ""], "고객사 이름순, 미지정은 끝");
        assert_eq!(rows[0].1.iter().map(|(p, _)| p.clone().unwrap()).collect::<Vec<_>>(), ["DR 훈련", "차세대"]);
        assert_eq!(rows[2].1[0].1, "공통 점검");
    }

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

    #[test]
    fn product_version_split_and_sort() {
        assert_eq!(split_product("RHEL 9.6"), ("RHEL".into(), Some("9.6".into())));
        assert_eq!(split_product("Windows Server 2022"), ("Windows Server".into(), Some("2022".into())));
        assert_eq!(split_product("DL380 Gen11"), ("DL380".into(), Some("Gen11".into())));
        assert_eq!(split_product("SimpliVity"), ("SimpliVity".into(), None));
        assert_eq!(split_product("Nutanix AHV"), ("Nutanix AHV".into(), None));
        let l: Vec<String> = ["RHEL 8.10", "Rocky 9", "RHEL 9.4", "ESXi 8.0", "RHEL 9.10"].iter().map(|s| s.to_string()).collect();
        assert_eq!(sorted("os", &l, "name", &BTreeMap::new()), vec!["ESXi 8.0", "RHEL 9.10", "RHEL 9.4", "RHEL 8.10", "Rocky 9"]);
        let usage: BTreeMap<String, usize> = [("rocky 9".to_string(), 5), ("rhel 8.10".to_string(), 2)].into();
        assert_eq!(sorted("os", &l, "usage", &usage)[..2], ["Rocky 9".to_string(), "RHEL 8.10".to_string()]);
        assert_eq!(sorted("os", &l, "manual", &usage), l);
        let rows = product_rows("os", &sorted("os", &l, "name", &BTreeMap::new()));
        assert_eq!(rows[1].0, "RHEL");
        assert_eq!(rows[1].1.iter().map(|(v, _)| v.clone().unwrap()).collect::<Vec<_>>(), vec!["9.10", "9.4", "8.10"]);
    }

    #[test]
    fn sort_mode_and_manual_order_persist() {
        let dir = tempfile::tempdir().unwrap();
        let c = Choices::new(dir.path());
        assert_eq!(c.sort_mode("category"), "name");
        c.set_sort("category", "manual").unwrap();
        assert!(c.set_sort("category", "bogus").is_err());
        c.set_order("category", &["매뉴얼".into(), "없는값".into(), "설치".into()]).unwrap();
        let again = Choices::new(dir.path());
        assert_eq!(again.sort_mode("category"), "manual");
        assert_eq!(again.snapshot()["category"][..2], ["매뉴얼".to_string(), "설치".to_string()]);
        assert_eq!(again.snapshot()["category"].len(), 5);
    }
}
