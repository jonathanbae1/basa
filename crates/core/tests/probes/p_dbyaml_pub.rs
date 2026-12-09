include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    fn y(label: &str, v: Value) {
        let d: DatabaseDef = serde_json::from_value(v).unwrap();
        let mut m = PageMeta::new("pid".into(), None, "DB.md".into());
        m.title = "DB".into();
        m.kind = PageKind::Database;
        m.database = Some(d.clone());
        let w = managed_frontmatter(&m, "DB", None)
            .get("database")
            .cloned()
            .unwrap_or(Value::Null);
        println!("## {label}\n   {}", serde_json::to_string(&w).unwrap());
    }
    y("empty", json!({"properties":[],"views":[]}));
    y(
        "db keys",
        json!({"properties":[],"views":[],"description":"d","defaultTemplate":"t","subItems":"s","dependencies":"x"}),
    );
    y(
        "db keys empty strings",
        json!({"properties":[],"views":[],"description":"","defaultTemplate":"","subItems":"","dependencies":""}),
    );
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
        y(
            &format!("prop type {t} bare"),
            json!({"properties":[{"id":"p","name":"P","type":t}],"views":[]}),
        );
    }
    y(
        "prop all fields text",
        json!({"properties":[{"id":"p","name":"P","type":"text","options":[{"id":"o","name":"O","color":"red"}],"formula":"f","display":"bar","max":5,"description":"desc","dateFormat":"YYYY","result":"number","relation":{"database":"d","reverseOf":"r","limit":1},"rollup":{"relation":"rr","property":"pp","function":"sum"},"numberFormat":"percent","currency":"USD","decimals":2,"button":{"label":"x"}}],"views":[]}),
    );
    y(
        "prop all fields formula",
        json!({"properties":[{"id":"p","name":"P","type":"formula","formula":"f","display":"bar","max":5,"description":"desc","dateFormat":"YYYY","result":"number","numberFormat":"percent","currency":"USD","decimals":2}],"views":[]}),
    );
    y(
        "prop empties",
        json!({"properties":[{"id":"p","name":"P","type":"number","options":[],"formula":"","display":"","description":"","dateFormat":"","result":"","currency":"","numberFormat":"","max":0,"decimals":0}],"views":[]}),
    );
    y(
        "relation empty",
        json!({"properties":[{"id":"p","name":"P","type":"relation","relation":{}}],"views":[]}),
    );
    y(
        "relation limit 0",
        json!({"properties":[{"id":"p","name":"P","type":"relation","relation":{"database":"d","limit":0}}],"views":[]}),
    );
    y(
        "rollup",
        json!({"properties":[{"id":"p","name":"P","type":"rollup","rollup":{"relation":"r","property":"x","function":"countAll"}}],"views":[]}),
    );
    y(
        "button",
        json!({"properties":[{"id":"p","name":"P","type":"button","button":{"label":"Go","actions":[{"type":"x"}]}}],"views":[]}),
    );
    y(
        "select options colors",
        json!({"properties":[{"id":"p","name":"P","type":"select","options":[{"id":"a","name":"A","color":"red"},{"id":"b","name":"B","color":"gray"}]}],"views":[]}),
    );
    y(
        "view bare",
        json!({"properties":[],"views":[{"id":"v","name":"V","type":"table"}]}),
    );
    y(
        "view full",
        json!({"properties":[],"views":[{"id":"v","name":"V","type":"table","filters":[{"id":"f","prop":"p","op":"is","value":"x"},{"id":"g","prop":"q","op":"empty"},{"id":"h","prop":"d","op":"is","relative":"today"},{"id":"i","prop":"n","op":"gt","value":3},{"id":"j","prop":"c","op":"checked","value":true},{"id":"k","prop":"m","op":"contains","value":["a","b"]}],"sorts":[{"prop":"p","dir":"desc"}],"groupBy":"g","dateProp":"d","hidden":["h"],"widths":{"a":120,"b":80.5},"filterMode":"or","properties":["a","b"],"wrap":true,"pageIcons":true,"frozen":2,"groupOrder":["x",""],"groupHidden":["y"],"calcs":{"a":"sum","b":"countAll"},"chart":{"kind":"bar","x":"s","y":{"function":"sum","property":"n"},"sort":"value","hideEmpty":true},"endProp":"e","zoom":"week","subItems":"nested","subGroupBy":"sg"}]}),
    );
    y(
        "view empties",
        json!({"properties":[],"views":[{"id":"v","name":"V","type":"table","filters":[],"sorts":[],"groupBy":null,"dateProp":null,"hidden":[],"widths":{},"filterMode":"and","properties":[],"wrap":false,"pageIcons":false,"frozen":0,"groupOrder":[],"groupHidden":[],"calcs":{},"endProp":"","zoom":"","subItems":"","subGroupBy":""}]}),
    );
    y(
        "view groupBy empty string",
        json!({"properties":[],"views":[{"id":"v","name":"V","type":"table","groupBy":"","dateProp":""}]}),
    );
    y(
        "chart minimal",
        json!({"properties":[],"views":[{"id":"v","name":"V","type":"chart","chart":{"kind":"bar","x":"s","y":{"function":"countAll"}}}]}),
    );
    y(
        "chart sort x hideEmpty false",
        json!({"properties":[],"views":[{"id":"v","name":"V","type":"chart","chart":{"kind":"bar","x":"s","y":{"function":"countAll"},"sort":"x","hideEmpty":false}}]}),
    );
    y(
        "filter value kinds",
        json!({"properties":[],"views":[{"id":"v","name":"V","type":"table","filters":[{"id":"f1","prop":"p","op":"is","value":null},{"id":"f2","prop":"p","op":"is","value":""},{"id":"f3","prop":"p","op":"is","value":0},{"id":"f4","prop":"p","op":"is","value":false},{"id":"f5","prop":"p","op":"is","value":[]},{"id":"f6","prop":"p","op":"is","value":2.5},{"id":"f7","prop":"p","op":"is","relative":"today","value":"ignored"}]}]}),
    );
    y(
        "widths order",
        json!({"properties":[],"views":[{"id":"v","name":"V","type":"table","widths":{"z":1,"a":2}}]}),
    );
    y(
        "calcs order",
        json!({"properties":[],"views":[{"id":"v","name":"V","type":"table","calcs":{"z":"sum","a":"min"}}]}),
    );
    y(
        "view type unknown",
        json!({"properties":[],"views":[{"id":"v","name":"V","type":"bogus"}]}),
    );
}
