//! 검색 DB. SQLite 파일 하나(search.db)에 레코드와 FTS5 색인을 둔다.
//! 원본에서 언제든 다시 만들 수 있으므로 손상되면 지우고 재색인하면 된다.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Mutex;

use anyhow::Context;
use ewm_core_api::{
    ListFilter, ListOrder, Query, QueryError, Record, RecordSummary, SearchHit, SearchRequest, SourceRef,
};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};

pub const HL_START: char = '\u{1}';
pub const HL_END: char = '\u{2}';

const SCHEMA_VERSION: i64 = 1;
/// 어댑터가 만드는 레코드 모양이 바뀌면 올린다. 다르면 다음 색인 때 모든 파일을 다시 읽는다
/// (3: 작업 문서 kind = "workdoc", 체크 항목 수 필드, 파일 시각 밀리초).
const CONTENT_VERSION: &str = "3";

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS records (
    uid TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    tags TEXT NOT NULL,
    fields TEXT NOT NULL,
    source_id TEXT NOT NULL,
    source_path TEXT NOT NULL,
    location TEXT,
    updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_records_source ON records(source_id, source_path);
CREATE INDEX IF NOT EXISTS idx_records_kind ON records(kind, updated_at);
CREATE TABLE IF NOT EXISTS record_tags (uid TEXT NOT NULL, tag TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS idx_tags_uid ON record_tags(uid);
CREATE INDEX IF NOT EXISTS idx_tags_tag ON record_tags(tag);
CREATE TABLE IF NOT EXISTS record_links (from_uid TEXT NOT NULL, to_uid TEXT NOT NULL, relation TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS idx_links_from ON record_links(from_uid);
CREATE INDEX IF NOT EXISTS idx_links_to ON record_links(to_uid);
CREATE TABLE IF NOT EXISTS files (
    source_id TEXT NOT NULL,
    path TEXT NOT NULL,
    mtime INTEGER NOT NULL,
    size INTEGER NOT NULL,
    PRIMARY KEY (source_id, path)
);
CREATE VIRTUAL TABLE IF NOT EXISTS records_fts USING fts5(
    uid UNINDEXED, kind UNINDEXED, title, body, tags,
    tokenize = 'trigram'
);
"#;

pub struct Store {
    conn: Mutex<Connection>,
}

/// 파일 상태 (수정 시각, 크기). 바뀐 파일만 다시 읽는 데 쓴다.
pub type FileState = (i64, i64);

impl Store {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("폴더를 만들 수 없음: {}", dir.display()))?;
        }
        let conn = Connection::open(path).with_context(|| format!("검색 DB를 열 수 없음: {}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> anyhow::Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> anyhow::Result<Self> {
        conn.execute_batch(SCHEMA).context("검색 DB 스키마 생성 실패 (FTS5 trigram 지원 필요)")?;
        let ver: Option<String> = conn
            .query_row("SELECT value FROM meta WHERE key='schema_version'", [], |r| r.get(0))
            .optional()?;
        if ver.is_none() {
            conn.execute(
                "INSERT INTO meta(key, value) VALUES('schema_version', ?1)",
                params![SCHEMA_VERSION.to_string()],
            )?;
        }
        let content: Option<String> = conn
            .query_row("SELECT value FROM meta WHERE key='content_version'", [], |r| r.get(0))
            .optional()?;
        if content.as_deref() != Some(CONTENT_VERSION) {
            // 파일 상태만 지우면 다음 색인이 모든 파일을 새로 읽어 레코드를 바꾼다 (검색은 그동안 예전 내용으로 동작)
            conn.execute("DELETE FROM files", [])?;
            conn.execute(
                "INSERT INTO meta(key, value) VALUES('content_version', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![CONTENT_VERSION],
            )?;
        }
        Ok(Self { conn: Mutex::new(conn) })
    }

    pub fn file_states(&self, source_id: &str) -> anyhow::Result<HashMap<String, FileState>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT path, mtime, size FROM files WHERE source_id = ?1")?;
        let rows = stmt.query_map(params![source_id], |r| Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?))))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 파일 하나에서 나온 레코드를 통째로 바꾼다. 다른 파일과 uid가 겹치면 경고를 돌려준다.
    pub fn replace_file(
        &self,
        source_id: &str,
        path: &str,
        state: FileState,
        records: &[Record],
    ) -> anyhow::Result<Vec<String>> {
        let mut warnings = Vec::new();
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        delete_file_records(&tx, source_id, path)?;
        for r in records {
            let owner: Option<(String, String)> = tx
                .query_row("SELECT source_id, source_path FROM records WHERE uid = ?1", params![r.uid], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })
                .optional()?;
            if let Some((sid, sp)) = owner {
                warnings.push(format!(
                    "ID 중복: '{}' 가 {}:{} 와 {}:{} 에 있음. 앞의 것을 유지합니다.",
                    r.uid, sid, sp, source_id, path
                ));
                continue;
            }
            insert_record(&tx, r)?;
        }
        tx.execute(
            "INSERT INTO files(source_id, path, mtime, size) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(source_id, path) DO UPDATE SET mtime = excluded.mtime, size = excluded.size",
            params![source_id, path, state.0, state.1],
        )?;
        tx.commit()?;
        Ok(warnings)
    }

    pub fn remove_file(&self, source_id: &str, path: &str) -> anyhow::Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        delete_file_records(&tx, source_id, path)?;
        tx.execute("DELETE FROM files WHERE source_id = ?1 AND path = ?2", params![source_id, path])?;
        tx.commit()?;
        Ok(())
    }

    /// 모든 데이터를 지운다 (전체 재색인 전에 사용).
    pub fn clear(&self) -> anyhow::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            "DELETE FROM records; DELETE FROM record_tags; DELETE FROM record_links;
             DELETE FROM files; DELETE FROM records_fts;",
        )?;
        Ok(())
    }

    /// 설정에서 빠진 원본의 데이터를 지운다.
    pub fn remove_sources_except(&self, keep: &[String]) -> anyhow::Result<()> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT DISTINCT source_id FROM files")?;
        let ids: Vec<String> = stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        drop(stmt);
        drop(conn);
        for id in ids.into_iter().filter(|id| !keep.contains(id)) {
            let paths: Vec<String> = self.file_states(&id)?.into_keys().collect();
            for p in paths {
                self.remove_file(&id, &p)?;
            }
        }
        Ok(())
    }

    fn q<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, QueryError> {
        let conn = self.conn.lock().unwrap();
        f(&conn).map_err(|e| QueryError(e.to_string()))
    }
}

fn delete_file_records(tx: &Connection, source_id: &str, path: &str) -> rusqlite::Result<()> {
    let sub = "SELECT uid FROM records WHERE source_id = ?1 AND source_path = ?2";
    tx.execute(&format!("DELETE FROM records_fts WHERE uid IN ({sub})"), params![source_id, path])?;
    tx.execute(&format!("DELETE FROM record_tags WHERE uid IN ({sub})"), params![source_id, path])?;
    tx.execute(&format!("DELETE FROM record_links WHERE from_uid IN ({sub})"), params![source_id, path])?;
    tx.execute("DELETE FROM records WHERE source_id = ?1 AND source_path = ?2", params![source_id, path])?;
    Ok(())
}

fn insert_record(tx: &Connection, r: &Record) -> rusqlite::Result<()> {
    let tags = serde_json::to_string(&r.tags).unwrap_or_else(|_| "[]".into());
    let fields = serde_json::to_string(&r.fields).unwrap_or_else(|_| "{}".into());
    tx.execute(
        "INSERT INTO records(uid, kind, title, body, tags, fields, source_id, source_path, location, updated_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            r.uid,
            r.kind,
            r.title,
            r.body,
            tags,
            fields,
            r.source.source_id,
            r.source.path,
            r.source.location,
            r.updated_at
        ],
    )?;
    // 필드 값도 검색되도록 색인 본문 뒤에 붙인다 (예: vendor=HPE, version=9.6).
    // `_` 로 시작하는 필드는 내부용이라 검색 대상에서 뺀다.
    let field_text: String =
        r.fields.iter().filter(|(k, _)| !k.starts_with('_')).map(|(_, v)| v.as_str()).collect::<Vec<_>>().join(" ");
    tx.execute(
        "INSERT INTO records_fts(uid, kind, title, body, tags) VALUES(?1, ?2, ?3, ?4, ?5)",
        params![r.uid, r.kind, r.title, format!("{}\n{}", r.body, field_text), r.tags.join(" ")],
    )?;
    for t in &r.tags {
        tx.execute("INSERT INTO record_tags(uid, tag) VALUES(?1, ?2)", params![r.uid, t])?;
    }
    for l in &r.links {
        tx.execute(
            "INSERT INTO record_links(from_uid, to_uid, relation) VALUES(?1, ?2, ?3)",
            params![r.uid, l.to_uid, l.relation],
        )?;
    }
    Ok(())
}

const SUMMARY_COLS: &str = "r.uid, r.kind, r.title, r.tags, r.fields, r.source_id, r.source_path, r.location, r.updated_at";

fn summary_from_row(row: &Row) -> rusqlite::Result<RecordSummary> {
    let tags: String = row.get(3)?;
    let fields: String = row.get(4)?;
    Ok(RecordSummary {
        uid: row.get(0)?,
        kind: row.get(1)?,
        title: row.get(2)?,
        tags: serde_json::from_str(&tags).unwrap_or_default(),
        fields: serde_json::from_str::<BTreeMap<String, String>>(&fields).unwrap_or_default(),
        source: SourceRef { source_id: row.get(5)?, path: row.get(6)?, location: row.get(7)? },
        updated_at: row.get(8)?,
    })
}

/// 검색어를 해석한 결과.
#[derive(Debug, Default, PartialEq)]
pub struct ParsedQuery {
    /// 3글자 이상: FTS5 trigram 색인으로 찾음
    pub long_terms: Vec<String>,
    /// 1~2글자: LIKE 로 찾음
    pub short_terms: Vec<String>,
    pub kind: Option<String>,
    pub tags: Vec<String>,
    /// key:value 형태의 필드 조건
    pub fields: Vec<(String, String)>,
}

pub fn parse_query(q: &str) -> ParsedQuery {
    let mut p = ParsedQuery::default();
    for tok in split_terms(q) {
        if let Some((k, v)) = tok.split_once(':') {
            let k = k.to_lowercase();
            if !v.is_empty() && !k.is_empty() && !k.contains(char::is_whitespace) && !tok.starts_with('"') {
                match k.as_str() {
                    "kind" => {
                        p.kind = Some(v.to_string());
                        continue;
                    }
                    "tag" => {
                        p.tags.push(v.to_string());
                        continue;
                    }
                    _ if k.chars().all(|c| c.is_alphanumeric() || c == '_') && !k.chars().all(|c| c.is_ascii_digit()) => {
                        let v = v.trim_matches('"');
                        if !v.is_empty() {
                            p.fields.push((k, v.to_string()));
                        }
                        continue;
                    }
                    _ => {}
                }
            }
        }
        let t = tok.trim_matches('"').to_string();
        if t.is_empty() {
            continue;
        }
        if t.chars().count() >= 3 {
            p.long_terms.push(t);
        } else {
            p.short_terms.push(t);
        }
    }
    p
}

/// 공백으로 나누되 "따옴표 묶음"은 한 단어로 본다.
fn split_terms(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in q.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                cur.push(c);
            }
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn fts_phrase(t: &str) -> String {
    format!("\"{}\"", t.replace('"', "\"\""))
}

fn like_pattern(t: &str) -> String {
    let esc = t.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    format!("%{esc}%")
}

/// 검색 결과 미리보기용으로 Markdown 기호를 걷어낸다.
fn clean_for_snippet(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("```") || t.starts_with("~~~") || t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
            continue;
        }
        let t = t.trim_start_matches('#').trim_start_matches("> ").trim();
        if t.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&t.replace("**", ""));
    }
    out
}

/// 본문에서 가장 먼저 나오는 검색어 주변을 잘라, 그 안의 모든 검색어에 강조 표시를 붙인다.
pub fn make_snippet(text: &str, terms: &[String], width: usize) -> String {
    let text = clean_for_snippet(text);
    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = chars.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let mut terms: Vec<Vec<char>> = terms
        .iter()
        .map(|t| t.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect::<Vec<_>>())
        .filter(|t| !t.is_empty() && t.len() <= lower.len())
        .collect();
    terms.sort_by_key(|t| std::cmp::Reverse(t.len()));
    let find_at = |i: usize| terms.iter().find(|t| i + t.len() <= lower.len() && lower[i..i + t.len()] == t[..]).map(|t| t.len());

    let first = (0..lower.len()).find(|&i| find_at(i).is_some());
    let Some(pos) = first else {
        let mut s: String = chars.iter().take(width * 2).collect();
        if chars.len() > width * 2 {
            s.push('…');
        }
        return s;
    };
    let start = pos.saturating_sub(width);
    let end = (pos + width * 2).min(chars.len());
    let mut s = String::new();
    if start > 0 {
        s.push('…');
    }
    let mut i = start;
    while i < end {
        if let Some(len) = find_at(i) {
            let stop = (i + len).min(chars.len());
            s.push(HL_START);
            s.extend(&chars[i..stop]);
            s.push(HL_END);
            i = stop;
        } else {
            s.push(chars[i]);
            i += 1;
        }
    }
    if i < chars.len() {
        s.push('…');
    }
    s
}

impl Query for Store {
    fn search(&self, req: &SearchRequest) -> Result<Vec<SearchHit>, QueryError> {
        let p = parse_query(&req.query);
        let limit = if req.limit == 0 { 50 } else { req.limit };
        let kind = req.kind.clone().or(p.kind.clone());

        let mut conds: Vec<String> = Vec::new();
        let mut args: Vec<String> = Vec::new();
        let use_fts = !p.long_terms.is_empty();
        if use_fts {
            conds.push("records_fts MATCH ?".into());
            args.push(p.long_terms.iter().map(|t| fts_phrase(t)).collect::<Vec<_>>().join(" AND "));
        }
        for t in &p.short_terms {
            conds.push("(f.title LIKE ? ESCAPE '\\' OR f.body LIKE ? ESCAPE '\\' OR f.tags LIKE ? ESCAPE '\\')".into());
            let pat = like_pattern(t);
            args.extend([pat.clone(), pat.clone(), pat]);
        }
        if let Some(k) = &kind {
            conds.push("r.kind = ?".into());
            args.push(k.clone());
        }
        for t in &p.tags {
            conds.push("EXISTS (SELECT 1 FROM record_tags rt WHERE rt.uid = r.uid AND rt.tag = ? COLLATE NOCASE)".into());
            args.push(t.clone());
        }
        for (k, v) in &p.fields {
            conds.push("json_extract(r.fields, ?) LIKE ? ESCAPE '\\'".into());
            args.push(format!("$.\"{}\"", k.replace('"', "")));
            args.push(like_pattern(v));
        }
        if conds.is_empty() {
            return Ok(Vec::new());
        }

        let order = if use_fts { "bm25(records_fts, 0.0, 0.0, 10.0, 1.0, 5.0)" } else { "r.updated_at DESC" };
        let sql = format!(
            "SELECT {SUMMARY_COLS}, r.body FROM records_fts f JOIN records r ON r.uid = f.uid
             WHERE {} ORDER BY {order} LIMIT {limit}",
            conds.join(" AND ")
        );
        let all_terms: Vec<String> = p.long_terms.iter().chain(p.short_terms.iter()).cloned().collect();
        self.q(|c| {
            let mut stmt = c.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(args.iter()), |row| {
                let rec = summary_from_row(row)?;
                let raw: String = row.get(9)?;
                Ok((rec, raw))
            })?;
            let mut hits = Vec::new();
            for r in rows {
                let (record, raw) = r?;
                let mut snippet = make_snippet(&raw, &all_terms, 40);
                if !snippet.contains(HL_START) {
                    // 본문에 없으면 속성(고객사, 시리얼 등)에서 찾은 것이므로 그 속성을 보여준다.
                    let props: Vec<String> = record
                        .fields
                        .iter()
                        .filter(|(k, _)| !matches!(k.as_str(), "open_url" | "doc_uid" | "folder"))
                        .map(|(k, v)| format!("{k}: {v}"))
                        .collect();
                    let alt = make_snippet(&props.join(" · "), &all_terms, 40);
                    if alt.contains(HL_START) {
                        snippet = alt;
                    }
                }
                hits.push(SearchHit { record, snippet });
            }
            Ok(hits)
        })
    }

    fn list(&self, filter: &ListFilter, order: ListOrder, limit: usize) -> Result<Vec<RecordSummary>, QueryError> {
        let mut conds = vec!["1=1".to_string()];
        let mut args: Vec<String> = Vec::new();
        if let Some(k) = &filter.kind {
            conds.push("r.kind = ?".into());
            args.push(k.clone());
        }
        if let Some(t) = &filter.tag {
            conds.push("EXISTS (SELECT 1 FROM record_tags rt WHERE rt.uid = r.uid AND rt.tag = ? COLLATE NOCASE)".into());
            args.push(t.clone());
        }
        if let Some(pre) = &filter.path_prefix {
            conds.push("r.source_path LIKE ? ESCAPE '\\'".into());
            let esc = pre.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
            args.push(format!("{esc}%"));
        }
        if let Some(t) = &filter.text {
            conds.push("(r.title LIKE ? ESCAPE '\\' OR r.body LIKE ? ESCAPE '\\')".into());
            args.push(like_pattern(t));
            args.push(like_pattern(t));
        }
        let order = match order {
            ListOrder::RecentlyUpdated => "r.updated_at DESC, r.title",
            ListOrder::Title => "r.source_path, length(r.location), r.location, r.title",
        };
        let limit = if limit == 0 { 500 } else { limit };
        let sql = format!(
            "SELECT {SUMMARY_COLS} FROM records r WHERE {} ORDER BY {order} LIMIT {limit}",
            conds.join(" AND ")
        );
        self.q(|c| {
            let mut stmt = c.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(args.iter()), summary_from_row)?;
            rows.collect()
        })
    }

    fn get(&self, uid: &str) -> Result<Option<Record>, QueryError> {
        let rec = self.q(|c| {
            c.query_row(
                &format!("SELECT {SUMMARY_COLS}, r.body FROM records r WHERE r.uid = ?1"),
                params![uid],
                |row| Ok((summary_from_row(row)?, row.get::<_, String>(9)?)),
            )
            .optional()
        })?;
        let Some((s, body)) = rec else { return Ok(None) };
        let links = self.q(|c| {
            let mut stmt = c.prepare("SELECT to_uid, relation FROM record_links WHERE from_uid = ?1")?;
            let rows = stmt.query_map(params![uid], |r| {
                Ok(ewm_core_api::Link { to_uid: r.get(0)?, relation: r.get(1)? })
            })?;
            rows.collect::<Result<Vec<_>, _>>()
        })?;
        Ok(Some(Record {
            uid: s.uid,
            kind: s.kind,
            title: s.title,
            body,
            tags: s.tags,
            fields: s.fields,
            links,
            source: s.source,
            updated_at: s.updated_at,
        }))
    }

    fn linked(&self, uid: &str) -> Result<Vec<RecordSummary>, QueryError> {
        self.q(|c| {
            let mut stmt = c.prepare(&format!(
                "SELECT {SUMMARY_COLS} FROM records r WHERE r.uid != ?1 AND (
                    r.uid IN (SELECT to_uid FROM record_links WHERE from_uid = ?1)
                 OR r.uid IN (SELECT from_uid FROM record_links WHERE to_uid = ?1))
                 ORDER BY r.kind, r.title LIMIT 200"
            ))?;
            let rows = stmt.query_map(params![uid], summary_from_row)?;
            rows.collect()
        })
    }

    fn count(&self, kind: Option<&str>) -> Result<usize, QueryError> {
        self.q(|c| match kind {
            Some(k) => c.query_row("SELECT COUNT(*) FROM records WHERE kind = ?1", params![k], |r| r.get::<_, i64>(0)),
            None => c.query_row("SELECT COUNT(*) FROM records", [], |r| r.get::<_, i64>(0)),
        })
        .map(|n| n as usize)
    }

    fn tags(&self, kind: &str) -> Result<Vec<(String, usize)>, QueryError> {
        self.q(|c| {
            let mut stmt = c.prepare(
                "SELECT rt.tag, COUNT(*) FROM record_tags rt JOIN records r ON r.uid = rt.uid
                 WHERE r.kind = ?1 GROUP BY rt.tag ORDER BY COUNT(*) DESC, rt.tag LIMIT 100",
            )?;
            let rows = stmt.query_map(params![kind], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as usize)))?;
            rows.collect()
        })
    }

    fn folders(&self, kind: &str) -> Result<Vec<(String, usize)>, QueryError> {
        let paths: Vec<String> = self.q(|c| {
            let mut stmt = c.prepare("SELECT source_path FROM records WHERE kind = ?1")?;
            let rows = stmt.query_map(params![kind], |r| r.get(0))?;
            rows.collect()
        })?;
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for p in paths {
            if let Some((top, _)) = p.split_once('/') {
                *counts.entry(top.to_string()).or_default() += 1;
            }
        }
        Ok(counts.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ewm_core_api::Link;

    fn rec(uid: &str, kind: &str, title: &str, body: &str, path: &str) -> Record {
        Record {
            uid: uid.into(),
            kind: kind.into(),
            title: title.into(),
            body: body.into(),
            tags: vec!["kernel".into()],
            fields: BTreeMap::from([("vendor".into(), "Red Hat".into())]),
            links: vec![],
            source: SourceRef { source_id: "vault".into(), path: path.into(), location: None },
            updated_at: 100,
        }
    }

    fn store_with_docs() -> Store {
        let s = Store::open_in_memory().unwrap();
        s.replace_file(
            "vault",
            "Linux/a.md",
            (1, 1),
            &[rec("A", "doc", "RHEL 9 커널 업데이트", "업데이트 후 서버를 재시작했음. grubby --info=ALL 로 확인", "Linux/a.md")],
        )
        .unwrap();
        let mut b = rec("B", "doc", "NIC 장애 조치", "Link Down 발생 시 케이블과 스위치 포트를 확인", "Network/b.md");
        b.tags = vec!["nic".into()];
        b.fields = BTreeMap::from([("vendor".into(), "HPE".into())]);
        b.links = vec![Link { to_uid: "A".into(), relation: "wikilink".into() }];
        s.replace_file("vault", "Network/b.md", (1, 1), &[b]).unwrap();
        s
    }

    fn uids(hits: &[SearchHit]) -> Vec<String> {
        hits.iter().map(|h| h.record.uid.clone()).collect()
    }

    fn search(s: &Store, q: &str) -> Vec<SearchHit> {
        s.search(&SearchRequest { query: q.into(), ..Default::default() }).unwrap()
    }

    #[test]
    fn korean_partial_word_matches() {
        let s = store_with_docs();
        assert_eq!(uids(&search(&s, "재시작")), vec!["A"]);
    }

    #[test]
    fn two_char_term_uses_like_fallback() {
        let s = store_with_docs();
        assert_eq!(uids(&search(&s, "장애")), vec!["B"]);
        let hits = search(&s, "장애");
        assert!(hits[0].snippet.is_empty() || !hits[0].snippet.contains(HL_START) || hits[0].snippet.contains("장애"));
    }

    #[test]
    fn command_and_snippet_highlight() {
        let s = store_with_docs();
        let hits = search(&s, "grubby");
        assert_eq!(uids(&hits), vec!["A"]);
        assert!(hits[0].snippet.contains(&format!("{HL_START}grubby{HL_END}")), "{}", hits[0].snippet);
    }

    #[test]
    fn mixed_long_and_short_terms() {
        let s = store_with_docs();
        assert_eq!(uids(&search(&s, "장애 Link")), vec!["B"]);
        assert!(search(&s, "장애 grubby").is_empty());
    }

    #[test]
    fn filters_kind_tag_field() {
        let s = store_with_docs();
        assert_eq!(uids(&search(&s, "tag:nic 확인")), vec!["B"]);
        assert_eq!(uids(&search(&s, "vendor:hpe 확인")), vec!["B"]);
        assert!(search(&s, "kind:device 확인").is_empty());
        assert_eq!(search(&s, "확인").len(), 2);
    }

    #[test]
    fn field_values_are_searchable() {
        let s = store_with_docs();
        assert_eq!(uids(&search(&s, "Red Hat")), vec!["A"]);
    }

    #[test]
    fn replace_and_remove_file() {
        let s = store_with_docs();
        s.replace_file("vault", "Linux/a.md", (2, 2), &[rec("A2", "doc", "다른 문서", "내용 없음", "Linux/a.md")])
            .unwrap();
        assert!(search(&s, "재시작").is_empty());
        assert_eq!(s.count(None).unwrap(), 2);
        s.remove_file("vault", "Linux/a.md").unwrap();
        assert_eq!(s.count(None).unwrap(), 1);
        assert_eq!(s.file_states("vault").unwrap().len(), 1);
    }

    #[test]
    fn duplicate_uid_warns_and_keeps_first() {
        let s = store_with_docs();
        let w = s.replace_file("vault", "Other/c.md", (1, 1), &[rec("A", "doc", "중복", "x", "Other/c.md")]).unwrap();
        assert_eq!(w.len(), 1);
        assert_eq!(s.get("A").unwrap().unwrap().title, "RHEL 9 커널 업데이트");
    }

    #[test]
    fn linked_both_directions() {
        let s = store_with_docs();
        assert_eq!(s.linked("A").unwrap()[0].uid, "B");
        assert_eq!(s.linked("B").unwrap()[0].uid, "A");
    }

    #[test]
    fn list_tags_folders() {
        let s = store_with_docs();
        let f = ListFilter { kind: Some("doc".into()), path_prefix: Some("Network/".into()), ..Default::default() };
        assert_eq!(s.list(&f, ListOrder::Title, 0).unwrap().len(), 1);
        assert_eq!(s.folders("doc").unwrap(), vec![("Linux".into(), 1), ("Network".into(), 1)]);
        assert_eq!(s.tags("doc").unwrap().len(), 2);
    }

    #[test]
    fn parse_query_variants() {
        let p = parse_query("kind:doc tag:grub 커널 업데이트 OS \"two words\" vendor:HPE");
        assert_eq!(p.kind.as_deref(), Some("doc"));
        assert_eq!(p.tags, vec!["grub"]);
        assert_eq!(p.fields, vec![("vendor".into(), "HPE".into())]);
        let p2 = parse_query("customer:\"가나다 전자\" 고객사:라마바");
        assert_eq!(p2.fields, vec![("customer".into(), "가나다 전자".into()), ("고객사".into(), "라마바".into())]);
        assert_eq!(p.long_terms, vec!["업데이트", "two words"]);
        assert_eq!(p.short_terms, vec!["커널", "OS"]);
        // 시간처럼 생긴 값은 필드 조건이 아니라 검색어
        let p = parse_query("10:30");
        assert!(p.fields.is_empty());
        assert_eq!(p.long_terms, vec!["10:30"]);
    }

    #[test]
    fn fts_special_characters_do_not_break() {
        let s = store_with_docs();
        for q in ["--info=ALL", "\"", "a\"b\"c", "(*)", "NEAR(", "%_%"] {
            let _ = s.search(&SearchRequest { query: q.into(), ..Default::default() }).unwrap();
        }
        assert_eq!(uids(&search(&s, "--info=ALL")), vec!["A"]);
    }

    #[test]
    fn snippet_marks_every_term_and_strips_markdown() {
        let s = make_snippet("# 제목\n\n```bash\nip -br link\nethtool ens1 | grep link\n```", &["link".into()], 40);
        assert!(!s.contains("```"));
        assert!(!s.starts_with('#'));
        assert_eq!(s.matches(HL_START).count(), 2, "{s}");
    }
}
