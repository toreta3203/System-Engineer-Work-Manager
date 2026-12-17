//! Obsidian 어댑터: Markdown 문서 하나를 레코드 여러 개로 바꾼다.
//!
//! - 문서 → `kind = "doc"` 레코드 하나. uid는 `doc:<vault 기준 경로>`.
//!   작업 문서 폴더(options `work_folder`, 기본 `작업 기록/`) 안의 문서는 `kind = "workdoc"` (uid 형식은 같음).
//!   본문의 체크 항목(`- [ ]`, `- [x]`) 수를 `_tasks_total`, `_tasks_done` 필드로 넣는다.
//! - 문서 안 코드 블록 → `kind = "command"` 레코드. uid는 `doc:<경로>#cmd<번호>`.
//! - Properties(앞머리 YAML) → 제목·태그·필드. 템플릿이 정해지면 속성 이름만 맞추면 된다.
//! - `[[위키링크]]` → 연결(`links`). 같은 이름 파일이 vault에 있을 때만 연결한다.
//!
//! 원본 파일은 읽기만 한다.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant, UNIX_EPOCH};

use ewm_core_api::{Adapter, AdapterError, AdapterFactory, Link, Record, SourceContext, SourceRef};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};

pub const ADAPTER_NAME: &str = "obsidian";

/// URL 쿼리 값으로 쓸 때 인코딩할 문자.
const QUERY_VALUE: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');

pub struct ObsidianFactory;

impl AdapterFactory for ObsidianFactory {
    fn name(&self) -> &str {
        ADAPTER_NAME
    }
    fn create(&self) -> Box<dyn Adapter> {
        Box::new(ObsidianAdapter::default())
    }
}

#[derive(Default)]
pub struct ObsidianAdapter {
    /// 파일 이름(소문자, 확장자 없음) → vault 기준 경로. 위키링크 연결용. 잠시 캐시한다.
    names: Mutex<Option<NameCache>>,
}

/// (만든 시각, vault 루트, 이름 → 경로)
type NameCache = (Instant, std::path::PathBuf, HashMap<String, String>);

const NAME_CACHE_TTL: Duration = Duration::from_secs(20);

impl ObsidianAdapter {
    fn resolve_link(&self, root: &Path, target: &str) -> Option<String> {
        let target = nfc(target.trim());
        let target = target.as_str();
        if target.is_empty() {
            return None;
        }
        let with_ext = if target.to_lowercase().ends_with(".md") { target.to_string() } else { format!("{target}.md") };
        if target.contains('/') {
            return root.join(&with_ext).is_file().then_some(with_ext);
        }
        let mut guard = self.names.lock().unwrap();
        let stale = match &*guard {
            Some((t, r, _)) => t.elapsed() > NAME_CACHE_TTL || r != root,
            None => true,
        };
        if stale {
            *guard = Some((Instant::now(), root.to_path_buf(), scan_names(root)));
        }
        let key = with_ext[..with_ext.len() - 3].to_lowercase();
        guard.as_ref().and_then(|(_, _, m)| m.get(&key).cloned())
    }
}

fn scan_names(root: &Path) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for e in walkdir::WalkDir::new(root)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'))
        .flatten()
    {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "md") {
            if let (Some(stem), Ok(rel)) = (p.file_stem(), p.strip_prefix(root)) {
                m.entry(nfc(&stem.to_string_lossy()).to_lowercase()).or_insert_with(|| rel_string(rel));
            }
        }
    }
    m
}

impl Adapter for ObsidianAdapter {
    fn name(&self) -> &str {
        ADAPTER_NAME
    }

    fn accepts(&self, rel_path: &Path) -> bool {
        rel_path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"))
    }

    fn read(&self, ctx: &SourceContext, rel_path: &Path) -> Result<Vec<Record>, AdapterError> {
        let full = ctx.root.join(rel_path);
        let raw = std::fs::read(&full)?;
        let text = String::from_utf8_lossy(&raw).replace("\r\n", "\n");
        let updated_at = std::fs::metadata(&full)?
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let path = rel_string(rel_path);
        let vault_name = ctx.options.get("vault_name").cloned().unwrap_or_else(|| {
            ctx.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        });
        let mut parsed = parse_document(&text, &path);
        let doc_uid = format!("doc:{path}");

        let mut fields = parsed.fields;
        fields.insert("open_url".into(), obsidian_url(&vault_name, &path));
        fields.insert("folder".into(), path.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default());
        // 화면에 보일 속성 이름 (설정 doc_properties = "customer=고객사, …")
        if let Some(l) = ctx.options.get("doc_properties").filter(|l| l.contains('=')) {
            fields.insert("_labels".into(), l.clone());
        }

        let mut links: Vec<Link> = Vec::new();
        for target in &parsed.wikilinks {
            if let Some(p) = self.resolve_link(&ctx.root, target) {
                let to_uid = format!("doc:{p}");
                if to_uid != doc_uid && !links.iter().any(|l| l.to_uid == to_uid) {
                    links.push(Link { to_uid, relation: "wikilink".into() });
                }
            }
        }

        let source = |location: Option<String>| SourceRef { source_id: ctx.source_id.clone(), path: path.clone(), location };
        let (done, total) = task_counts(&parsed.body);
        if total > 0 {
            fields.insert("_tasks_total".into(), total.to_string());
            fields.insert("_tasks_done".into(), done.to_string());
        }
        let work_folder = ctx.options.get("work_folder").map(String::as_str).unwrap_or(DEFAULT_WORK_FOLDER);
        let doc_kind = if is_in_folder(&path, work_folder) { "workdoc" } else { "doc" };
        // 작업 문서는 파일 이름("[고객사] 작업명_작업일")을 제목으로 보여 준다 (Obsidian 과 같은 이름)
        if doc_kind == "workdoc" {
            if let Some(stem) = std::path::Path::new(&path).file_stem().and_then(|s| s.to_str()).filter(|s| !s.trim().is_empty()) {
                parsed.title = stem.to_string();
            }
        }

        let mut out = Vec::with_capacity(1 + parsed.code_blocks.len());
        for (i, cb) in parsed.code_blocks.drain(..).enumerate() {
            let n = i + 1;
            let mut f = BTreeMap::new();
            f.insert("doc_title".into(), parsed.title.clone());
            f.insert("doc_uid".into(), doc_uid.clone());
            if !cb.lang.is_empty() {
                f.insert("lang".into(), cb.lang.clone());
            }
            if let Some(s) = &cb.section {
                f.insert("section".into(), s.clone());
            }
            out.push(Record {
                uid: format!("{doc_uid}#cmd{n}"),
                kind: "command".into(),
                title: command_title(&cb),
                body: cb.code,
                tags: parsed.tags.clone(),
                fields: f,
                links: vec![Link { to_uid: doc_uid.clone(), relation: "in_doc".into() }],
                source: source(Some(format!("code:{n}"))),
                updated_at,
            });
        }
        out.insert(
            0,
            Record {
                uid: doc_uid,
                kind: doc_kind.into(),
                title: parsed.title,
                body: parsed.body,
                tags: parsed.tags,
                fields,
                links,
                source: source(None),
                updated_at,
            },
        );
        Ok(out)
    }
}

/// 작업 문서 폴더 기본값 (options `work_folder` 로 바꿀 수 있고, 비우면 작업 문서를 따로 두지 않는다).
pub const DEFAULT_WORK_FOLDER: &str = "작업 기록/";

/// `path` 가 `folder` (끝의 `/` 는 있어도 없어도 됨) 안에 있는가. 폴더가 비어 있으면 false.
pub fn is_in_folder(path: &str, folder: &str) -> bool {
    let f = nfc(folder.trim().trim_matches('/'));
    !f.is_empty() && nfc(path).starts_with(&format!("{f}/"))
}

/// 본문의 체크 항목 (완료 수, 전체 수). 코드 블록 안은 세지 않는다.
pub fn task_counts(body: &str) -> (usize, usize) {
    let mut fence: Option<String> = None;
    let (mut done, mut total) = (0, 0);
    for line in body.lines() {
        if let Some(f) = &fence {
            if line.trim_start().starts_with(f.as_str()) {
                fence = None;
            }
            continue;
        }
        if let Some(f) = fence_start(line) {
            fence = Some(f);
            continue;
        }
        match task_state(line) {
            Some(true) => {
                done += 1;
                total += 1;
            }
            Some(false) => total += 1,
            None => {}
        }
    }
    (done, total)
}

/// 체크 항목 줄이면 Some(완료 여부).
pub fn task_state(line: &str) -> Option<bool> {
    let t = line.trim_start();
    let rest = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).or_else(|| t.strip_prefix("+ ")).or_else(|| {
        let digits = t.chars().take_while(char::is_ascii_digit).count();
        (digits > 0).then(|| &t[digits..]).and_then(|r| r.strip_prefix(". ").or_else(|| r.strip_prefix(") ")))
    })?;
    let rest = rest.trim_start_matches(' ').strip_prefix('[')?;
    let mut ch = rest.chars();
    let mark = ch.next()?;
    if ch.next()? != ']' {
        return None;
    }
    match mark {
        ' ' => Some(false),
        'x' | 'X' => Some(true),
        _ => None,
    }
}

fn command_title(cb: &CodeBlock) -> String {
    let first = cb.code.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let first = first.trim_start_matches("$ ").trim_start_matches("# ");
    let mut t: String = first.chars().take(80).collect();
    if first.chars().count() > 80 {
        t.push('…');
    }
    if t.is_empty() {
        cb.section.clone().unwrap_or_else(|| "(빈 코드 블록)".into())
    } else {
        t
    }
}

pub fn obsidian_url(vault: &str, path: &str) -> String {
    let file = path.strip_suffix(".md").unwrap_or(path);
    format!(
        "obsidian://open?vault={}&file={}",
        utf8_percent_encode(vault, QUERY_VALUE),
        utf8_percent_encode(file, QUERY_VALUE)
    )
}

/// vault 기준 경로. 한글 이름은 NFC로 맞춘다 (macOS·OneDrive는 자모를 나눈 NFD로 저장하기도 해서
/// 링크·주소·검색에서 같은 이름이 다르게 보이지 않게). 실제 파일 이름은 바꾸지 않는다
/// (macOS 파일 시스템은 두 방식을 같은 파일로 열어 준다).
fn rel_string(p: &Path) -> String {
    nfc(&p.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
}

pub fn nfc(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    s.nfc().collect()
}

// ---------------------------------------------------------------------------
// Markdown 해석 (필요한 부분만)
// ---------------------------------------------------------------------------

#[derive(Debug, Default, PartialEq)]
pub struct CodeBlock {
    pub lang: String,
    pub code: String,
    /// 코드 블록이 속한 가장 가까운 제목.
    pub section: Option<String>,
}

#[derive(Debug, Default)]
pub struct ParsedDoc {
    pub title: String,
    /// Properties를 뺀 본문.
    pub body: String,
    pub tags: Vec<String>,
    pub fields: BTreeMap<String, String>,
    pub code_blocks: Vec<CodeBlock>,
    pub wikilinks: Vec<String>,
}

/// 앞머리 Properties와 본문을 나눈다.
fn split_front_matter(text: &str) -> (Option<&str>, &str) {
    let Some(rest) = text.strip_prefix("---\n") else { return (None, text) };
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" || line.trim_end() == "..." {
            return (Some(&rest[..offset]), &rest[offset + line.len()..]);
        }
        offset += line.len();
    }
    (None, text)
}

pub fn parse_document(text: &str, path: &str) -> ParsedDoc {
    let (fm, body) = split_front_matter(text);
    let mut doc = ParsedDoc { body: body.trim_start_matches('\n').to_string(), ..Default::default() };
    let mut prop_title = None;

    if let Some(fm) = fm {
        match serde_yaml::from_str::<serde_yaml::Value>(fm) {
            Ok(serde_yaml::Value::Mapping(map)) => {
                for (k, v) in map {
                    let Some(key) = k.as_str().map(str::to_string) else { continue };
                    match key.to_lowercase().as_str() {
                        "tags" | "tag" => doc.tags.extend(yaml_list(&v)),
                        "title" => prop_title = yaml_scalar(&v),
                        _ => {
                            let val = match &v {
                                serde_yaml::Value::Sequence(_) => Some(yaml_list(&v).join(", ")),
                                _ => yaml_scalar(&v),
                            };
                            if let Some(val) = val.filter(|s| !s.is_empty()) {
                                doc.fields.insert(key, val);
                            }
                        }
                    }
                }
            }
            Ok(_) => {}
            Err(e) => {
                doc.fields.insert("properties_error".into(), e.to_string());
            }
        }
    }

    // 본문: 코드 블록, 첫 제목, 인라인 태그, 위키링크
    let mut first_h1 = None;
    let mut section: Option<String> = None;
    let mut in_code: Option<(String, String, String)> = None; // (fence, lang, code)
    for line in doc.body.lines() {
        let trimmed = line.trim_start();
        if let Some((fence, lang, code)) = &mut in_code {
            if trimmed.starts_with(fence.as_str()) && trimmed.trim_end().chars().all(|c| c == fence.chars().next().unwrap()) {
                let code = code.trim_end_matches('\n').to_string();
                doc.code_blocks.push(CodeBlock { lang: lang.clone(), code, section: section.clone() });
                in_code = None;
            } else {
                code.push_str(line);
                code.push('\n');
            }
            continue;
        }
        if let Some(fence) = fence_start(trimmed) {
            let lang = trimmed[fence.len()..].split_whitespace().next().unwrap_or("").to_string();
            in_code = Some((fence, lang, String::new()));
            continue;
        }
        if let Some(h) = heading(trimmed) {
            if h.0 == 1 && first_h1.is_none() {
                first_h1 = Some(h.1.clone());
            }
            section = Some(h.1);
            continue;
        }
        collect_inline(line, &mut doc.tags, &mut doc.wikilinks);
    }
    if let Some((_, lang, code)) = in_code {
        // 닫히지 않은 코드 블록도 살린다.
        doc.code_blocks.push(CodeBlock { lang, code: code.trim_end_matches('\n').to_string(), section });
    }

    let mut seen = std::collections::HashSet::new();
    doc.tags = doc
        .tags
        .into_iter()
        .map(|t| t.trim().trim_start_matches('#').to_string())
        .filter(|t| !t.is_empty() && seen.insert(t.to_lowercase()))
        .collect();

    doc.title = prop_title.filter(|t| !t.trim().is_empty()).or(first_h1).unwrap_or_else(|| {
        let name = path.rsplit('/').next().unwrap_or(path);
        name.strip_suffix(".md").unwrap_or(name).to_string()
    });
    doc
}

fn fence_start(line: &str) -> Option<String> {
    for ch in ['`', '~'] {
        let n = line.chars().take_while(|&c| c == ch).count();
        if n >= 3 {
            return Some(std::iter::repeat_n(ch, n).collect());
        }
    }
    None
}

fn heading(line: &str) -> Option<(usize, String)> {
    let n = line.chars().take_while(|&c| c == '#').count();
    if (1..=6).contains(&n) && line[n..].starts_with(' ') {
        Some((n, line[n..].trim().trim_end_matches('#').trim().to_string()))
    } else {
        None
    }
}

/// 한 줄에서 `#태그` 와 `[[링크]]` 를 모은다. 인라인 코드(`…`) 안은 건너뛴다.
fn collect_inline(line: &str, tags: &mut Vec<String>, links: &mut Vec<String>) {
    let mut outside = String::new();
    let mut in_tick = false;
    for c in line.chars() {
        if c == '`' {
            in_tick = !in_tick;
            outside.push(' ');
        } else if !in_tick {
            outside.push(c);
        }
    }
    let mut rest = outside.as_str();
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else { break };
        let inner = &after[..end];
        let target = inner.split(['|', '#']).next().unwrap_or("").trim();
        if !target.is_empty() {
            links.push(target.to_string());
        }
        rest = &after[end + 2..];
    }
    let chars: Vec<char> = outside.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '#' && (i == 0 || chars[i - 1].is_whitespace()) {
            let tag: String = chars[i + 1..]
                .iter()
                .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '/'))
                .collect();
            // 숫자만 있는 것(#123)은 태그가 아님 (Obsidian 규칙)
            if !tag.is_empty() && !tag.chars().all(|c| c.is_ascii_digit()) {
                i += tag.chars().count();
                tags.push(tag);
            }
        }
        i += 1;
    }
}

fn yaml_scalar(v: &serde_yaml::Value) -> Option<String> {
    match v {
        serde_yaml::Value::String(s) => Some(s.trim().to_string()),
        serde_yaml::Value::Number(n) => Some(n.to_string()),
        serde_yaml::Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn yaml_list(v: &serde_yaml::Value) -> Vec<String> {
    match v {
        serde_yaml::Value::Sequence(items) => items.iter().filter_map(yaml_scalar).collect(),
        serde_yaml::Value::String(s) => s.split([',', ' ']).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect(),
        other => yaml_scalar(other).into_iter().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "---\ntitle: RHEL GRUB 복구\ntags: [linux, rhel]\nvendor: Red Hat\nversion: 9.4\ncustomer:\n  - A사\n  - B사\n---\n# 무시되는 H1\n\n관련: [[NIC Link Down 조치|NIC]] #boot 그리고 `#notatag` #123\n\n## 설정 파일 재생성\n\n```bash\n$ grub2-mkconfig -o /boot/grub2/grub.cfg\n# 주석 줄\n```\n\n~~~\ndracut -f\n~~~\n";

    #[test]
    fn parses_properties_tags_code_and_links() {
        let d = parse_document(DOC, "Linux/GRUB.md");
        assert_eq!(d.title, "RHEL GRUB 복구");
        assert_eq!(d.tags, vec!["linux", "rhel", "boot"]);
        assert_eq!(d.fields["vendor"], "Red Hat");
        assert_eq!(d.fields["version"], "9.4");
        assert_eq!(d.fields["customer"], "A사, B사");
        assert_eq!(d.wikilinks, vec!["NIC Link Down 조치"]);
        assert_eq!(d.code_blocks.len(), 2);
        assert_eq!(d.code_blocks[0].lang, "bash");
        assert_eq!(d.code_blocks[0].section.as_deref(), Some("설정 파일 재생성"));
        assert!(d.code_blocks[0].code.contains("# 주석 줄"));
        assert_eq!(d.code_blocks[1].code, "dracut -f");
        assert!(!d.body.contains("vendor: Red Hat"));
    }

    #[test]
    fn title_falls_back_to_h1_then_filename() {
        assert_eq!(parse_document("# 첫 제목\n본문", "a/b.md").title, "첫 제목");
        assert_eq!(parse_document("본문만", "a/파일 이름.md").title, "파일 이름");
    }

    #[test]
    fn bad_yaml_does_not_fail() {
        let d = parse_document("---\ntitle: [oops\n---\n본문", "x.md");
        assert!(d.fields.contains_key("properties_error"));
        assert_eq!(d.title, "x");
    }

    #[test]
    fn url_is_encoded() {
        assert_eq!(
            obsidian_url("Work Vault", "Linux/GRUB 복구.md"),
            "obsidian://open?vault=Work%20Vault&file=Linux%2FGRUB%20%EB%B3%B5%EA%B5%AC"
        );
    }

    /// macOS·OneDrive 가 자모를 나눠(NFD) 저장한 이름도 NFC 링크로 이어지고, uid 는 NFC
    #[test]
    fn nfd_file_names_link_and_normalize() {
        use unicode_normalization::UnicodeNormalization;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let folder: String = "기술 문서".nfd().collect();
        let welcome: String = "환영합니다!.md".nfd().collect();
        std::fs::create_dir_all(root.join(&folder)).unwrap();
        std::fs::write(root.join(&folder).join(&welcome), "# 환영\n").unwrap();
        std::fs::write(root.join(&folder).join("테스트.md"), "# 테스트\n[[환영합니다!]]\n").unwrap();
        let ctx = SourceContext { source_id: "vault".into(), root: root.to_path_buf(), options: Default::default() };
        let a = ObsidianAdapter::default();
        let rel = std::path::PathBuf::from(&folder).join("테스트.md");
        let recs = a.read(&ctx, &rel).unwrap();
        assert_eq!(recs[0].uid, "doc:기술 문서/테스트.md");
        assert_eq!(recs[0].source.path, "기술 문서/테스트.md");
        assert_eq!(recs[0].links.len(), 1, "자모 분리 이름도 링크로 이어짐");
        assert_eq!(recs[0].links[0].to_uid, "doc:기술 문서/환영합니다!.md");
        let rel = std::path::PathBuf::from(&folder).join(&welcome);
        assert_eq!(a.read(&ctx, &rel).unwrap()[0].uid, "doc:기술 문서/환영합니다!.md");
    }

    #[test]
    fn reads_file_into_records() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("Linux")).unwrap();
        std::fs::create_dir_all(root.join("Network")).unwrap();
        std::fs::write(root.join("Linux/GRUB.md"), DOC).unwrap();
        std::fs::write(root.join("Network/NIC Link Down 조치.md"), "# NIC\n").unwrap();
        let ctx = SourceContext {
            source_id: "vault".into(),
            root: root.to_path_buf(),
            options: [("vault_name".to_string(), "Eng".to_string())].into(),
        };
        let a = ObsidianAdapter::default();
        assert!(a.accepts(Path::new("Linux/GRUB.md")));
        assert!(!a.accepts(Path::new("Linux/img.png")));
        let recs = a.read(&ctx, Path::new("Linux/GRUB.md")).unwrap();
        assert_eq!(recs.len(), 3);
        let doc = &recs[0];
        assert_eq!(doc.uid, "doc:Linux/GRUB.md");
        assert_eq!(doc.fields["folder"], "Linux");
        assert!(doc.fields["open_url"].starts_with("obsidian://open?vault=Eng&file=Linux%2FGRUB"));
        assert_eq!(doc.links[0].to_uid, "doc:Network/NIC Link Down 조치.md");
        let cmd = &recs[1];
        assert_eq!(cmd.uid, "doc:Linux/GRUB.md#cmd1");
        assert_eq!(cmd.kind, "command");
        assert_eq!(cmd.title, "grub2-mkconfig -o /boot/grub2/grub.cfg");
        assert_eq!(cmd.fields["doc_title"], "RHEL GRUB 복구");
        assert_eq!(cmd.links[0].relation, "in_doc");
    }

    #[test]
    fn counts_tasks_outside_code() {
        let body = "- [ ] a\n- [x] b\n* [X] c\n1. [ ] d\n```\n- [ ] in code\n```\n- 보통 항목\n- [?] 아님\n";
        assert_eq!(task_counts(body), (2, 4));
        assert_eq!(task_state("  - [x] 들여쓴 항목"), Some(true));
        assert_eq!(task_state("- []"), None);
    }

    #[test]
    fn work_folder_marks_workdoc() {
        assert!(is_in_folder("작업 기록/2026/a.md", "작업 기록/"));
        assert!(is_in_folder("작업 기록/a.md", "작업 기록"));
        assert!(!is_in_folder("작업 기록 old/a.md", "작업 기록/"));
        assert!(!is_in_folder("a.md", ""));
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("작업 기록")).unwrap();
        std::fs::write(dir.path().join("작업 기록/w.md"), "# W\n- [x] 하나\n- [ ] 둘\n").unwrap();
        let ctx = SourceContext { source_id: "vault".into(), root: dir.path().to_path_buf(), options: Default::default() };
        let recs = ObsidianAdapter::default().read(&ctx, Path::new("작업 기록/w.md")).unwrap();
        assert_eq!(recs[0].kind, "workdoc");
        assert_eq!(recs[0].title, "w"); // 작업 문서는 파일 이름이 제목
        assert_eq!(recs[0].fields["_tasks_done"], "1");
        assert_eq!(recs[0].fields["_tasks_total"], "2");
    }
}
