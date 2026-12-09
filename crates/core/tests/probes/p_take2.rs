include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    let raws = vec![
        json!(null),
        json!(""),
        json!("  "),
        json!([]),
        json!({}),
        json!(false),
        json!(true),
        json!(0),
        json!("abc"),
        json!([null]),
        json!([""]),
        json!(["a"]),
        json!([[]]),
        json!({"a":1}),
        json!(["  "]),
    ];
    for t in [
        "text",
        "url",
        "number",
        "checkbox",
        "date",
        "select",
        "multiSelect",
        "relation",
    ] {
        let mut row = vec![];
        for raw in &raws {
            let mut d: DatabaseDef = serde_json::from_value(
                json!({"properties":[{"id":"p","name":"P","type":t,"options":[]}],"views":[]}),
            )
            .unwrap();
            let mut ex = serde_json::Map::new();
            ex.insert("P".into(), raw.clone());
            let mut props = std::collections::BTreeMap::new();
            let mut mk = || "o".to_string();
            take_properties(&mut d, &mut ex, &mut props, &mut mk);
            row.push(format!(
                "{} -> {} {}",
                raw,
                if ex.contains_key("P") {
                    "KEPT-IN-EXTRA".to_string()
                } else {
                    "removed".into()
                },
                props
                    .get("p")
                    .map_or("-".into(), |v| serde_json::to_string(v).unwrap())
            ));
        }
        println!("## {t}\n   {}", row.join("\n   "));
    }
}
