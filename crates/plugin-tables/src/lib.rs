//! Excel 표 플러그인: 장비 · 작업 일정 · 장애 이력.
//!
//! - 메뉴와 목록 화면: `/p/t-<kind>` (고객사로 좁히기)
//! - 행 보기: `/p/row?uid=`  (같은 고객사의 문서·장비·일정·장애를 함께 보여줌)
//! - 행 추가: `/a/row-new?kind=` , 행 고치기: `/a/row-edit?uid=`
//! - 대시보드: 다가오는 작업 일정, 장비 수, 최근 장애
//!
//! 파일이 없으면 첫 저장 때 임시 양식으로 만든다. 열 구성은 Excel 파일의 머리글을 따른다.

use std::collections::BTreeMap;

use ewm_adapter_excel::{self as xl, TableDef, CUSTOMER_FIELD};
use ewm_core_api::*;

pub struct TablesPlugin;

pub const ID: &str = "tables";

fn defs() -> Vec<TableDef> {
    xl::builtin_tables()
}

/// 실제 표 정의 (원본 설정 반영).
fn defs_for(src: &WritableSource) -> Vec<TableDef> {
    xl::tables_with_options(&src.options)
}

fn excel_source(w: &dyn SourceWriter) -> Option<WritableSource> {
    w.sources().into_iter().find(|s| s.adapter == xl::ADAPTER_NAME)
}

impl Plugin for TablesPlugin {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: ID.into(),
            name: "장비 · 작업 일정 · 장애 이력".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            requires_api: ApiVersion { major: 1, minor: 1 },
        }
    }

    fn register(&self, reg: &mut Registry) {
        reg.add_adapter_factory(Box::new(xl::ExcelFactory));
        for (i, d) in defs().into_iter().enumerate() {
            reg.add_menu(MenuItem {
                title: d.label.clone(),
                path: format!("/p/t-{}", d.kind),
                order: 30 + i as i32 * 10,
                mobile_tab: d.kind == "schedule",
            });
            reg.add_kind(KindInfo {
                kind: d.kind.clone(),
                label: d.label.clone(),
                detail_href: "/p/row?uid={uid}".into(),
                search_tab: true,
            });
            reg.add_page(format!("t-{}", d.kind), Box::new(ListPage { kind: d.kind.clone() }));
        }
        reg.add_page("row", Box::new(RowPage));
        reg.add_action("row-new", Box::new(RowNew));
        reg.add_action("row-edit", Box::new(RowEdit));
        reg.add_dashboard_card(12, Box::new(DeviceCountCard));
        reg.add_dashboard_card(20, Box::new(UpcomingCard));
        reg.add_dashboard_card(31, Box::new(RecentIncidentCard));
    }
}

fn def_of(kind: &str) -> Option<TableDef> {
    defs().into_iter().find(|d| d.kind == kind)
}

fn row_href(uid: &str) -> String {
    format!("/p/row?uid={}", url_encode(uid))
}

fn notice(tone: &str, text: impl Into<String>) -> Block {
    Block::Notice { tone: tone.into(), text: text.into() }
}

/// 오늘 날짜 (YYYY-MM-DD). 한국 시간(UTC+9) 기준.
pub fn today() -> String {
    let days = (unix_now() + 9 * 3600).div_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 날짜 값을 비교용으로 정리 (2026.1.5 → 2026-01-05). 못 알아보면 그대로.
pub fn norm_date(s: &str) -> String {
    let parts: Vec<&str> = s.trim().split(['-', '.', '/', ' ']).filter(|p| !p.is_empty()).collect();
    if parts.len() >= 3 {
        if let (Ok(y), Ok(m), Ok(d)) = (parts[0].parse::<u32>(), parts[1].parse::<u32>(), parts[2].parse::<u32>()) {
            if y > 1900 && (1..=12).contains(&m) && (1..=31).contains(&d) {
                return format!("{y:04}-{m:02}-{d:02}");
            }
        }
    }
    s.trim().to_string()
}

fn subtitle(def: &TableDef, f: &BTreeMap<String, String>) -> String {
    let keys: &[&str] = match def.kind.as_str() {
        "device" => &["고객사", "모델", "시리얼"],
        "schedule" => &["날짜", "시간", "고객사", "담당"],
        "incident" => &["발생일", "고객사", "장비 시리얼"],
        _ => &["고객사"],
    };
    keys.iter().filter_map(|k| f.get(*k)).cloned().collect::<Vec<_>>().join(" · ")
}

fn item(def: &TableDef, r: &RecordSummary) -> Item {
    Item {
        title: r.title.clone(),
        subtitle: Some(subtitle(def, &r.fields)),
        href: Some(row_href(&r.uid)),
        badge: r.fields.get("상태").cloned(),
    }
}

fn rows_of(q: &dyn Query, kind: &str) -> Result<Vec<RecordSummary>, QueryError> {
    q.list(&ListFilter { kind: Some(kind.into()), ..Default::default() }, ListOrder::Title, 2000)
}

/// 모든 표와 문서에 나오는 고객사 이름.
fn all_customers(q: &dyn Query) -> Result<Vec<String>, QueryError> {
    let mut set = std::collections::BTreeSet::new();
    for kind in ["device", "schedule", "incident", "doc"] {
        for r in q.list(&ListFilter { kind: Some(kind.into()), ..Default::default() }, ListOrder::Title, 2000)? {
            if let Some(c) = r.fields.get(CUSTOMER_FIELD) {
                for part in c.split(',') {
                    let p = part.trim();
                    if !p.is_empty() {
                        set.insert(p.to_string());
                    }
                }
            }
        }
    }
    Ok(set.into_iter().collect())
}

// ---------------------------------------------------------------------------
// 목록
// ---------------------------------------------------------------------------

struct ListPage {
    kind: String,
}

impl PageProvider for ListPage {
    fn render(&self, q: &dyn Query, params: &Params) -> Result<PageView, QueryError> {
        let def = def_of(&self.kind).ok_or_else(|| QueryError("표 정의 없음".into()))?;
        let customer = params.get("customer").cloned().unwrap_or_default();
        let mut rows = rows_of(q, &def.kind)?;
        let mut blocks = vec![Block::Actions(vec![
            (format!("{} 추가", def.label), format!("/a/row-new?kind={}", def.kind)),
            ("검색".into(), format!("/search?kind={}", def.kind)),
        ])];

        let mut customers: BTreeMap<String, usize> = BTreeMap::new();
        for r in &rows {
            if let Some(c) = r.fields.get(CUSTOMER_FIELD) {
                *customers.entry(c.clone()).or_default() += 1;
            }
        }
        if !customers.is_empty() {
            let base = format!("/p/t-{}", def.kind);
            let mut chips = vec![("전체".to_string(), base.clone(), customer.is_empty())];
            for (c, n) in &customers {
                chips.push((format!("{c} {n}"), format!("{base}?customer={}", url_encode(c)), *c == customer));
            }
            blocks.push(Block::Heading("고객사".into()));
            blocks.push(Block::Chips(chips));
        }
        if !customer.is_empty() {
            rows.retain(|r| r.fields.get(CUSTOMER_FIELD) == Some(&customer));
        }

        // 날짜 열이 있으면 날짜순 (일정은 다가오는 것 먼저, 나머지는 최신 먼저)
        let date = |r: &RecordSummary| norm_date(r.fields.get("_date").map(String::as_str).unwrap_or(""));
        if def.kind == "schedule" {
            let t = today();
            let (mut up, mut past): (Vec<_>, Vec<_>) = rows.into_iter().partition(|r| date(r) >= t);
            up.sort_by_key(date);
            past.sort_by_key(|r| std::cmp::Reverse(date(r)));
            blocks.push(Block::Heading(format!("다가오는 일정 {}개", up.len())));
            if up.is_empty() {
                blocks.push(Block::Text("예정된 작업이 없습니다.".into()));
            } else {
                blocks.push(Block::Items(up.iter().map(|r| item(&def, r)).collect()));
            }
            if !past.is_empty() {
                blocks.push(Block::Heading(format!("지난 일정 {}개", past.len())));
                blocks.push(Block::Items(past.iter().map(|r| item(&def, r)).collect()));
            }
        } else {
            if def.date_col.is_some() {
                rows.sort_by_key(|r| std::cmp::Reverse(date(r)));
            }
            blocks.push(Block::Heading(format!("{} {}개", def.label, rows.len())));
            if rows.is_empty() {
                blocks.push(Block::Text(format!(
                    "아직 없습니다. '{} 추가'를 누르면 Excel 파일({})에 저장됩니다.",
                    def.label, def.file
                )));
            } else {
                blocks.push(Block::Items(rows.iter().map(|r| item(&def, r)).collect()));
            }
        }
        Ok(PageView { title: def.label.clone(), blocks })
    }
}

// ---------------------------------------------------------------------------
// 행 보기
// ---------------------------------------------------------------------------

struct RowPage;

impl PageProvider for RowPage {
    fn render(&self, q: &dyn Query, params: &Params) -> Result<PageView, QueryError> {
        let uid = params.get("uid").cloned().unwrap_or_default();
        let Some(rec) = q.get(&uid)? else {
            return Ok(PageView { title: "찾을 수 없음".into(), blocks: vec![notice("critical", "Excel에서 지워졌거나 ID가 바뀌었어요.")] });
        };
        let def = def_of(&rec.kind);
        let label = def.as_ref().map(|d| d.label.clone()).unwrap_or_else(|| rec.kind.clone());
        let mut blocks = vec![Block::Actions(vec![
            ("고치기".into(), format!("/a/row-edit?uid={}", url_encode(&uid))),
            (format!("{label} 목록"), format!("/p/t-{}", rec.kind)),
        ])];
        let order: Vec<String> = rec.fields.get("_columns").map(|c| c.split('\u{1f}').map(String::from).collect()).unwrap_or_default();
        let mut props: Vec<(String, String)> = order
            .iter()
            .filter_map(|h| rec.fields.get(h).map(|v| (h.clone(), v.clone())))
            .collect();
        props.push(("파일".into(), format!("{} ({}행)", rec.source.path, rec.fields.get("_row").cloned().unwrap_or_default())));
        blocks.push(Block::Properties(props));

        // 관련 문서 열의 [[링크]] 는 검색으로 이어준다
        let wikis: Vec<&String> = rec.fields.values().filter(|v| v.contains("[[")).collect();
        if !wikis.is_empty() {
            blocks.push(Block::Markdown(wikis.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n\n")));
        }

        if let Some(c) = rec.fields.get(CUSTOMER_FIELD) {
            let hits = q.search(&SearchRequest { query: format!("customer:\"{c}\""), kind: None, limit: 100 })?;
            let mut groups: BTreeMap<String, Vec<Item>> = BTreeMap::new();
            for h in hits.into_iter().filter(|h| h.record.uid != uid) {
                let r = h.record;
                let (g, href) = match r.kind.as_str() {
                    "doc" => ("기술 문서".to_string(), format!("/p/doc?uid={}", url_encode(&r.uid))),
                    k => (def_of(k).map(|d| d.label).unwrap_or_else(|| k.to_string()), row_href(&r.uid)),
                };
                if r.kind == "command" {
                    continue;
                }
                let sub = def_of(&r.kind).map(|d| subtitle(&d, &r.fields)).unwrap_or_else(|| r.source.path.clone());
                groups.entry(g).or_default().push(Item { title: r.title, subtitle: Some(sub), href: Some(href), badge: None });
            }
            if !groups.is_empty() {
                blocks.push(Block::Heading(format!("같은 고객사 ({c})")));
                for (g, items) in groups {
                    blocks.push(Block::Text(g));
                    blocks.push(Block::Items(items));
                }
            }
        }
        Ok(PageView { title: rec.title, blocks })
    }
}

// ---------------------------------------------------------------------------
// 행 추가·고치기
// ---------------------------------------------------------------------------

fn field_kind(col: &str, customers: &[String]) -> FieldKind {
    if col == "고객사" {
        return FieldKind::Suggest(customers.to_vec());
    }
    if col == "상태" {
        return FieldKind::Suggest(vec!["예정".into(), "진행 중".into(), "완료".into(), "보류".into()]);
    }
    if col.ends_with('일') || col.contains("날짜") || col.contains("만료") {
        return FieldKind::Date;
    }
    if ["증상", "원인", "조치", "비고", "내용"].iter().any(|k| col.contains(k)) {
        return FieldKind::TextArea(3);
    }
    FieldKind::Text
}

/// 지금 파일을 읽는다. 없으면 (임시 양식, 버전 없음).
fn load_table(
    w: &dyn SourceWriter,
    src: &WritableSource,
    def: &TableDef,
) -> Result<(Vec<u8>, Option<FileVersion>), String> {
    match w.read(&src.id, &def.file) {
        Ok((b, v)) => Ok((b, Some(v))),
        Err(WriteError::NotFound(_)) => xl::new_workbook(def).map(|b| (b, None)).map_err(|e| e.0),
        Err(e) => Err(e.to_string()),
    }
}

fn write_err_text(e: &WriteError, def: &TableDef) -> String {
    match e {
        WriteError::Locked(_) => format!(
            "'{}' 파일이 지금 Excel에서 열려 있어요. Excel을 닫고 다시 저장해 주세요. 입력한 내용은 그대로 있어요.",
            def.file
        ),
        WriteError::Conflict(_) => "저장하는 순간 다른 곳에서 파일이 바뀌었어요. 다시 저장해 주세요.".into(),
        other => format!("저장하지 못했어요: {other}"),
    }
}

struct RowNew;

impl RowNew {
    fn page(&self, ctx: &ActionCtx, kind: &str, values: &Params, msg: Option<Block>) -> Result<PageView, QueryError> {
        let Some(src) = excel_source(ctx.writer) else {
            return Ok(PageView {
                title: "추가".into(),
                blocks: vec![notice("critical", "설정에 Excel 원본(adapter = \"excel\")이 없어 저장할 수 없어요.")],
            });
        };
        let Some(def) = defs_for(&src).into_iter().find(|d| d.kind == kind) else {
            return Ok(PageView { title: "추가".into(), blocks: vec![notice("critical", "알 수 없는 표예요.")] });
        };
        let (bytes, version) = load_table(ctx.writer, &src, &def).map_err(QueryError)?;
        let table = xl::read_table(&bytes, &def.sheet).map_err(|e| QueryError(e.0))?;
        let customers = all_customers(ctx.query)?;
        let mut fields = vec![FormField::new("_kind", "", FieldKind::Hidden).value(kind)];
        for h in table.headers.iter().filter(|h| **h != def.id_col && !h.is_empty()) {
            let mut f = FormField::new(&format!("c_{h}"), h, field_kind(h, &customers))
                .value(values.get(&format!("c_{h}")).cloned().unwrap_or_default());
            if def.title_cols.first() == Some(h) {
                f = f.required();
            }
            fields.push(f);
        }
        let mut blocks: Vec<Block> = msg.into_iter().collect();
        if version.is_none() {
            blocks.push(notice("ok", format!("첫 저장 때 '{}' 파일을 임시 양식으로 만들어요.", def.file)));
        }
        blocks.push(Block::Form(Form {
            action: "/a/row-new".into(),
            fields,
            submit: "저장".into(),
            cancel: Some(format!("/p/t-{kind}")),
        }));
        Ok(PageView { title: format!("{} 추가", def.label), blocks })
    }
}

impl ActionProvider for RowNew {
    fn render(&self, ctx: &ActionCtx, params: &Params) -> Result<PageView, QueryError> {
        let kind = params.get("kind").cloned().unwrap_or_default();
        self.page(ctx, &kind, params, None)
    }

    fn submit(&self, ctx: &ActionCtx, form: &Params) -> Result<ActionResult, QueryError> {
        let kind = form.get("_kind").cloned().unwrap_or_default();
        let Some(src) = excel_source(ctx.writer) else { return Ok(ActionResult::Page(self.page(ctx, &kind, form, None)?)) };
        let Some(def) = defs_for(&src).into_iter().find(|d| d.kind == kind) else {
            return Ok(ActionResult::Page(self.page(ctx, &kind, form, None)?));
        };
        let values: BTreeMap<String, String> = form
            .iter()
            .filter_map(|(k, v)| k.strip_prefix("c_").map(|h| (h.to_string(), v.trim().to_string())))
            .collect();
        if values.values().all(|v| v.is_empty()) {
            return Ok(ActionResult::Page(self.page(ctx, &kind, form, Some(notice("warning", "입력한 내용이 없어요.")))?));
        }
        // 저장 직전에 최신 파일을 읽어 그 뒤에 붙인다.
        let (bytes, version) = match load_table(ctx.writer, &src, &def) {
            Ok(x) => x,
            Err(e) => return Ok(ActionResult::Page(self.page(ctx, &kind, form, Some(notice("critical", e)))?)),
        };
        let table = xl::read_table(&bytes, &def.sheet).map_err(|e| QueryError(e.0))?;
        let id = table.next_id(&def);
        let mut row = values;
        row.insert(def.id_col.clone(), id.clone());
        let (new_bytes, _) = xl::append_row(&bytes, &def.sheet, &row).map_err(|e| QueryError(e.0))?;
        match ctx.writer.write(&src.id, &def.file, &new_bytes, version.as_ref()) {
            Ok(_) => Ok(ActionResult::Saved { redirect: row_href(&xl::row_uid(&src.id, &def, &id)) }),
            Err(e) => Ok(ActionResult::Page(self.page(ctx, &kind, form, Some(notice("critical", write_err_text(&e, &def))))?)),
        }
    }
}

struct RowEdit;

impl RowEdit {
    /// uid → (원본, 표 정의, ID)
    fn locate(&self, ctx: &ActionCtx, uid: &str) -> Option<(WritableSource, TableDef, String)> {
        let rest = uid.strip_prefix("xlsx:")?;
        let (sid, rest) = rest.split_once(':')?;
        let (kind, id) = rest.split_once('#')?;
        let src = ctx.writer.sources().into_iter().find(|s| s.id == sid)?;
        let def = defs_for(&src).into_iter().find(|d| d.kind == kind)?;
        Some((src, def, id.to_string()))
    }

    #[allow(clippy::too_many_arguments)]
    fn page(
        &self,
        ctx: &ActionCtx,
        uid: &str,
        def: &TableDef,
        headers: &[String],
        orig: &BTreeMap<String, String>,
        values: &BTreeMap<String, String>,
        msg: Option<Block>,
    ) -> Result<PageView, QueryError> {
        let customers = all_customers(ctx.query)?;
        let mut fields = vec![FormField::new("_uid", "", FieldKind::Hidden).value(uid)];
        for h in headers.iter().filter(|h| !h.is_empty()) {
            fields.push(FormField::new(&format!("o_{h}"), "", FieldKind::Hidden).value(orig.get(h).cloned().unwrap_or_default()));
            if *h == def.id_col {
                continue;
            }
            fields.push(FormField::new(&format!("c_{h}"), h, field_kind(h, &customers)).value(values.get(h).cloned().unwrap_or_default()));
        }
        let mut blocks: Vec<Block> = msg.into_iter().collect();
        blocks.push(Block::Form(Form {
            action: "/a/row-edit".into(),
            fields,
            submit: "저장".into(),
            cancel: Some(row_href(uid)),
        }));
        let title = orig.get(&def.id_col).cloned().unwrap_or_default();
        Ok(PageView { title: format!("{} 고치기 · {title}", def.label), blocks })
    }
}

fn row_map(table: &xl::Table, vals: &[String]) -> BTreeMap<String, String> {
    table.headers.iter().cloned().zip(vals.iter().cloned()).collect()
}

impl ActionProvider for RowEdit {
    fn render(&self, ctx: &ActionCtx, params: &Params) -> Result<PageView, QueryError> {
        let uid = params.get("uid").cloned().unwrap_or_default();
        let Some((src, def, id)) = self.locate(ctx, &uid) else {
            return Ok(PageView { title: "찾을 수 없음".into(), blocks: vec![notice("critical", "고칠 행을 찾을 수 없어요.")] });
        };
        let (bytes, _) = ctx.writer.read(&src.id, &def.file).map_err(|e| QueryError(e.to_string()))?;
        let table = xl::read_table(&bytes, &def.sheet).map_err(|e| QueryError(e.0))?;
        let Some((_, vals)) = table.find_by_id(&def.id_col, &id) else {
            return Ok(PageView { title: "찾을 수 없음".into(), blocks: vec![notice("critical", format!("'{id}' 행이 Excel에 없어요."))] });
        };
        let m = row_map(&table, vals);
        self.page(ctx, &uid, &def, &table.headers, &m, &m, None)
    }

    fn submit(&self, ctx: &ActionCtx, form: &Params) -> Result<ActionResult, QueryError> {
        let uid = form.get("_uid").cloned().unwrap_or_default();
        let Some((src, def, id)) = self.locate(ctx, &uid) else {
            return Ok(ActionResult::Page(PageView { title: "찾을 수 없음".into(), blocks: vec![notice("critical", "고칠 행을 찾을 수 없어요.")] }));
        };
        let typed: BTreeMap<String, String> = form
            .iter()
            .filter_map(|(k, v)| k.strip_prefix("c_").map(|h| (h.to_string(), v.trim().to_string())))
            .collect();
        let orig: BTreeMap<String, String> =
            form.iter().filter_map(|(k, v)| k.strip_prefix("o_").map(|h| (h.to_string(), v.clone()))).collect();

        let (bytes, version) = ctx.writer.read(&src.id, &def.file).map_err(|e| QueryError(e.to_string()))?;
        let table = xl::read_table(&bytes, &def.sheet).map_err(|e| QueryError(e.0))?;
        let Some((row_no, vals)) = table.find_by_id(&def.id_col, &id).cloned() else {
            return Ok(ActionResult::Page(PageView {
                title: "찾을 수 없음".into(),
                blocks: vec![notice("critical", format!("'{id}' 행이 Excel에서 지워졌어요. 저장하지 않았어요."))],
            }));
        };
        let current = row_map(&table, &vals);
        // 이 행이 편집하는 사이 바뀌었는지 (다른 행이 바뀐 것은 괜찮다)
        let changed: Vec<&String> = table
            .headers
            .iter()
            .filter(|h| current.get(*h).map(String::as_str).unwrap_or("") != orig.get(*h).map(String::as_str).unwrap_or(""))
            .collect();
        if !changed.is_empty() {
            let msg = format!(
                "편집하는 사이 Excel에서 이 행이 바뀌었어요 ({}). 저장하지 않았어요. 지금 값을 확인하고 다시 고쳐 주세요.",
                changed.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
            );
            return Ok(ActionResult::Page(self.page(ctx, &uid, &def, &table.headers, &current, &typed, Some(notice("warning", msg)))?));
        }
        let new_bytes = xl::update_row(&bytes, &def.sheet, row_no, &typed).map_err(|e| QueryError(e.0))?;
        match ctx.writer.write(&src.id, &def.file, &new_bytes, Some(&version)) {
            Ok(_) => Ok(ActionResult::Saved { redirect: row_href(&uid) }),
            Err(e) => Ok(ActionResult::Page(self.page(
                ctx,
                &uid,
                &def,
                &table.headers,
                &current,
                &typed,
                Some(notice("critical", write_err_text(&e, &def))),
            )?)),
        }
    }
}

// ---------------------------------------------------------------------------
// 대시보드
// ---------------------------------------------------------------------------

struct UpcomingCard;
impl DashboardCardProvider for UpcomingCard {
    fn card(&self, q: &dyn Query) -> Result<Card, QueryError> {
        let def = def_of("schedule").unwrap();
        let t = today();
        let mut up: Vec<RecordSummary> =
            rows_of(q, "schedule")?.into_iter().filter(|r| norm_date(r.fields.get("_date").map(String::as_str).unwrap_or("")) >= t).collect();
        up.sort_by_key(|r| norm_date(r.fields.get("_date").map(String::as_str).unwrap_or("")));
        let items: Vec<Item> = up.iter().take(5).map(|r| item(&def, r)).collect();
        Ok(Card {
            title: "다가오는 작업 일정".into(),
            content: if items.is_empty() { CardContent::Text("예정된 작업이 없습니다.".into()) } else { CardContent::List(items) },
            href: Some("/p/t-schedule".into()),
            tone: None,
        })
    }
}

struct DeviceCountCard;
impl DashboardCardProvider for DeviceCountCard {
    fn card(&self, q: &dyn Query) -> Result<Card, QueryError> {
        Ok(Card {
            title: "장비".into(),
            content: CardContent::Stat { value: q.count(Some("device"))?.to_string(), label: "대 등록".into() },
            href: Some("/p/t-device".into()),
            tone: None,
        })
    }
}

struct RecentIncidentCard;
impl DashboardCardProvider for RecentIncidentCard {
    fn card(&self, q: &dyn Query) -> Result<Card, QueryError> {
        let def = def_of("incident").unwrap();
        let mut rows = rows_of(q, "incident")?;
        rows.sort_by_key(|r| std::cmp::Reverse(norm_date(r.fields.get("_date").map(String::as_str).unwrap_or(""))));
        let open = rows.iter().filter(|r| r.fields.get("상태").is_some_and(|s| s != "완료")).count();
        let items: Vec<Item> = rows.iter().take(4).map(|r| item(&def, r)).collect();
        Ok(Card {
            title: if open > 0 { format!("최근 장애 · 미완료 {open}건") } else { "최근 장애".into() },
            content: if items.is_empty() { CardContent::Text("기록된 장애가 없습니다.".into()) } else { CardContent::List(items) },
            href: Some("/p/t-incident".into()),
            tone: (open > 0).then(|| "warning".into()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_437), (2025, 12, 15));
        assert_eq!(norm_date("2026.1.5"), "2026-01-05");
        assert_eq!(norm_date("2026-12-15"), "2026-12-15");
        assert_eq!(norm_date("다음주"), "다음주");
        assert_eq!(today().len(), 10);
    }

    #[test]
    fn field_kinds() {
        assert_eq!(field_kind("설치일", &[]), FieldKind::Date);
        assert_eq!(field_kind("유지보수 만료", &[]), FieldKind::Date);
        assert_eq!(field_kind("증상", &[]), FieldKind::TextArea(3));
        assert!(matches!(field_kind("고객사", &["A".into()]), FieldKind::Suggest(_)));
        assert_eq!(field_kind("시리얼", &[]), FieldKind::Text);
    }
}
