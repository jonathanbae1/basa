include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    fn db(v: Value) -> DatabaseDef {
        serde_json::from_value(v).unwrap()
    }
    fn take(label: &str, mut d: DatabaseDef, extra: Value) {
        let mut ex = extra.as_object().unwrap().clone();
        let mut props = std::collections::BTreeMap::new();
        let mut n = 0;
        let mut mk = || {
            n += 1;
            format!("opt{n}")
        };
        take_properties(&mut d, &mut ex, &mut props, &mut mk);
        println!(
            "## {label}\n   extra_after={}\n   properties={}\n   options_after={}",
            serde_json::to_string(&ex).unwrap(),
            serde_json::to_string(&props).unwrap(),
            serde_json::to_string(
                &d.properties
                    .iter()
                    .map(|p| (
                        p.id.clone(),
                        p.options
                            .iter()
                            .map(|o| format!("{}={}:{}", o.id, o.name, o.color))
                            .collect::<Vec<_>>()
                    ))
                    .collect::<Vec<_>>()
            )
            .unwrap()
        );
    }
    let d1 = db(
        json!({"properties":[{"id":"s","name":"Status","type":"select","options":[{"id":"a","name":"Alpha","color":"red"}]},{"id":"n","name":"Count","type":"number"},{"id":"c","name":"Done","type":"checkbox"},{"id":"m","name":"Tags2","type":"multiSelect"},{"id":"t","name":"Text","type":"text"},{"id":"f","name":"F","type":"formula","formula":"1"}],"views":[]}),
    );
    take(
        "basic",
        d1.clone(),
        json!({"Status":"alpha","Count":"7","Done":"yes","Tags2":"x, y","Text":"  hello ","F":"zzz","other":1}),
    );
    take(
        "case-insens keys",
        d1.clone(),
        json!({"status":"Zed","COUNT":3,"done":true}),
    );
    take(
        "both exact and ci",
        d1.clone(),
        json!({"status":"Zed","Status":"Alpha"}),
    );
    take("missing", d1.clone(), json!({"other":1}));
    take(
        "empty values",
        d1.clone(),
        json!({"Status":"","Count":"","Done":"","Tags2":[],"Text":""}),
    );
    take(
        "null values",
        d1.clone(),
        json!({"Status":null,"Count":null,"Done":null,"Tags2":null,"Text":null}),
    );
    take(
        "unreadable number stays?",
        d1.clone(),
        json!({"Count":"abc"}),
    );
    take("number list", d1.clone(), json!({"Count":[1,2]}));
    take("computed untouched", d1.clone(), json!({"F":"zzz"}));
    let d2 = db(
        json!({"properties":[{"id":"a","name":"id","type":"text"},{"id":"b","name":"Order","type":"text"},{"id":"c","name":"favorite","type":"text"},{"id":"d","name":"HideTasks","type":"text"},{"id":"e","name":"title","type":"text"},{"id":"g","name":"Tags","type":"text"},{"id":"h","name":"aliases","type":"text"}],"views":[]}),
    );
    take(
        "managed-named props",
        d2.clone(),
        json!({"id":"x","Order":"y","favorite":"z","HideTasks":"w","title":"t","Tags":"q","aliases":"al"}),
    );
    let d3 = db(
        json!({"properties":[{"id":"a","name":"Same","type":"text"},{"id":"b","name":"same","type":"text"}],"views":[]}),
    );
    take(
        "two props same lower name",
        d3.clone(),
        json!({"Same":"1","same":"2"}),
    );
    take(
        "two props same lower, ci only",
        d3.clone(),
        json!({"SAME":"1"}),
    );
    let d4 = db(
        json!({"properties":[{"id":"r","name":"Rel","type":"relation","relation":{"database":"d"}},{"id":"rr","name":"Rev","type":"relation","relation":{"database":"d","reverseOf":"r"}},{"id":"d","name":"When","type":"date"},{"id":"u","name":"Link","type":"url"}],"views":[]}),
    );
    take(
        "relation/date/url",
        d4.clone(),
        json!({"Rel":["[[A]]","[[B|x]]"],"Rev":["[[C]]"],"When":"2026-01-02T10:00","Link":"https://x"}),
    );
    take(
        "select option names creates & color",
        db(json!({"properties":[{"id":"s","name":"S","type":"select","options":[]}],"views":[]})),
        json!({"S":"New"}),
    );
    take(
        "multi creates in order",
        db(
            json!({"properties":[{"id":"s","name":"S","type":"multiSelect","options":[{"id":"z","name":"Zed","color":"blue"}]}],"views":[]}),
        ),
        json!({"S":["New1","zed","New2","new1"]}),
    );
    take(
        "extra order preserved for rest",
        d1.clone(),
        json!({"z":1,"Status":"Alpha","a":2,"Count":1}),
    );
}
