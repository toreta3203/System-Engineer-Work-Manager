//! 작성 플러그인.
//!
//! - `/a/doc-new`  : 기술 문서 새로 쓰기 (속성 + 본문 → Obsidian vault에 .md 파일)
//! - `/a/doc-edit` : 기술 문서 고치기 (파일 전체를 편집, 충돌 확인)
//!
//! 원본 쓰기는 코어의 `SourceWriter` 만 사용한다 (경로 검사·백업·충돌 확인은 코어가 맡음).
//! 문서 속성 목록은 설정에서 바꿀 수 있다: 원본 options 의 `doc_properties = "customer,vendor,model,serial,os"`.

use ewm_core_api::*;

pub struct AuthoringPlugin;

pub const ID: &str = "authoring";

/// 작업문서 양식이 정해지기 전 임시 속성 목록.
pub const DEFAULT_PROPERTIES: &[(&str, &str)] =
    &[("customer", "고객사"), ("vendor", "제조사"), ("model", "모델"), ("serial", "시리얼 넘버"), ("os", "OS / 버전")];

pub const DEFAULT_BODY: &str = "## 작업 목적\n\n\n## 사전 점검\n\n```bash\n\n```\n\n## 작업 절차\n\n\n## 결과 / 확인\n\n";

impl Plugin for AuthoringPlugin {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: ID.into(),
            name: "작성".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            requires_api: ApiVersion { major: 1, minor: 1 },
        }
    }

    fn register(&self, reg: &mut Registry) {
        reg.add_action("doc-new", Box::new(DocNew));
        reg.add_action("doc-edit", Box::new(DocEdit));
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

/// 입력값으로 Markdown 문서(Properties + 본문)를 만든다.
pub fn build_markdown(title: &str, tags: &[String], props: &[(String, String)], date: &str, body: &str) -> String {
    let mut md = String::from("---\n");
    md.push_str(&format!("title: {}\n", yq(title)));
    if !tags.is_empty() {
        md.push_str("tags:\n");
        for t in tags {
            md.push_str(&format!("  - {}\n", yq(t)));
        }
    }
    for (k, v) in props {
        if !v.trim().is_empty() {
            md.push_str(&format!("{k}: {}\n", yq(v.trim())));
        }
    }
    if !date.trim().is_empty() {
        md.push_str(&format!("date: {}\n", date.trim()));
    }
    md.push_str("---\n");
    md.push_str(&format!("# {title}\n\n"));
    md.push_str(body.replace("\r\n", "\n").trim_end());
    md.push('\n');
    md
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

// ---------------------------------------------------------------------------

struct DocNew;

impl DocNew {
    fn form(&self, ctx: &ActionCtx, src: &WritableSource, v: &Params) -> Result<Form, QueryError> {
        let get = |k: &str| v.get(k).cloned().unwrap_or_default();
        let folders = ctx.writer.folders(&src.id).map_err(err)?;
        let mut fields = vec![
            FormField::new("folder", "폴더", FieldKind::Suggest(folders))
                .value(get("folder"))
                .help("목록에서 고르거나 새 폴더 이름을 적으면 만들어져요. 비우면 최상위.")
                .placeholder("예: Linux/RHEL"),
            FormField::new("title", "제목", FieldKind::Text).value(get("title")).required().help("파일 이름으로도 쓰여요."),
            FormField::new("tags", "태그", FieldKind::Text).value(get("tags")).placeholder("예: linux, rhel, patch"),
        ];
        for (k, label) in properties(src) {
            fields.push(FormField::new(&format!("prop_{k}"), &label, FieldKind::Text).value(get(&format!("prop_{k}"))));
        }
        fields.push(FormField::new("date", "작업일", FieldKind::Date).value(get("date")));
        let body = v.get("body").cloned().unwrap_or_else(|| DEFAULT_BODY.to_string());
        fields.push(
            FormField::new("body", "본문 (Markdown)", FieldKind::Code(18))
                .value(body)
                .help("명령어는 ``` 로 감싸면 명령어 모아보기와 검색에 따로 잡혀요."),
        );
        Ok(Form { action: "/a/doc-new".into(), fields, submit: "저장".into(), cancel: Some("/p/docs".into()) })
    }

    fn page(&self, ctx: &ActionCtx, v: &Params, msg: Option<Block>) -> Result<PageView, QueryError> {
        let Some(src) = doc_source(ctx.writer) else {
            return Ok(PageView {
                title: "새 기술 문서".into(),
                blocks: vec![notice("critical", "설정에 Obsidian 원본이 없어 문서를 쓸 수 없습니다.")],
            });
        };
        let mut blocks: Vec<Block> = msg.into_iter().collect();
        blocks.push(Block::Form(self.form(ctx, &src, v)?));
        Ok(PageView { title: "새 기술 문서".into(), blocks })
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
        let title = form.get("title").map(|s| s.trim().to_string()).unwrap_or_default();
        let name = safe_file_name(&title);
        if name.is_empty() {
            return Ok(ActionResult::Page(self.page(ctx, form, Some(notice("critical", "제목을 입력해 주세요.")))?));
        }
        let folder = clean_folder(form.get("folder").map(String::as_str).unwrap_or(""));
        let rel = if folder.is_empty() { format!("{name}.md") } else { format!("{folder}/{name}.md") };
        let tags = parse_tags(form.get("tags").map(String::as_str).unwrap_or(""));
        let props: Vec<(String, String)> = properties(&src)
            .into_iter()
            .map(|(k, _)| {
                let v = form.get(&format!("prop_{k}")).cloned().unwrap_or_default();
                (k, v)
            })
            .collect();
        let md = build_markdown(
            &title,
            &tags,
            &props,
            form.get("date").map(String::as_str).unwrap_or(""),
            form.get("body").map(String::as_str).unwrap_or(""),
        );
        match ctx.writer.write(&src.id, &rel, md.as_bytes(), None) {
            Ok(_) => Ok(ActionResult::Saved { redirect: format!("/p/doc?uid={}", url_encode(&format!("doc:{rel}"))) }),
            Err(WriteError::AlreadyExists(_)) => Ok(ActionResult::Page(self.page(
                ctx,
                form,
                Some(notice("warning", format!("'{rel}' 파일이 이미 있어요. 제목이나 폴더를 바꿔 주세요."))),
            )?)),
            Err(e) => Ok(ActionResult::Page(self.page(ctx, form, Some(notice("critical", format!("저장하지 못했어요: {e}"))))?)),
        }
    }
}

// ---------------------------------------------------------------------------

struct DocEdit;

impl DocEdit {
    fn page(
        &self,
        title: &str,
        uid: &str,
        version: &FileVersion,
        content: &str,
        mut pre: Vec<Block>,
        post: Vec<Block>,
    ) -> PageView {
        pre.push(Block::Form(Form {
            action: "/a/doc-edit".into(),
            fields: vec![
                FormField::new("uid", "", FieldKind::Hidden).value(uid),
                FormField::new("version", "", FieldKind::Hidden).value(&version.0),
                FormField::new("content", "문서 전체 (Properties 포함)", FieldKind::Code(28))
                    .value(content)
                    .help("저장하면 고치기 전 내용은 Mac mini에 백업돼요."),
            ],
            submit: "저장".into(),
            cancel: Some(format!("/p/doc?uid={}", url_encode(uid))),
        }));
        pre.extend(post);
        PageView { title: format!("고치기: {title}"), blocks: pre }
    }
}

fn locate(ctx: &ActionCtx, uid: &str) -> Result<Option<Record>, QueryError> {
    Ok(ctx.query.get(uid)?.filter(|r| r.kind == "doc"))
}

impl ActionProvider for DocEdit {
    fn render(&self, ctx: &ActionCtx, params: &Params) -> Result<PageView, QueryError> {
        let uid = params.get("uid").cloned().unwrap_or_default();
        let Some(rec) = locate(ctx, &uid)? else {
            return Ok(PageView { title: "문서를 찾을 수 없음".into(), blocks: vec![notice("critical", "고칠 문서를 찾을 수 없어요.")] });
        };
        let (data, version) = ctx.writer.read(&rec.source.source_id, &rec.source.path).map_err(err)?;
        Ok(self.page(&rec.title, &uid, &version, &String::from_utf8_lossy(&data), vec![], vec![]))
    }

    fn submit(&self, ctx: &ActionCtx, form: &Params) -> Result<ActionResult, QueryError> {
        let uid = form.get("uid").cloned().unwrap_or_default();
        let content = form.get("content").cloned().unwrap_or_default().replace("\r\n", "\n");
        let version = FileVersion(form.get("version").cloned().unwrap_or_default());
        let Some(rec) = locate(ctx, &uid)? else {
            return Ok(ActionResult::Page(PageView {
                title: "문서를 찾을 수 없음".into(),
                blocks: vec![notice("critical", "원본에서 지워졌거나 이름이 바뀌었어요. 저장하지 않았어요.")],
            }));
        };
        let (sid, path) = (&rec.source.source_id, &rec.source.path);
        match ctx.writer.write(sid, path, content.as_bytes(), Some(&version)) {
            Ok(_) => Ok(ActionResult::Saved { redirect: format!("/p/doc?uid={}", url_encode(&uid)) }),
            Err(WriteError::Conflict(_)) => {
                // 다른 곳에서 바뀜: 내 수정본은 그대로 두고, 지금 원본을 아래에 보여준다.
                let (data, current) = ctx.writer.read(sid, path).map_err(err)?;
                let fence = "`".repeat(content.matches("```").count().max(1) + 3);
                Ok(ActionResult::Page(self.page(
                    &rec.title,
                    &uid,
                    &current,
                    &content,
                    vec![notice(
                        "warning",
                        "편집하는 사이 다른 곳(다른 PC나 Obsidian)에서 이 문서가 바뀌었어요. 저장하지 않았어요. \
                         아래 '지금 원본'을 참고해 내용을 합친 뒤 다시 저장하세요.",
                    )],
                    vec![
                        Block::Heading("지금 원본".into()),
                        Block::Markdown(format!("{fence}markdown\n{}\n{fence}", String::from_utf8_lossy(&data))),
                    ],
                )))
            }
            Err(e) => Ok(ActionResult::Page(self.page(
                &rec.title,
                &uid,
                &version,
                &content,
                vec![notice("critical", format!("저장하지 못했어요: {e}"))],
                vec![],
            ))),
        }
    }
}

// ---------------------------------------------------------------------------

struct QuickWriteCard;

impl DashboardCardProvider for QuickWriteCard {
    fn card(&self, _q: &dyn Query) -> Result<Card, QueryError> {
        Ok(Card {
            title: "빠른 작성".into(),
            content: CardContent::List(vec![Item {
                title: "새 기술 문서".into(),
                subtitle: Some("Obsidian vault에 저장".into()),
                href: Some("/a/doc-new".into()),
                badge: None,
            }]),
            href: None,
            tone: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_safe() {
        assert_eq!(safe_file_name("  RHEL 9: GRUB/복구?  "), "RHEL 9- GRUB-복구-");
        assert_eq!(safe_file_name("..hidden"), "hidden");
        assert_eq!(safe_file_name("   "), "");
    }

    #[test]
    fn markdown_has_properties_and_body() {
        let md = build_markdown(
            "제목 \"따옴표\"",
            &["linux".into(), "rhel".into()],
            &[("customer".into(), "가나다".into()), ("serial".into(), "".into())],
            "2026-12-15",
            "본문\r\n```bash\nls\n```",
        );
        assert!(md.starts_with("---\ntitle: \"제목 \\\"따옴표\\\"\"\ntags:\n  - \"linux\"\n  - \"rhel\"\ncustomer: \"가나다\"\ndate: 2026-12-15\n---\n# 제목"));
        assert!(!md.contains("serial"));
        assert!(!md.contains('\r'));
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
    }
}
