include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    fn prop(t: &str, opts: &[(&str, &str)]) -> PropDef {
        serde_json::from_value(json!({"id":"p","name":"P","type":t,"options":opts.iter().map(|(i,n)| json!({"id":i,"name":n,"color":"gray"})).collect::<Vec<_>>()})).unwrap()
    }
    fn w(t: &str, opts: &[(&str, &str)], v: Option<PropValue>) {
        let p = prop(t, opts);
        println!(
            "{t:>12} {:<40} => {}",
            match &v {
                Some(x) => serde_json::to_string(x).unwrap(),
                None => "None".into(),
            },
            match write_property(&p, v.as_ref()) {
                Some(x) => serde_json::to_string(&x).unwrap(),
                None => "None".into(),
            }
        );
    }
    let vals: Vec<Option<PropValue>> = vec![
        None,
        Some(PropValue::Null),
        Some(PropValue::Bool(true)),
        Some(PropValue::Bool(false)),
        Some(PropValue::Number(0.0)),
        Some(PropValue::Number(3.0)),
        Some(PropValue::Number(-1.5)),
        Some(PropValue::Number(1e21)),
        Some(PropValue::Number(f64::NAN)),
        Some(PropValue::Number(f64::INFINITY)),
        Some(PropValue::Text(String::new())),
        Some(PropValue::Text("  ".into())),
        Some(PropValue::Text("hello".into())),
        Some(PropValue::Text(" padded ".into())),
        Some(PropValue::Text("a".into())),
        Some(PropValue::Text("2026-01-02".into())),
        Some(PropValue::Text("2026-01-02/2026-01-05".into())),
        Some(PropValue::Text("5".into())),
        Some(PropValue::Text("a, b".into())),
        Some(PropValue::List(vec![])),
        Some(PropValue::List(vec!["a".into()])),
        Some(PropValue::List(vec!["a".into(), "b".into()])),
        Some(PropValue::List(vec!["a".into(), "a".into()])),
        Some(PropValue::List(vec!["zzz".into()])),
        Some(PropValue::List(vec!["A Page".into(), "dir/Other".into()])),
        Some(PropValue::List(vec!["[[Already]]".into()])),
        Some(PropValue::List(vec!["x|alias".into()])),
        Some(PropValue::List(vec![String::new()])),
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
        "formula",
        "created",
        "edited",
        "rollup",
        "button",
    ] {
        println!("## write {t}");
        for v in vals.iter().cloned() {
            w(t, &[("a", "Alpha"), ("b", "Beta")], v);
        }
    }
    println!("## select with option id equal names");
    for v in [
        PropValue::Text("a".into()),
        PropValue::Text("Alpha".into()),
        PropValue::Text("alpha".into()),
        PropValue::Text("b".into()),
        PropValue::List(vec!["a".into(), "b".into()]),
        PropValue::List(vec!["a".into(), "zzz".into(), "b".into()]),
        PropValue::List(vec!["a".into(), "a".into()]),
    ] {
        w("select", &[("a", "Alpha"), ("b", "Beta")], Some(v.clone()));
        w("multiSelect", &[("a", "Alpha"), ("b", "Beta")], Some(v));
    }
    println!("## option whose name is empty or collides");
    w("select", &[("a", "")], Some(PropValue::Text("a".into())));
    w(
        "select",
        &[("a", "Same"), ("b", "Same")],
        Some(PropValue::Text("b".into())),
    );
    w(
        "multiSelect",
        &[("a", "Same"), ("b", "Same")],
        Some(PropValue::List(vec!["a".into(), "b".into()])),
    );
    println!("## relation limits");
    let many: Vec<String> = (0..600).map(|i| format!("P{i}")).collect();
    let p = prop("relation", &[]);
    let r = write_property(&p, Some(&PropValue::List(many.clone()))).unwrap();
    println!("600 targets -> {} items", r.as_array().unwrap().len());
    let r = write_property(
        &p,
        Some(&PropValue::List(
            (0..500).map(|i| format!("P{i}")).collect(),
        )),
    )
    .unwrap();
    println!("500 targets -> {} items", r.as_array().unwrap().len());
    let p1: PropDef = serde_json::from_value(
        json!({"id":"p","name":"P","type":"relation","relation":{"database":"d","limit":1}}),
    )
    .unwrap();
    println!(
        "limit 1 two targets: {:?}",
        write_property(&p1, Some(&PropValue::List(vec!["a".into(), "b".into()])))
    );
    let pr: PropDef = serde_json::from_value(
        json!({"id":"p","name":"P","type":"relation","relation":{"database":"d","reverseOf":"x"}}),
    )
    .unwrap();
    println!(
        "reverse relation: {:?}",
        write_property(&pr, Some(&PropValue::List(vec!["a".into()])))
    );
}
