include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    for (l, patch) in [
        ("display bar", json!({"display":"bar"})),
        ("display bar max 0", json!({"display":"bar","max":0})),
        ("display bar max 5", json!({"display":"bar","max":5})),
        ("display bar max 2.5", json!({"display":"bar","max":2.5})),
        ("display bar max neg", json!({"display":"bar","max":-3})),
        ("display bar max big", json!({"display":"bar","max":1e21})),
        ("display Bar", json!({"display":"Bar"})),
        ("max only", json!({"max":5})),
        ("description", json!({"description":"d"})),
        ("description spaces", json!({"description":"  "})),
        ("dateFormat", json!({"dateFormat":"YYYY"})),
        (
            "options empty color",
            json!({"options":[{"id":"a","name":"A","color":""}]}),
        ),
        (
            "option id empty",
            json!({"options":[{"id":"","name":"A","color":"red"}]}),
        ),
        ("relation db only", json!({"relation":{"database":"d"}})),
        (
            "relation reverse only",
            json!({"relation":{"reverseOf":"r"}}),
        ),
        ("relation limit only", json!({"relation":{"limit":1}})),
        (
            "relation empty strings",
            json!({"relation":{"database":"","reverseOf":""}}),
        ),
        (
            "rollup empty",
            json!({"rollup":{"relation":"","property":"","function":""}}),
        ),
        ("button empty obj", json!({"button":{}})),
        ("button list", json!({"button":[1]})),
        ("button string", json!({"button":"x"})),
    ] {
        for t in ["text", "relation", "rollup", "button"] {
            let mut p = json!({"id":"p","name":"P","type":t});
            for (k, x) in patch.as_object().unwrap() {
                p[k] = x.clone();
            }
            let d: DatabaseDef =
                serde_json::from_value(json!({"properties":[p],"views":[]})).unwrap();
            let out = serde_json::to_string(
                &{
                    let mut m = PageMeta::new("pid".into(), None, "DB.md".into());
                    m.title = "DB".into();
                    m.kind = PageKind::Database;
                    m.database = Some(d.clone());
                    managed_frontmatter(&m, "DB", None)
                        .get("database")
                        .cloned()
                        .unwrap_or(Value::Null)
                }["properties"][0],
            )
            .unwrap();
            let base = serde_json::to_string(&json!({"id":"p","name":"P","type":t})).unwrap();
            if out != base {
                println!("{l} on {t}: {out}");
            }
        }
    }
    println!("## filters");
    for (l, f) in [
        (
            "value string",
            json!({"id":"f","prop":"p","op":"is","value":"x"}),
        ),
        ("no value", json!({"id":"f","prop":"p","op":"empty"})),
        (
            "relative",
            json!({"id":"f","prop":"p","op":"is","relative":"today"}),
        ),
        (
            "relative + value",
            json!({"id":"f","prop":"p","op":"is","relative":"today","value":"x"}),
        ),
        (
            "relative empty string",
            json!({"id":"f","prop":"p","op":"is","relative":""}),
        ),
        ("value 3", json!({"id":"f","prop":"p","op":"gt","value":3})),
        (
            "value 2.5",
            json!({"id":"f","prop":"p","op":"gt","value":2.5}),
        ),
        (
            "value true",
            json!({"id":"f","prop":"p","op":"is","value":true}),
        ),
        (
            "value list",
            json!({"id":"f","prop":"p","op":"is","value":["a"]}),
        ),
        (
            "value big",
            json!({"id":"f","prop":"p","op":"gt","value":1e21}),
        ),
        (
            "value neg zero",
            json!({"id":"f","prop":"p","op":"gt","value":-0.0}),
        ),
    ] {
        let d: DatabaseDef = serde_json::from_value(
            json!({"properties":[],"views":[{"id":"v","name":"V","type":"table","filters":[f]}]}),
        )
        .unwrap();
        println!(
            "{l}: {}",
            serde_json::to_string(
                &{
                    let mut m = PageMeta::new("pid".into(), None, "DB.md".into());
                    m.title = "DB".into();
                    m.kind = PageKind::Database;
                    m.database = Some(d.clone());
                    managed_frontmatter(&m, "DB", None)
                        .get("database")
                        .cloned()
                        .unwrap_or(Value::Null)
                }["views"][0]["filters"]
            )
            .unwrap()
        );
    }
    println!("## sorts / hidden / properties ordering and dup");
    let d: DatabaseDef = serde_json::from_value(json!({"properties":[],"views":[{"id":"v","name":"V","type":"table","sorts":[{"prop":"a","dir":"asc"},{"prop":"b","dir":"zzz"}],"hidden":["z","a"],"properties":["z","a"]}]})).unwrap();
    println!(
        "{}",
        serde_json::to_string(&{
            let mut m = PageMeta::new("pid".into(), None, "DB.md".into());
            m.title = "DB".into();
            m.kind = PageKind::Database;
            m.database = Some(d.clone());
            managed_frontmatter(&m, "DB", None)
                .get("database")
                .cloned()
                .unwrap_or(Value::Null)
        })
        .unwrap()
    );
    println!("## emitted YAML for a whole database page via render");
    let dbj: DatabaseDef = serde_json::from_value(json!({"properties":[{"id":"s","name":"Status","type":"select","options":[{"id":"a","name":"A","color":"red"}]},{"id":"n","name":"Count","type":"number","numberFormat":"commas"}],"views":[{"id":"v","name":"All","type":"table","filters":[{"id":"f","prop":"s","op":"is","value":"a"}],"sorts":[{"prop":"n","dir":"desc"}],"widths":{"s":120},"wrap":true}],"description":"A db"})).unwrap();
    let mut m = PageMeta::new("pid".into(), None, "DB.md".into());
    m.title = "DB".into();
    m.kind = PageKind::Database;
    m.database = Some(dbj);
    let fm = managed_frontmatter(&m, "DB", None);
    println!(
        "{}",
        render_page_text(
            compose_frontmatter(fm, &serde_json::Map::default(), None),
            None,
            "body\n"
        )
    );
}
