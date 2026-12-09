use basa_core::page_file::*;
use basa_core::model::*;
use basa_core::report::Report;
use serde_json::{json, Value};
fn rp(r: &ReadPage) -> String {
    let reports: Vec<Value> = r.reports.iter().map(|x| serde_json::to_value(x).unwrap()).collect();
    format!("title={:?} icon={:?} cover={:?} kind={:?} tags={:?} id={:?} order_key={:?} favorite_key={:?} hide_tasks={}\n    database={}\n    data={}\n    extra={}\n    source: key_order={:?} raw_data={} raw_head={:?} raw_yaml={:?} body={:?} aliases={:?}\n    body={:?} error={:?}\n    reports={}",
        r.title, r.icon, r.cover, r.kind, r.tags, r.id, r.order_key, r.favorite_key, r.hide_tasks,
        r.database.as_ref().map_or("None".into(), |d| serde_json::to_string(d).unwrap()),
        serde_json::to_string(&r.data).unwrap(), serde_json::to_string(&r.extra).unwrap(),
        r.source.key_order, r.source.raw_data.as_ref().map_or("None".into(), |d| serde_json::to_string(d).unwrap()), r.source.raw_head, r.source.raw_yaml, r.source.body, r.source.aliases,
        r.body, r.error, serde_json::to_string(&reports).unwrap())
}
fn run(label: &str, text: &str) { println!("## {label}: {:?}\n    {}", text, rp(&read_page_text(text))); }
fn trunc(s: &str) -> String { let n = s.chars().count(); if n > 60 { format!("{}…[{} chars]", s.chars().take(30).collect::<String>(), n) } else { s.to_string() } }
fn cp(label: &str, text: &str) {
    let r = read_page_text(text);
    let t = |o: &Option<String>| match o { Some(s) => format!("Some({:?}; chars={} utf16={})", trunc(s), s.chars().count(), s.encode_utf16().count()), None => "None".into() };
    let reports: Vec<String> = r.reports.iter().map(|x| match x { Report::Other { code, message } => format!("{code}: {message}"), o => format!("{o:?}") }).collect();
    println!("## {label}\n    title={} icon={} cover={} kind={:?} tags={:?} id={:?} order={:?} fav={:?} hide={}\n    extra={} db={} error={:?} reports={:?}", t(&r.title), t(&r.icon), t(&r.cover), r.kind, r.tags, r.id, r.order_key, r.favorite_key, r.hide_tasks, trunc(&serde_json::to_string(&r.extra).unwrap()), r.database.is_some(), r.error, reports);
}
