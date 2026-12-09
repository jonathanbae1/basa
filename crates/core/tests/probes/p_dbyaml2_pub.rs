include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    for t in [
        "text",
        "number",
        "select",
        "multiSelect",
        "date",
        "checkbox",
        "url",
        "relation",
        "formula",
        "created",
        "edited",
        "rollup",
        "button",
    ] {
        let d: DatabaseDef = serde_json::from_value(json!({"properties":[{"id":"p","name":"P","type":t,"options":[{"id":"o","name":"O","color":"red"}],"formula":"f","display":"bar","max":5,"description":"desc","dateFormat":"YYYY","result":"number","relation":{"database":"d","reverseOf":"r","limit":1},"rollup":{"relation":"rr","property":"pp","function":"sum"},"numberFormat":"percent","currency":"USD","decimals":2,"button":{"label":"x"}}],"views":[]})).unwrap();
        let w = {
            let mut m = PageMeta::new("pid".into(), None, "DB.md".into());
            m.title = "DB".into();
            m.kind = PageKind::Database;
            m.database = Some(d.clone());
            managed_frontmatter(&m, "DB", None)
                .get("database")
                .cloned()
                .unwrap_or(Value::Null)
        };
        let p = &w["properties"][0];
        let keys: Vec<&String> = p.as_object().unwrap().keys().collect();
        println!("{t:>12}: {keys:?}");
    }
    println!("## views");
    let view_all = json!({"id":"v","name":"V","type":"VT","filters":[{"id":"f","prop":"p","op":"is","value":"x"}],"sorts":[{"prop":"p","dir":"desc"}],"groupBy":"g","dateProp":"d","hidden":["h"],"widths":{"a":120},"filterMode":"or","properties":["a"],"wrap":true,"pageIcons":true,"frozen":2,"groupOrder":["x"],"groupHidden":["y"],"calcs":{"a":"sum"},"chart":{"kind":"bar","x":"s","y":{"function":"countAll"}},"endProp":"e","zoom":"week","subItems":"nested","subGroupBy":"sg"});
    for vt in [
        "table", "board", "calendar", "list", "gallery", "chart", "timeline", "bogus",
    ] {
        let mut v = view_all.clone();
        v["type"] = json!(vt);
        let d: DatabaseDef = serde_json::from_value(json!({"properties":[],"views":[v]})).unwrap();
        let w = {
            let mut m = PageMeta::new("pid".into(), None, "DB.md".into());
            m.title = "DB".into();
            m.kind = PageKind::Database;
            m.database = Some(d.clone());
            managed_frontmatter(&m, "DB", None)
                .get("database")
                .cloned()
                .unwrap_or(Value::Null)
        };
        let keys: Vec<&String> = w["views"][0].as_object().unwrap().keys().collect();
        println!("{vt:>9}: {keys:?}");
    }
    println!("## view field variants");
    for (l, patch) in [
        ("filterMode and", json!({"filterMode":"and"})),
        ("filterMode or", json!({"filterMode":"or"})),
        ("filterMode weird", json!({"filterMode":"xor"})),
        ("frozen 0", json!({"frozen":0})),
        ("frozen 3", json!({"frozen":3})),
        ("properties empty", json!({"properties":[]})),
        ("groupOrder empty", json!({"groupOrder":[]})),
        ("zoom day", json!({"zoom":"day"})),
        ("zoom weird", json!({"zoom":"decade"})),
        ("subItems weird", json!({"subItems":"weird"})),
        ("subItems flat", json!({"subItems":"flat"})),
        ("calcs weird fn", json!({"calcs":{"a":"bogus"}})),
        (
            "chart kind weird",
            json!({"chart":{"kind":"pie","x":"s","y":{"function":"countAll"}}}),
        ),
        (
            "chart sort weird",
            json!({"chart":{"kind":"bar","x":"s","y":{"function":"countAll"},"sort":"zzz"}}),
        ),
        ("hidden dup", json!({"hidden":["a","a"]})),
        ("widths float", json!({"widths":{"a":1.5,"b":100.0}})),
        ("widths nan-ish", json!({"widths":{"a":1e21}})),
    ] {
        let mut v = json!({"id":"v","name":"V","type":"table"});
        for (k, x) in patch.as_object().unwrap() {
            v[k] = x.clone();
        }
        let d: DatabaseDef = serde_json::from_value(json!({"properties":[],"views":[v]})).unwrap();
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
                }["views"][0]
            )
            .unwrap()
        );
    }
    println!("## prop field variants");
    for (l, patch) in [
        ("max 0", json!({"max":0})),
        ("max 5", json!({"max":5})),
        ("max 2.5", json!({"max":2.5})),
        ("max neg", json!({"max":-1})),
        ("decimals 0", json!({"decimals":0})),
        ("decimals 7", json!({"decimals":7})),
        ("numberFormat number", json!({"numberFormat":"number"})),
        ("numberFormat weird", json!({"numberFormat":"weird"})),
        ("display weird", json!({"display":"ring"})),
        ("result weird", json!({"result":"weird"})),
        ("currency lower", json!({"currency":"usd"})),
    ] {
        for t in ["number", "formula", "text"] {
            let mut p = json!({"id":"p","name":"P","type":t});
            for (k, x) in patch.as_object().unwrap() {
                p[k] = x.clone();
            }
            let d: DatabaseDef =
                serde_json::from_value(json!({"properties":[p],"views":[]})).unwrap();
            println!(
                "{l} on {t}: {}",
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
                    }["properties"][0]
                )
                .unwrap()
            );
        }
    }
}
