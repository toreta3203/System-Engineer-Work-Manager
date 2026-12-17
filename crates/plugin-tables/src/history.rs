//! 작업 이력 (`/p/history`): 고객사·프로젝트별로 작업 문서, 장애 이력, 작업 일정, 기술 문서를 시간순으로 모아 본다.
//! 읽기만 한다. 주소에 고객사·프로젝트·유형·기간이 남아 즐겨찾기로 다시 열 수 있다.

use std::collections::BTreeMap;

use ewm_adapter_excel::CUSTOMER_FIELD;
use ewm_core_api::*;

use crate::{norm_date, row_href, short_date, today_days, ymd};

/// 유형 (주소 값, 화면 이름, 레코드 종류)
const TYPES: &[(&str, &str, &str)] =
    &[("work", "작업 문서", "workdoc"), ("incident", "장애", "incident"), ("schedule", "일정", "schedule"), ("doc", "기술 문서", "doc")];

/// 기간 (주소 값, 화면 이름)
const PERIODS: &[(&str, &str)] = &[("", "전체 기간"), ("year", "올해"), ("3m", "최근 3개월")];

/// 프로젝트가 없는 작업 문서를 고를 때의 주소 값
pub const NO_PROJECT: &str = "-";

/// 고객사 이름 비교용: 대소문자·띄어쓰기 무시 ("애큐온 저축은행" = "애큐온저축은행")
pub fn customer_key(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
}

/// 이력 한 건
struct Entry {
    date: String,
    kind: &'static str,
    customers: Vec<String>,
    project: String,
    item: Item,
}

fn date_of(r: &RecordSummary) -> String {
    let f = &r.fields;
    let raw = match r.kind.as_str() {
        "workdoc" => f.get("work_date").or(f.get("created")),
        "doc" => f.get("date").or(f.get("updated")).or(f.get("created")),
        "incident" => f.get("발생일").or(f.get("_date")),
        _ => f.get("_date").or(f.get("날짜")),
    };
    let d = norm_date(raw.map(String::as_str).unwrap_or(""));
    if d.len() == 10 {
        return d;
    }
    // 날짜 속성이 없으면 마지막 수정일
    ymd((r.updated_at + 9 * 3600).div_euclid(86_400))
}

fn entry(r: &RecordSummary) -> Option<Entry> {
    let kind = TYPES.iter().find(|(_, _, k)| *k == r.kind)?.0;
    let customers: Vec<String> = r
        .fields
        .get(CUSTOMER_FIELD)
        .map(|c| c.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect())
        .unwrap_or_default();
    if customers.is_empty() {
        return None;
    }
    let date = date_of(r);
    let f = &r.fields;
    let label = TYPES.iter().find(|t| t.0 == kind).map(|t| t.1).unwrap_or("");
    let project = f.get("project").map(|p| p.trim().to_string()).unwrap_or_default();
    let mut sub = vec![short_date(&date), label.to_string()];
    let (href, badge) = match kind {
        "work" => {
            if !project.is_empty() {
                sub.push(project.clone());
            }
            if let Some(t) = f.get("target").filter(|t| !t.trim().is_empty()) {
                sub.push(t.trim().to_string());
            }
            let total: usize = f.get("_tasks_total").and_then(|t| t.parse().ok()).unwrap_or(0);
            if total > 0 {
                let done: usize = f.get("_tasks_done").and_then(|t| t.parse().ok()).unwrap_or(0);
                sub.push(format!("체크 {done}/{total}"));
            }
            (format!("/p/doc?uid={}", url_encode(&r.uid)), f.get("status").filter(|s| !s.trim().is_empty()).cloned())
        }
        "doc" => (format!("/p/doc?uid={}", url_encode(&r.uid)), f.get("category").filter(|s| !s.trim().is_empty()).cloned()),
        "schedule" => {
            if let Some(t) = f.get("시간").filter(|t| !t.is_empty()) {
                sub[0] = format!("{} {t}", sub[0]);
            }
            (row_href(&r.uid), f.get("상태").cloned())
        }
        _ => (row_href(&r.uid), f.get("상태").or(f.get("조치 상태")).cloned()),
    };
    Some(Entry { date, kind, customers, project, item: Item { title: r.title.clone(), subtitle: Some(sub.join(" · ")), href: Some(href), badge } })
}

fn href(customer: &str, project: &str, ty: &str, period: &str) -> String {
    let mut q: Vec<String> = Vec::new();
    for (k, v) in [("customer", customer), ("project", project), ("type", ty), ("period", period)] {
        if !v.is_empty() {
            q.push(format!("{k}={}", url_encode(v)));
        }
    }
    if q.is_empty() { "/p/history".into() } else { format!("/p/history?{}", q.join("&")) }
}

/// "2026-12-18" → "2026년 12월"
fn month_label(date: &str) -> String {
    match (date.get(0..4), date.get(5..7)) {
        (Some(y), Some(m)) => format!("{y}년 {}월", m.trim_start_matches('0')),
        _ => "날짜 없음".into(),
    }
}

pub struct HistoryPage;

impl PageProvider for HistoryPage {
    fn render(&self, q: &dyn Query, params: &Params) -> Result<PageView, QueryError> {
        let get = |k: &str| params.get(k).map(|v| v.trim().to_string()).unwrap_or_default();
        let (customer, project, ty, period) = (get("customer"), get("project"), get("type"), get("period"));

        let mut all: Vec<Entry> = Vec::new();
        for (_, _, kind) in TYPES {
            for r in q.list(&ListFilter { kind: Some((*kind).into()), ..Default::default() }, ListOrder::RecentlyUpdated, 5000)? {
                all.extend(entry(&r));
            }
        }

        // 고객사: 같은 이름(대소문자·띄어쓰기 무시)끼리 묶고, 가장 많이 쓴 표기로 보인다
        struct Cust {
            names: BTreeMap<String, usize>,
            count: usize,
            work: usize,
            last: String,
        }
        let mut custs: BTreeMap<String, Cust> = BTreeMap::new();
        for e in &all {
            for c in &e.customers {
                let k = customer_key(c);
                let s = custs.entry(k).or_insert(Cust { names: BTreeMap::new(), count: 0, work: 0, last: String::new() });
                *s.names.entry(c.clone()).or_default() += 1;
                s.count += 1;
                if e.kind == "work" {
                    s.work += 1;
                }
                if e.date > s.last {
                    s.last = e.date.clone();
                }
            }
        }
        let shown = |c: &Cust| c.names.iter().max_by_key(|(_, n)| **n).map(|(n, _)| n.clone()).unwrap_or_default();

        // 고객사를 고르지 않았으면: 최근 작업 순 고객사 목록
        if customer.is_empty() {
            let mut list: Vec<&Cust> = custs.values().collect();
            list.sort_by(|a, b| b.last.cmp(&a.last).then(b.count.cmp(&a.count)));
            let mut blocks = vec![Block::Text("고객사를 고르면 작업 문서·장애·일정·기술 문서를 날짜순으로 모아 보여 줍니다.".into())];
            if list.is_empty() {
                blocks.push(Block::Text("고객사가 입력된 기록이 아직 없습니다.".into()));
            } else {
                let mut chips = vec![("전체".to_string(), "/p/history".to_string(), true)];
                for c in &list {
                    let n = shown(c);
                    chips.push((format!("{n} {}", c.count), href(&n, "", "", ""), false));
                }
                blocks.push(Block::Heading("고객사".into()));
                blocks.push(Block::Chips(chips));
                blocks.push(Block::Heading(format!("고객사 {}곳", list.len())));
                blocks.push(Block::Grid(
                    list.iter()
                        .map(|c| {
                            let n = shown(c);
                            Item {
                                title: n.clone(),
                                subtitle: Some(format!("작업 문서 {}건 · 전체 {}건", c.work, c.count)),
                                href: Some(href(&n, "", "", "")),
                                badge: Some(format!("마지막 {}", short_date(&c.last))),
                            }
                        })
                        .collect(),
                ));
            }
            return Ok(PageView { title: "작업 이력".into(), blocks });
        }

        let ck = customer_key(&customer);
        let display = custs.get(&ck).map(shown).unwrap_or_else(|| customer.clone());
        let mine: Vec<&Entry> = all.iter().filter(|e| e.customers.iter().any(|c| customer_key(c) == ck)).collect();

        let mut blocks = vec![Block::Actions(vec![
            ("고객사 목록".into(), "/p/history".into()),
            ("작업 문서 작성".into(), format!("/a/work-new?prop_customer={}", url_encode(&display))),
        ])];

        // 고객사 고르기 (검색·초성 가능한 좁히기 목록)
        let mut sorted: Vec<&Cust> = custs.values().collect();
        sorted.sort_by(|a, b| b.last.cmp(&a.last));
        let mut chips = vec![("전체".to_string(), "/p/history".to_string(), false)];
        for c in sorted {
            let n = shown(c);
            chips.push((format!("{n} {}", c.count), href(&n, "", &ty, &period), customer_key(&n) == ck));
        }
        blocks.push(Block::Heading("고객사".into()));
        blocks.push(Block::Chips(chips));

        // 프로젝트 (작업 문서에 쓰인 것)
        let mut projects: BTreeMap<String, usize> = BTreeMap::new();
        let mut no_project = 0;
        for e in mine.iter().filter(|e| e.kind == "work") {
            if e.project.is_empty() {
                no_project += 1;
            } else {
                *projects.entry(e.project.clone()).or_default() += 1;
            }
        }
        if !projects.is_empty() {
            let mut chips = vec![("전체".to_string(), href(&display, "", &ty, &period), project.is_empty())];
            for (p, n) in &projects {
                chips.push((format!("{p} {n}"), href(&display, p, &ty, &period), *p == project));
            }
            if no_project > 0 {
                chips.push((format!("프로젝트 미지정 {no_project}"), href(&display, NO_PROJECT, &ty, &period), project == NO_PROJECT));
            }
            blocks.push(Block::Heading("프로젝트".into()));
            blocks.push(Block::Chips(chips));
        }

        // 기간
        let today = today_days();
        let from = match period.as_str() {
            "year" => format!("{}-01-01", &ymd(today)[..4]),
            "3m" => ymd(today - 91),
            _ => String::new(),
        };
        let in_scope = |e: &&&Entry| {
            (from.is_empty() || e.date >= from)
                && (project.is_empty()
                    || (e.kind == "work" && (if project == NO_PROJECT { e.project.is_empty() } else { e.project == project })))
        };
        let scoped: Vec<&&Entry> = mine.iter().filter(in_scope).collect();

        // 유형 (밑줄 탭) + 기간 (세그먼트)
        let count = |k: &str| scoped.iter().filter(|e| e.kind == k).count();
        let mut tabs = vec![(format!("모두 {}", scoped.len()), href(&display, &project, "", &period), ty.is_empty())];
        for (k, label, _) in TYPES {
            tabs.push((format!("{label} {}", count(k)), href(&display, &project, k, &period), ty == *k));
        }
        blocks.push(Block::Chips(tabs));
        blocks.push(Block::Chips(PERIODS.iter().map(|(k, l)| (l.to_string(), href(&display, &project, &ty, k), period == *k)).collect()));

        // 요약
        let works: Vec<&&&Entry> = scoped.iter().filter(|e| e.kind == "work").collect();
        let last_work = works.iter().map(|e| e.date.clone()).max();
        let doing = works.iter().filter(|e| e.item.badge.as_deref() == Some("진행 중")).count();
        let mut props = vec![("고객사".to_string(), display.clone())];
        if !project.is_empty() {
            props.push(("프로젝트".into(), if project == NO_PROJECT { "프로젝트 미지정".into() } else { project.clone() }));
        }
        props.push(("작업 문서".into(), format!("{}건 (진행 중 {doing}건)", works.len())));
        props.push(("마지막 작업일".into(), last_work.as_deref().map(short_date).unwrap_or_else(|| "-".into())));
        props.push(("장애 · 일정 · 기술 문서".into(), format!("{}건 · {}건 · {}건", count("incident"), count("schedule"), count("doc"))));
        blocks.push(Block::Properties(props));

        // 시간순 (최신 먼저), 월별로 묶음
        let mut list: Vec<&&Entry> = scoped.into_iter().filter(|e| ty.is_empty() || e.kind == ty).collect();
        list.sort_by(|a, b| b.date.cmp(&a.date));
        if list.is_empty() {
            blocks.push(Block::Text("조건에 맞는 기록이 없습니다.".into()));
        }
        let mut month = String::new();
        let mut items: Vec<Item> = Vec::new();
        for e in list {
            let m = month_label(&e.date);
            if m != month {
                if !items.is_empty() {
                    blocks.push(Block::Items(std::mem::take(&mut items)));
                }
                blocks.push(Block::Heading(m.clone()));
                month = m;
            }
            items.push(e.item.clone());
        }
        if !items.is_empty() {
            blocks.push(Block::Items(items));
        }
        Ok(PageView { title: format!("작업 이력 · {display}"), blocks })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn customer_key_ignores_case_and_spaces() {
        assert_eq!(customer_key("애큐온 저축은행"), customer_key("애큐온저축은행"));
        assert_eq!(customer_key("KCB"), customer_key("kcb "));
        assert_eq!(month_label("2026-03-09"), "2026년 3월");
        assert_eq!(href("KCB", "차세대 구축", "", ""), "/p/history?customer=KCB&project=%EC%B0%A8%EC%84%B8%EB%8C%80%20%EA%B5%AC%EC%B6%95");
    }
}
