//! 파일·폴더 이름으로 분류한다. 규칙은 모두 규칙 파일(`config`)에서 온다.

use crate::config::{
    Condition, CustomerCond, KeywordRule, Layout, ReviewStage, RulesFile, Target,
};
use anyhow::{Context, Result};
use serde::Serialize;
use std::{collections::BTreeMap, fs, path::Path};
use unicode_normalization::UnicodeNormalization;

/// 실제로 분류에 쓰는 규칙 (보정·기본값까지 적용된 상태).
#[derive(Debug, Clone)]
pub struct Rules {
    pub file: RulesFile,
    pub layout: Layout,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum Decision {
    Move {
        folder: String,
        reason: String,
    },
    Review {
        reason: String,
        /// 등록되지 않은 고객사 후보 (파일명 패턴에서 추정)
        hint: Option<String>,
    },
    Skip {
        reason: String,
    },
}

/// 분류할 항목.
#[derive(Debug, Clone, Copy)]
pub struct Item<'a> {
    pub name: &'a str,
    pub directory: bool,
    /// OneDrive 최상위 항목인지
    pub at_root: bool,
}

impl Rules {
    pub fn load(path: &Path) -> Result<Self> {
        let text =
            fs::read_to_string(path).with_context(|| format!("규칙 읽기: {}", path.display()))?;
        Self::from_file(&RulesFile::parse(&text)?)
    }

    pub fn from_file(file: &RulesFile) -> Result<Self> {
        file.validate()?;
        let (file, layout) = file.effective();
        file.validate()?;
        Ok(Self { file, layout })
    }

    pub fn customer_names(&self) -> impl Iterator<Item = &str> {
        self.file.customer_rules.iter().map(|rule| rule.name.as_str())
    }

    pub fn tech_names(&self) -> impl Iterator<Item = &str> {
        self.file.technology_rules.iter().map(|rule| rule.name.as_str())
    }

    /// 예전 호출 형태 (Inbox 항목).
    pub fn classify(&self, name: &str, directory: bool) -> Decision {
        self.classify_item(Item {
            name,
            directory,
            at_root: false,
        })
    }

    pub fn classify_item(&self, item: Item) -> Decision {
        let l = &self.layout;
        let name = item.name;
        if name.starts_with('.') || name.starts_with("~$") {
            return skip("숨김 또는 임시 항목");
        }
        let extension = (!item.directory)
            .then(|| Path::new(name).extension())
            .flatten()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if l.ignored_extensions
            .iter()
            .any(|e| e.eq_ignore_ascii_case(&extension))
            || name.eq_ignore_ascii_case("desktop.ini")
        {
            return skip("임시 파일, 바로가기 또는 시스템 파일");
        }
        let stem = if item.directory {
            name
        } else {
            Path::new(name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(name)
        };
        let label = normalize(stem);
        let full = normalize(name);
        let customers = candidates(&self.file.customer_rules, &label, &[], &[], false);
        let ctx = Ctx {
            item,
            label: &label,
            full: &full,
            extension: &extension,
            has_customer: !customers.is_empty(),
        };

        for rule in l.review_rules.iter().filter(|r| r.stage == ReviewStage::BeforeRoutes) {
            if ctx.matches(&rule.when, true) {
                return review(&rule.reason, None);
            }
        }
        for rule in &l.route_rules {
            if ctx.matches(&rule.when, false) {
                return route(&rule.folder, &rule.reason);
            }
        }

        if let [(customer, _)] = customers.as_slice() {
            let document = if item.directory {
                l.customer_folder_doc_type.clone()
            } else {
                self.document_type(&label)
            };
            return route(
                &format!("{}/{customer}/{document}", l.customer_root),
                "고객사 이름·문서 유형 일치",
            );
        }
        if customers.len() > 1 {
            return review(
                &format!("고객사 중복 일치: {}", candidate_names(&customers)),
                None,
            );
        }
        for rule in l.review_rules.iter().filter(|r| r.stage == ReviewStage::AfterCustomer) {
            if ctx.matches(&rule.when, true) {
                return review(&rule.reason, None);
            }
        }

        let technology = candidates(
            &self.file.technology_rules,
            &label,
            &l.tech_weak_keywords,
            &l.tech_ignored_keywords,
            true,
        );
        let vendors: Vec<_> = technology
            .iter()
            .filter(|(name, _)| {
                l.vendor_tech_rules
                    .iter()
                    .any(|vendor| name.eq_ignore_ascii_case(vendor))
            })
            .cloned()
            .collect();
        if vendors.len() > 1 {
            return review(
                &format!("벤더 중복 일치: {}", candidate_names(&vendors)),
                None,
            );
        }
        if let [(name, _)] = vendors.as_slice() {
            return route(&format!("{}/{name}", l.tech_root), "벤더 또는 제품명 일치");
        }
        match technology.as_slice() {
            [(name, top), (_, second), ..] if top - second >= l.tech_margin => {
                route(&format!("{}/{name}", l.tech_root), "기술 키워드 점수 차이")
            }
            [(name, _)] => route(&format!("{}/{name}", l.tech_root), "기술 키워드 일치"),
            [] => {
                let hint = customer_hint(stem, self);
                let reason = match (&hint, self.document_type(&label)) {
                    (Some(h), doc) if doc != l.customer_default_doc_type => {
                        format!("등록되지 않은 고객사로 보입니다: '{h}' ({doc})")
                    }
                    (Some(h), _) => format!("등록되지 않은 고객사일 수 있습니다: '{h}'"),
                    (None, _) => "확실한 분류 규칙 없음".into(),
                };
                review(&reason, hint)
            }
            _ => review(
                &format!(
                    "기술 후보 점수 차이가 작음: {}",
                    candidate_names(&technology)
                ),
                None,
            ),
        }
    }

    fn document_type(&self, label: &str) -> String {
        for doc in &self.layout.customer_doc_types {
            if has_any(label, &doc.keywords)
                || (doc.use_maintenance_rules
                    && !candidates(&self.file.maintenance_rules, label, &[], &[], false).is_empty())
            {
                return doc.name.clone();
            }
        }
        self.layout.customer_default_doc_type.clone()
    }
}

struct Ctx<'a> {
    item: Item<'a>,
    label: &'a str,
    full: &'a str,
    extension: &'a str,
    has_customer: bool,
}

impl Ctx<'_> {
    fn matches(&self, c: &Condition, version_suffix: bool) -> bool {
        match c.target {
            Target::File if self.item.directory => return false,
            Target::Folder if !self.item.directory => return false,
            _ => {}
        }
        if c.root_only && !self.item.at_root {
            return false;
        }
        match c.customer {
            CustomerCond::None if self.has_customer => return false,
            CustomerCond::Required if !self.has_customer => return false,
            _ => {}
        }
        if !self.item.directory
            && !c.extensions.is_empty()
            && !c.extensions.iter().any(|e| e.eq_ignore_ascii_case(self.extension))
        {
            return false;
        }
        if !c.names.is_empty()
            && !c
                .names
                .iter()
                .any(|n| normalize(n) == self.label || normalize(n) == self.full)
        {
            return false;
        }
        let any = |words: &[String]| {
            words
                .iter()
                .any(|w| contains(self.label, w, version_suffix))
        };
        if !c.keywords.is_empty() && !any(&c.keywords) {
            return false;
        }
        if !c.also_keywords.is_empty() && !any(&c.also_keywords) {
            return false;
        }
        true
    }
}

/// `[회사] 20250307_고객사_내용` 같은 파일명에서 등록되지 않은 고객사 후보를 뽑는다.
fn customer_hint(stem: &str, rules: &Rules) -> Option<String> {
    // macOS 파일 이름은 한글이 자모로 나뉜(NFD) 형태라 먼저 합친다.
    let stem: String = stem.nfc().collect();
    let mut rest = stem.trim();
    // 앞의 [에오스] 같은 꼬리표
    while let Some(after) = rest.strip_prefix('[') {
        rest = after.split_once(']')?.1.trim_start();
    }
    let tokens: Vec<&str> = rest
        .split(|c: char| c == '_' || c == '-' || c.is_whitespace())
        .filter(|t| !t.is_empty())
        .collect();
    let mut iter = tokens.iter().peekable();
    // 날짜 (20250307, 250307, 2025.03.07)
    if let Some(first) = iter.peek()
        && first.chars().filter(|c| c.is_ascii_digit()).count() >= 6
        && first.chars().all(|c| c.is_ascii_digit() || c == '.')
    {
        iter.next();
    }
    let token = iter.next()?;
    let n = token.chars().count();
    let hangul = token.chars().all(|c| ('가'..='힣').contains(&c));
    let upper = token.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && token.chars().any(|c| c.is_ascii_uppercase());
    let looks_like_name = (hangul && (2..=12).contains(&n)) || (upper && (2..=10).contains(&n));
    let label = normalize(token);
    let known_word = rules
        .file
        .technology_rules
        .iter()
        .chain(&rules.file.maintenance_rules)
        .flat_map(|r| &r.keywords)
        .chain(rules.layout.customer_doc_types.iter().flat_map(|d| &d.keywords))
        .any(|k| normalize(k) == label)
        || ["서버", "작업", "보고서", "자료", "문서", "설치", "가이드", "매뉴얼", "정기점검", "점검"]
            .contains(&token);
    (looks_like_name && !known_word && token.parse::<u64>().is_err()).then(|| token.to_string())
}

pub fn normalize(text: &str) -> String {
    let text: String = text.nfkc().flat_map(char::to_lowercase).collect();
    text.split(|c: char| c == '-' || c == '_' || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn contains(label: &str, keyword: &str, version_suffix: bool) -> bool {
    let keyword = normalize(keyword);
    if keyword.is_empty() {
        return false;
    }
    if !keyword.is_ascii() {
        return label.contains(&keyword)
            || label.replace(' ', "").contains(&keyword.replace(' ', ""));
    }
    label.match_indices(&keyword).any(|(start, _)| {
        let before = label[..start].chars().next_back();
        let after = label[start + keyword.len()..].chars().next();
        !before.is_some_and(|c| c.is_ascii_alphanumeric())
            && !after
                .is_some_and(|c| c.is_ascii_alphabetic() || (!version_suffix && c.is_ascii_digit()))
    })
}

fn has_any(label: &str, keywords: &[String]) -> bool {
    keywords
        .iter()
        .any(|keyword| contains(label, keyword, false))
}

fn candidates(
    rules: &[KeywordRule],
    label: &str,
    weak: &[String],
    ignored: &[String],
    technical: bool,
) -> Vec<(String, usize)> {
    let is_in = |list: &[String], word: &str| {
        let w = normalize(word);
        list.iter().any(|x| normalize(x) == w)
    };
    let mut matches = BTreeMap::new();
    for rule in rules {
        let best = rule
            .keywords
            .iter()
            .filter(|word| contains(label, word, technical))
            .filter(|word| !is_in(ignored, word))
            .map(|word| {
                if is_in(weak, word) {
                    10
                } else {
                    20 + (normalize(word).chars().count() * 2).min(30)
                }
            })
            .max();
        if let Some(score) = best {
            let value = matches.entry(rule.name.clone()).or_insert(0);
            *value = (*value).max(score);
        }
    }
    let mut matches: Vec<_> = matches.into_iter().collect();
    matches.sort_by_key(|(name, score)| (std::cmp::Reverse(*score), name.clone()));
    matches
}

fn candidate_names(candidates: &[(String, usize)]) -> String {
    candidates
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn route(folder: &str, reason: &str) -> Decision {
    Decision::Move {
        folder: folder.to_owned(),
        reason: reason.to_owned(),
    }
}

fn review(reason: &str, hint: Option<String>) -> Decision {
    Decision::Review {
        reason: reason.to_owned(),
        hint,
    }
}

fn skip(reason: &str) -> Decision {
    Decision::Skip {
        reason: reason.to_owned(),
    }
}
