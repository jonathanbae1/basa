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
    fn p(label: &str, prop: Value) {
        y(label, json!({"properties":[prop],"views":[]}));
    }
    fn v(label: &str, view: Value) {
        y(label, json!({"properties":[],"views":[view]}));
    }
    p(
        "formula empties",
        json!({"id":"p","name":"P","type":"formula","formula":"","result":"","numberFormat":"","currency":""}),
    );
    p(
        "formula only formula",
        json!({"id":"p","name":"P","type":"formula","formula":"1+1"}),
    );
    p(
        "formula on text",
        json!({"id":"p","name":"P","type":"text","formula":"1+1","result":"number","relation":{"database":"d"},"rollup":{"relation":"r","property":"x","function":"sum"},"button":{"label":"x"}}),
    );
    p(
        "relation full order",
        json!({"id":"p","name":"P","type":"relation","relation":{"limit":3,"reverseOf":"r","database":"d"}}),
    );
    p(
        "rollup order",
        json!({"id":"p","name":"P","type":"rollup","rollup":{"function":"sum","property":"x","relation":"r"}}),
    );
    p(
        "rollup number format",
        json!({"id":"p","name":"P","type":"rollup","numberFormat":"percent","currency":"EUR","decimals":1}),
    );
    p(
        "number on select",
        json!({"id":"p","name":"P","type":"select","numberFormat":"percent","currency":"EUR","decimals":1}),
    );
    p(
        "options on number",
        json!({"id":"p","name":"P","type":"number","options":[{"id":"a","name":"A","color":"red"}]}),
    );
    p(
        "dateFormat empty",
        json!({"id":"p","name":"P","type":"date","dateFormat":""}),
    );
    p(
        "description empty",
        json!({"id":"p","name":"P","type":"date","description":""}),
    );
    p(
        "display bar empty max none",
        json!({"id":"p","name":"P","type":"number","display":"bar"}),
    );
    p(
        "display Bar",
        json!({"id":"p","name":"P","type":"number","display":"Bar","max":4}),
    );
    v(
        "view strings empty",
        json!({"id":"v","name":"V","type":"table","groupBy":"","dateProp":"","filterMode":"","endProp":"","zoom":"","subItems":"","subGroupBy":""}),
    );
    v(
        "view strings set",
        json!({"id":"v","name":"V","type":"table","groupBy":"g","dateProp":"d","filterMode":"or","endProp":"e","zoom":"week","subItems":"flat","subGroupBy":"s"}),
    );
    v(
        "view collections empty",
        json!({"id":"v","name":"V","type":"table","filters":[],"sorts":[],"hidden":[],"widths":{},"calcs":{},"groupHidden":[],"wrap":false,"pageIcons":false}),
    );
    v(
        "view widths calcs order",
        json!({"id":"v","name":"V","type":"table","widths":{"z":1,"a":2},"calcs":{"z":"sum","a":"min"},"groupHidden":["b","a"]}),
    );
    v(
        "view frozen",
        json!({"id":"v","name":"V","type":"table","frozen":0}),
    );
    v(
        "chart y property empty",
        json!({"id":"v","name":"V","type":"chart","chart":{"kind":"bar","x":"s","y":{"function":"sum","property":""}}}),
    );
    v(
        "chart empties",
        json!({"id":"v","name":"V","type":"chart","chart":{"kind":"","x":"","y":{"function":""},"sort":"","hideEmpty":false}}),
    );
    v(
        "filter value and relative",
        json!({"id":"v","name":"V","type":"table","filters":[{"id":"f","prop":"p","op":"is","value":"x","relative":"today"},{"id":"g","prop":"p","op":"is","value":null,"relative":""}]}),
    );
    v(
        "sort dir odd",
        json!({"id":"v","name":"V","type":"table","sorts":[{"prop":"p","dir":""}]}),
    );
}
