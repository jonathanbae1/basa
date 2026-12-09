include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    let names: Vec<String> = (1..=12).map(|i| format!("N{i}")).collect();
    for (label, opts) in [
        ("0 options", json!([])),
        (
            "3 options",
            json!([{"id":"a","name":"A","color":"red"},{"id":"b","name":"B","color":"red"},{"id":"c","name":"C","color":"red"}]),
        ),
    ] {
        for kind in ["multiSelect", "select"] {
            let prop: PropDef =
                serde_json::from_value(json!({"id":"p","name":"P","type":kind,"options":opts}))
                    .unwrap();
            let mut n = 0;
            let mut mk = || {
                n += 1;
                format!("id{n}")
            };
            let r = read_property(&prop, &json!(names), &mut mk);
            println!(
                "{label} {kind}: value={} colors={:?}",
                serde_json::to_string(&r.value).unwrap(),
                r.added.iter().map(|o| o.color.as_str()).collect::<Vec<_>>()
            );
        }
    }
    // select called repeatedly with the same property value: the options of the property are not changed by read_property
    let prop: PropDef = serde_json::from_value(json!({"id":"p","name":"P","type":"select","options":[{"id":"a","name":"A","color":"red"}]})).unwrap();
    let mut mk = || "x".to_string();
    let r = read_property(&prop, &json!("Zed"), &mut mk);
    println!(
        "select 1 option: {:?} prop options after={}",
        r.added.iter().map(|o| o.color.as_str()).collect::<Vec<_>>(),
        prop.options.len()
    );
    for raw in ["  ", "", " a ", "A", "a"] {
        let r = read_property(&prop, &json!(raw), &mut mk);
        println!(
            "select {raw:?} => {}",
            serde_json::to_string(&r.value).unwrap()
        );
    }
    let date: PropDef = serde_json::from_value(json!({"id":"p","name":"P","type":"date"})).unwrap();
    for raw in [
        "2026-01-02 /2026-01-05",
        "2026-01-02\t/\t2026-01-05",
        "2026-01-02\u{a0}/\u{a0}2026-01-05",
    ] {
        let r = read_property(&date, &json!(raw), &mut mk);
        println!(
            "date {raw:?} => {}",
            serde_json::to_string(&r.value).unwrap()
        );
    }
}
