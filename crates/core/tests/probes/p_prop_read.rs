include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    fn prop(t: &str, opts: &[(&str, &str)]) -> PropDef {
        serde_json::from_value(json!({"id":"p","name":"P","type":t,"options":opts.iter().map(|(i,n)| json!({"id":i,"name":n,"color":"gray"})).collect::<Vec<_>>()})).unwrap()
    }
    let raws: Vec<Value> = vec![
        json!(null),
        json!(true),
        json!(false),
        json!(0),
        json!(3),
        json!(-1.5),
        json!(1e300),
        json!(""),
        json!("  "),
        json!("hello"),
        json!(" padded "),
        json!("5"),
        json!(" 5 "),
        json!("5.5"),
        json!("-5"),
        json!("+5"),
        json!("5e2"),
        json!("0x1f"),
        json!("0b11"),
        json!("0o7"),
        json!("1_000"),
        json!("Infinity"),
        json!("-Infinity"),
        json!("NaN"),
        json!(".5"),
        json!("5."),
        json!("1,5"),
        json!("abc"),
        json!("true"),
        json!("True"),
        json!("TRUE"),
        json!("yes"),
        json!("YES"),
        json!("x"),
        json!("X"),
        json!("no"),
        json!("1"),
        json!("false"),
        json!("on"),
        json!(" true "),
        json!("2026-01-02"),
        json!("2026-01-02T10:30"),
        json!("2026-01-02 10:30"),
        json!("2026-01-02/2026-01-05"),
        json!("2026-01-02/2026-01-05T10:00"),
        json!("2026-01-02/bogus"),
        json!("2026-01-02/"),
        json!("/2026-01-05"),
        json!("2026-1-2"),
        json!("26-01-02"),
        json!("2026-13-45"),
        json!("2026-02-31"),
        json!("  2026-01-02"),
        json!("2026-01-02junk"),
        json!("x2026-01-02"),
        json!("2026-01-02/2026-01-05/2026-02-01"),
        json!("20260102"),
        json!(20_260_102),
        json!(["a"]),
        json!(["a", "b"]),
        json!(["Alpha", "beta", "ALPHA", "zzz"]),
        json!("Alpha, Beta"),
        json!("alpha"),
        json!(" Alpha "),
        json!("a"),
        json!("Zed"),
        json!(["a b", "c"]),
        json!(["[[P1]]", "[[dir/P2|Alias]]", "[[P3#h]]", "[[P4.md]]"]),
        json!("[[P1]], [[P2|x]]"),
        json!("[[P1]],[[P2]]"),
        json!("P1, P2"),
        json!("[[a,b]]"),
        json!([["x"]]),
        json!({"a":1}),
        json!([1, 2]),
        json!([null, "a"]),
        json!(["a", "a", "A"]),
        json!("a,a"),
        json!(["", "a", " "]),
        json!([true]),
        json!(["a|b"]),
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
        println!("## read {t}");
        for raw in &raws {
            let p = prop(t, &[("a", "Alpha"), ("b", "Beta")]);
            let mut n = 0;
            let mut mk = || {
                n += 1;
                format!("new{n}")
            };
            let r = read_property(&p, raw, &mut mk);
            println!(
                "   {} => {} added={}",
                serde_json::to_string(raw).unwrap(),
                serde_json::to_string(&r.value).unwrap(),
                serde_json::to_string(&r.added).unwrap()
            );
        }
    }
    println!("## read computed types (formula, created, edited, rollup, button)");
    for t in ["formula", "created", "edited", "rollup", "button"] {
        for raw in [json!("x"), json!(5), json!(null), json!(["a"])] {
            let p = prop(t, &[]);
            let mut mk = || "n".to_string();
            let r = read_property(&p, &raw, &mut mk);
            println!(
                "   {t} {} => {} added={:?}",
                raw,
                serde_json::to_string(&r.value).unwrap(),
                r.added.len()
            );
        }
    }
    println!("## select creating options: color assignment");
    let p = prop("select", &[]);
    let mut c = 0;
    let mut mk = || {
        c += 1;
        format!("id{c}")
    };
    for raw in [
        json!("One"),
        json!("Two"),
        json!("Three"),
        json!("Four"),
        json!("Five"),
        json!("Six"),
        json!("Seven"),
        json!("Eight"),
        json!("Nine"),
        json!("Ten"),
    ] {
        let r = read_property(&p, &raw, &mut mk);
        println!(
            "   {} => {} added={}",
            raw,
            serde_json::to_string(&r.value).unwrap(),
            serde_json::to_string(&r.added).unwrap()
        );
    }
    println!("## option name length cap");
    let p = prop("select", &[]);
    let mut mk = || "idX".to_string();
    for n in [199usize, 200, 201, 300] {
        let name = "x".repeat(n);
        let r = read_property(&p, &json!(name), &mut mk);
        println!(
            "   name {n} => {} added names len {:?}",
            serde_json::to_string(&r.value).unwrap().len(),
            r.added
                .iter()
                .map(|o| o.name.chars().count())
                .collect::<Vec<_>>()
        );
    }
    for n in [100usize, 101, 150] {
        let name = "𠀀".repeat(n);
        let r = read_property(&p, &json!(name), &mut mk);
        println!(
            "   astral name {n} => added names chars {:?} utf16 {:?}",
            r.added
                .iter()
                .map(|o| o.name.chars().count())
                .collect::<Vec<_>>(),
            r.added
                .iter()
                .map(|o| o.name.encode_utf16().count())
                .collect::<Vec<_>>()
        );
    }
    println!("## relation cap");
    let p = prop("relation", &[]);
    let mut mk = || "n".to_string();
    let many: Vec<Value> = (0..600).map(|i| json!(format!("P{i}"))).collect();
    let r = read_property(&p, &Value::Array(many), &mut mk);
    println!(
        "   600 targets => {}",
        match &r.value {
            PropValue::List(l) => l.len(),
            _ => 0,
        }
    );
    let many: Vec<Value> = (0..600).map(|i| json!(format!("P{}", i % 10))).collect();
    let r = read_property(&p, &Value::Array(many), &mut mk);
    println!("   600 dup targets => {:?}", r.value);
    let s = (0..600)
        .map(|i| format!("P{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let r = read_property(&p, &json!(s), &mut mk);
    println!(
        "   600 targets in a string => {}",
        match &r.value {
            PropValue::List(l) => l.len(),
            _ => 0,
        }
    );
}
