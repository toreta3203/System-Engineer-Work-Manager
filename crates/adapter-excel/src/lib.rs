//! Excel 표 어댑터.
//!
//! 표 하나 = Excel 파일 하나의 시트 하나. 1행은 열 이름(머리글), 2행부터 데이터.
//! **열 구성은 파일의 머리글이 정한다.** 실제 양식이 정해지면 머리글만 바꾸면 되고, 프로그램은 그대로 둔다.
//!
//! 표 정의(어떤 파일이 어떤 종류인지)는 기본값이 있고, 원본 설정 `options` 로 바꿀 수 있다:
//! `device_file = "장비.xlsx"`, `device_sheet = "장비"`, `device_title = "장비명,모델"` 등.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::Path;
use std::time::UNIX_EPOCH;

use ewm_core_api::{Adapter, AdapterError, AdapterFactory, Link, Record, SourceContext, SourceRef};

pub const ADAPTER_NAME: &str = "excel";
/// 모든 종류에서 같은 이름으로 찾을 수 있게 고객사 값을 이 필드에도 넣는다 (`customer:가나다`).
pub const CUSTOMER_FIELD: &str = "customer";

#[derive(Debug, Clone, PartialEq)]
pub struct TableDef {
    pub kind: String,
    pub label: String,
    pub file: String,
    pub sheet: String,
    pub id_prefix: String,
    /// 제목으로 쓸 열 (앞에서부터 값이 있는 것)
    pub title_cols: Vec<String>,
    /// 새 파일을 만들 때의 머리글 (임시 양식)
    pub default_columns: Vec<String>,
    /// 정렬·대시보드용 날짜 열
    pub date_col: Option<String>,
    pub customer_col: String,
    pub id_col: String,
}

fn cols(s: &[&str]) -> Vec<String> {
    s.iter().map(|c| c.to_string()).collect()
}

/// 임시 양식 (실제 양식이 정해지기 전).
pub fn builtin_tables() -> Vec<TableDef> {
    vec![
        TableDef {
            kind: "device".into(),
            label: "장비".into(),
            file: "장비.xlsx".into(),
            sheet: "장비".into(),
            id_prefix: "DEV".into(),
            title_cols: cols(&["장비명", "모델", "시리얼"]),
            default_columns: cols(&["ID", "고객사", "장비명", "제조사", "모델", "시리얼", "설치일", "위치", "유지보수 만료", "비고"]),
            date_col: Some("설치일".into()),
            customer_col: "고객사".into(),
            id_col: "ID".into(),
        },
        TableDef {
            kind: "schedule".into(),
            label: "작업 일정".into(),
            file: "작업일정.xlsx".into(),
            sheet: "작업일정".into(),
            id_prefix: "SCH".into(),
            title_cols: cols(&["작업명"]),
            default_columns: cols(&["ID", "날짜", "시간", "고객사", "작업명", "대상 장비", "담당", "상태", "비고"]),
            date_col: Some("날짜".into()),
            customer_col: "고객사".into(),
            id_col: "ID".into(),
        },
        TableDef {
            kind: "incident".into(),
            label: "장애 이력".into(),
            file: "장애이력.xlsx".into(),
            sheet: "장애이력".into(),
            id_prefix: "INC".into(),
            title_cols: cols(&["제목"]),
            default_columns: cols(&["ID", "발생일", "고객사", "장비 시리얼", "제목", "증상", "원인", "조치", "상태", "관련 문서"]),
            date_col: Some("발생일".into()),
            customer_col: "고객사".into(),
            id_col: "ID".into(),
        },
    ]
}

/// 원본 설정으로 기본 표 정의를 덮어쓴다.
pub fn tables_with_options(options: &BTreeMap<String, String>) -> Vec<TableDef> {
    let mut defs = builtin_tables();
    for d in &mut defs {
        let get = |k: &str| options.get(&format!("{}_{k}", d.kind)).map(|s| s.trim().to_string());
        if let Some(v) = get("file") {
            d.file = v;
        }
        if let Some(v) = get("sheet") {
            d.sheet = v;
        }
        if let Some(v) = get("title") {
            d.title_cols = v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        }
        if let Some(v) = get("date") {
            d.date_col = (!v.is_empty()).then_some(v);
        }
        if let Some(v) = get("customer") {
            d.customer_col = v;
        }
    }
    defs
}

// ---------------------------------------------------------------------------
// 표 읽기·쓰기
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Table {
    pub headers: Vec<String>,
    /// (Excel 행 번호, 머리글 순서의 값)
    pub rows: Vec<(u32, Vec<String>)>,
}

impl Table {
    pub fn col(&self, name: &str) -> Option<usize> {
        self.headers.iter().position(|h| h == name)
    }
    pub fn value<'a>(&self, row: &'a [String], name: &str) -> Option<&'a str> {
        self.col(name).and_then(|i| row.get(i)).map(String::as_str).filter(|v| !v.is_empty())
    }
    pub fn find_by_id(&self, id_col: &str, id: &str) -> Option<&(u32, Vec<String>)> {
        let i = self.col(id_col)?;
        self.rows.iter().find(|(_, r)| r.get(i).map(String::as_str) == Some(id))
    }
    /// 다음 ID (예: DEV-0007)
    pub fn next_id(&self, def: &TableDef) -> String {
        let prefix = format!("{}-", def.id_prefix);
        let max = self
            .col(&def.id_col)
            .map(|i| {
                self.rows
                    .iter()
                    .filter_map(|(_, r)| r.get(i)?.strip_prefix(&prefix)?.parse::<u32>().ok())
                    .max()
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        format!("{prefix}{:04}", max + 1)
    }
}

#[derive(Debug)]
pub struct XlsxError(pub String);

impl std::fmt::Display for XlsxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn load(bytes: &[u8]) -> Result<umya_spreadsheet::Spreadsheet, XlsxError> {
    umya_spreadsheet::reader::xlsx::read_reader(Cursor::new(bytes.to_vec()), true)
        .map_err(|e| XlsxError(format!("Excel 파일을 읽을 수 없음: {e}")))
}

fn save(book: &umya_spreadsheet::Spreadsheet) -> Result<Vec<u8>, XlsxError> {
    let mut buf = Cursor::new(Vec::new());
    umya_spreadsheet::writer::xlsx::write_writer(book, &mut buf).map_err(|e| XlsxError(format!("Excel 저장 실패: {e}")))?;
    Ok(buf.into_inner())
}

fn sheet_ref<'a>(book: &'a umya_spreadsheet::Spreadsheet, sheet: &str) -> Result<&'a umya_spreadsheet::Worksheet, XlsxError> {
    book.get_sheet_by_name(sheet)
        .or_else(|| book.get_sheet(&0))
        .ok_or_else(|| XlsxError(format!("시트 '{sheet}' 가 없음")))
}

/// 시트를 표로 읽는다. 시트 이름이 없으면 첫 시트.
pub fn read_table(bytes: &[u8], sheet: &str) -> Result<Table, XlsxError> {
    let book = load(bytes)?;
    let ws = sheet_ref(&book, sheet)?;
    let (max_col, max_row) = (ws.get_highest_column(), ws.get_highest_row());
    let mut headers: Vec<String> = (1..=max_col).map(|c| ws.get_value((c, 1)).trim().to_string()).collect();
    while headers.last().is_some_and(|h| h.is_empty()) {
        headers.pop();
    }
    let mut rows = Vec::new();
    for r in 2..=max_row {
        let vals: Vec<String> =
            (1..=headers.len() as u32).map(|c| ws.get_formatted_value((c, r)).trim().to_string()).collect();
        if vals.iter().any(|v| !v.is_empty()) {
            rows.push((r, vals));
        }
    }
    Ok(Table { headers, rows })
}

/// 임시 양식으로 새 파일을 만든다 (머리글만, 굵게, 첫 행 고정 없이 단순하게).
pub fn new_workbook(def: &TableDef) -> Result<Vec<u8>, XlsxError> {
    let mut book = umya_spreadsheet::new_file();
    let ws = book.get_sheet_mut(&0).ok_or_else(|| XlsxError("시트 생성 실패".into()))?;
    ws.set_name(def.sheet.clone());
    for (i, h) in def.default_columns.iter().enumerate() {
        let cell = ws.get_cell_mut((i as u32 + 1, 1));
        cell.set_value(h.clone());
        cell.get_style_mut().get_font_mut().set_bold(true);
        ws.get_column_dimension_by_number_mut(&(i as u32 + 1)).set_width(if i == 0 { 12.0 } else { 18.0 });
    }
    save(&book)
}

/// 행 추가. `values` 는 머리글 이름 → 값. 머리글에 없는 이름은 무시.
pub fn append_row(bytes: &[u8], sheet: &str, values: &BTreeMap<String, String>) -> Result<(Vec<u8>, u32), XlsxError> {
    let table = read_table(bytes, sheet)?;
    let mut book = load(bytes)?;
    let name = sheet_ref(&book, sheet)?.get_name().to_string();
    let ws = book.get_sheet_by_name_mut(&name).ok_or_else(|| XlsxError("시트 없음".into()))?;
    let row = table.rows.last().map(|(r, _)| r + 1).unwrap_or(2).max(2);
    for (i, h) in table.headers.iter().enumerate() {
        if let Some(v) = values.get(h) {
            if !v.is_empty() {
                ws.get_cell_mut((i as u32 + 1, row)).set_value(v.clone());
            }
        }
    }
    Ok((save(&book)?, row))
}

/// 행 고치기 (Excel 행 번호로). 값이 빈 칸이면 셀을 비운다.
pub fn update_row(bytes: &[u8], sheet: &str, row: u32, values: &BTreeMap<String, String>) -> Result<Vec<u8>, XlsxError> {
    let table = read_table(bytes, sheet)?;
    let mut book = load(bytes)?;
    let name = sheet_ref(&book, sheet)?.get_name().to_string();
    let ws = book.get_sheet_by_name_mut(&name).ok_or_else(|| XlsxError("시트 없음".into()))?;
    for (i, h) in table.headers.iter().enumerate() {
        if let Some(v) = values.get(h) {
            let cur = table.rows.iter().find(|(r, _)| *r == row).and_then(|(_, vals)| vals.get(i)).cloned().unwrap_or_default();
            if &cur != v {
                ws.get_cell_mut((i as u32 + 1, row)).set_value(v.clone());
            }
        }
    }
    save(&book)
}

// ---------------------------------------------------------------------------
// 어댑터
// ---------------------------------------------------------------------------

pub struct ExcelFactory;

impl AdapterFactory for ExcelFactory {
    fn name(&self) -> &str {
        ADAPTER_NAME
    }
    fn create(&self) -> Box<dyn Adapter> {
        Box::new(ExcelAdapter)
    }
}

pub struct ExcelAdapter;

pub fn row_uid(source_id: &str, def: &TableDef, id: &str) -> String {
    format!("xlsx:{source_id}:{}#{id}", def.kind)
}

fn rel_string(p: &Path) -> String {
    p.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

impl Adapter for ExcelAdapter {
    fn name(&self) -> &str {
        ADAPTER_NAME
    }

    fn accepts(&self, rel_path: &Path) -> bool {
        rel_path.extension().is_some_and(|e| e.eq_ignore_ascii_case("xlsx"))
    }

    fn read(&self, ctx: &SourceContext, rel_path: &Path) -> Result<Vec<Record>, AdapterError> {
        let path = rel_string(rel_path);
        let defs = tables_with_options(&ctx.options);
        let Some(def) = defs.iter().find(|d| d.file == path) else {
            return Ok(Vec::new()); // 표로 정의되지 않은 Excel 파일은 건너뛴다
        };
        let full = ctx.root.join(rel_path);
        let bytes = std::fs::read(&full)?;
        let updated_at = std::fs::metadata(&full)?
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let table = read_table(&bytes, &def.sheet).map_err(|e| AdapterError::Format(e.0))?;
        Ok(rows_to_records(ctx, def, &path, &table, updated_at))
    }
}

pub fn rows_to_records(ctx: &SourceContext, def: &TableDef, path: &str, table: &Table, updated_at: i64) -> Vec<Record> {
    let mut out = Vec::new();
    for (row_no, vals) in &table.rows {
        let id = table.value(vals, &def.id_col).map(String::from).unwrap_or_else(|| format!("r{row_no}"));
        let title = def
            .title_cols
            .iter()
            .find_map(|c| table.value(vals, c))
            .map(String::from)
            .unwrap_or_else(|| format!("{} {id}", def.label));
        let mut fields = BTreeMap::new();
        let mut body = String::new();
        for (h, v) in table.headers.iter().zip(vals) {
            if h.is_empty() || v.is_empty() {
                continue;
            }
            fields.insert(h.clone(), v.clone());
            body.push_str(&format!("{h}: {v}\n"));
        }
        if let Some(c) = table.value(vals, &def.customer_col) {
            fields.insert(CUSTOMER_FIELD.into(), c.to_string());
        }
        fields.insert("_row".into(), row_no.to_string());
        fields.insert("_id".into(), id.clone());
        fields.insert("_columns".into(), table.headers.join("\u{1f}"));
        if let Some(dc) = &def.date_col {
            if let Some(d) = table.value(vals, dc) {
                fields.insert("_date".into(), d.to_string());
            }
        }
        // 관련 문서 열에 [[문서]] 가 있으면 연결
        let mut links = Vec::new();
        for v in vals {
            let mut rest = v.as_str();
            while let Some(s) = rest.find("[[") {
                let Some(e) = rest[s + 2..].find("]]") else { break };
                let target = rest[s + 2..s + 2 + e].split(['|', '#']).next().unwrap_or("").trim();
                if !target.is_empty() {
                    let p = if target.ends_with(".md") { target.to_string() } else { format!("{target}.md") };
                    links.push(Link { to_uid: format!("doc:{p}"), relation: "related_doc".into() });
                }
                rest = &rest[s + 4 + e..];
            }
        }
        out.push(Record {
            uid: row_uid(&ctx.source_id, def, &id),
            kind: def.kind.clone(),
            title,
            body,
            tags: Vec::new(),
            fields,
            links,
            source: SourceRef { source_id: ctx.source_id.clone(), path: path.to_string(), location: Some(format!("{}!{row_no}", def.sheet)) },
            updated_at,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device() -> TableDef {
        builtin_tables().into_iter().find(|d| d.kind == "device").unwrap()
    }

    #[test]
    fn create_append_update_roundtrip() {
        let def = device();
        let bytes = new_workbook(&def).unwrap();
        let t = read_table(&bytes, "장비").unwrap();
        assert_eq!(t.headers, def.default_columns);
        assert!(t.rows.is_empty());
        assert_eq!(t.next_id(&def), "DEV-0001");

        let mut v = BTreeMap::new();
        v.insert("ID".to_string(), "DEV-0001".to_string());
        v.insert("고객사".to_string(), "가나다전자".to_string());
        v.insert("시리얼".to_string(), "CZ2026ABCD".to_string());
        v.insert("없는열".to_string(), "무시".to_string());
        let (bytes, row) = append_row(&bytes, "장비", &v).unwrap();
        assert_eq!(row, 2);
        v.insert("ID".into(), "DEV-0002".into());
        let (bytes, row) = append_row(&bytes, "장비", &v).unwrap();
        assert_eq!(row, 3);
        let t = read_table(&bytes, "장비").unwrap();
        assert_eq!(t.rows.len(), 2);
        assert_eq!(t.next_id(&def), "DEV-0003");
        let (r, vals) = t.find_by_id("ID", "DEV-0001").unwrap();
        assert_eq!(*r, 2);
        assert_eq!(t.value(vals, "시리얼"), Some("CZ2026ABCD"));

        let mut u = BTreeMap::new();
        u.insert("시리얼".to_string(), "NEW123".to_string());
        u.insert("고객사".to_string(), "".to_string());
        let bytes = update_row(&bytes, "장비", 2, &u).unwrap();
        let t = read_table(&bytes, "장비").unwrap();
        let (_, vals) = t.find_by_id("ID", "DEV-0001").unwrap();
        assert_eq!(t.value(vals, "시리얼"), Some("NEW123"));
        assert_eq!(t.value(vals, "고객사"), None);
        let (_, vals) = t.find_by_id("ID", "DEV-0002").unwrap();
        assert_eq!(t.value(vals, "시리얼"), Some("CZ2026ABCD"));
    }

    #[test]
    fn rows_become_records() {
        let def = device();
        let bytes = new_workbook(&def).unwrap();
        let mut v = BTreeMap::new();
        v.insert("ID".to_string(), "DEV-0001".to_string());
        v.insert("고객사".to_string(), "가나다전자".to_string());
        v.insert("장비명".to_string(), "DB서버 1호기".to_string());
        v.insert("비고".to_string(), "[[NIC Link Down 조치]] 참고".to_string());
        let (bytes, _) = append_row(&bytes, "장비", &v).unwrap();
        let dir = std::env::temp_dir().join(format!("ewm-xlsx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("장비.xlsx"), &bytes).unwrap();
        std::fs::write(dir.join("기타.xlsx"), &bytes).unwrap();
        let ctx = SourceContext { source_id: "excel".into(), root: dir.clone(), options: BTreeMap::new() };
        let recs = ExcelAdapter.read(&ctx, Path::new("장비.xlsx")).unwrap();
        assert_eq!(recs.len(), 1);
        let r = &recs[0];
        assert_eq!(r.uid, "xlsx:excel:device#DEV-0001");
        assert_eq!(r.kind, "device");
        assert_eq!(r.title, "DB서버 1호기");
        assert_eq!(r.fields["customer"], "가나다전자");
        assert!(r.body.contains("고객사: 가나다전자"));
        assert_eq!(r.links[0].to_uid, "doc:NIC Link Down 조치.md");
        assert!(ExcelAdapter.read(&ctx, Path::new("기타.xlsx")).unwrap().is_empty());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn options_override() {
        let mut o = BTreeMap::new();
        o.insert("device_file".to_string(), "납품장비.xlsx".to_string());
        o.insert("device_title".to_string(), "모델, 시리얼".to_string());
        let d = tables_with_options(&o).into_iter().find(|d| d.kind == "device").unwrap();
        assert_eq!(d.file, "납품장비.xlsx");
        assert_eq!(d.title_cols, vec!["모델", "시리얼"]);
    }
}
