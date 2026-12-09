include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    let db: DatabaseDef = serde_json::from_value(json!({"properties":[{"id":"t1","name":"title","type":"text"},{"id":"t2","name":"icon","type":"text"},{"id":"t3","name":"zed","type":"text"},{"id":"t4","name":"tags","type":"text"}],"views":[]})).unwrap();
    let mut m = PageMeta::new("pid".into(), None, "A.md".into());
    m.title = "Other".into();
    m.icon = Some("I".into());
    m.tags = vec!["x".into()];
    m.properties
        .insert("t1".into(), PropValue::Text("q".into()));
    m.properties
        .insert("t2".into(), PropValue::Text("r".into()));
    m.properties
        .insert("t3".into(), PropValue::Text("s".into()));
    m.properties
        .insert("t4".into(), PropValue::Text("u".into()));
    let r = managed_frontmatter(&m, "Note", Some(&db));
    println!("{}", serde_json::to_string(&r).unwrap());
    let keys: Vec<_> = r.keys().collect();
    println!("{keys:?}");
}
