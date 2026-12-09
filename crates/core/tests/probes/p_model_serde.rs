use basa_core::model::*;
use serde_json::{Value, json};

fn show<T: serde::Serialize>(label: &str, v: &T) {
    println!("{label}: {}", serde_json::to_string(v).unwrap());
}
fn de<T: serde::de::DeserializeOwned + serde::Serialize>(label: &str, v: Value) {
    match serde_json::from_value::<T>(v.clone()) {
        Ok(t) => println!("{label}: OK {}", serde_json::to_string(&t).unwrap()),
        Err(e) => println!("{label}: ERR {e}   input={v}"),
    }
}

fn main() {
    println!("## PageMeta::new");
    let m = PageMeta::new("p1".into(), None, "A/B.md".into());
    show("new", &m);
    println!("{:?}", m);
    let m2 = PageMeta::new("p2".into(), Some("p1".into()), String::new());
    show("new-with-parent", &m2);
    println!("display_title(new)={:?}", m.display_title());
    let mut t = m.clone();
    t.title = "  ".into();
    println!("display_title(blank)={:?}", t.display_title());
    t.title = " x ".into();
    println!("display_title(' x ')={:?}", t.display_title());
    t.title = String::new();
    println!("display_title(empty)={:?}", t.display_title());

    println!("## enums");
    for k in [
        PageKind::Page,
        PageKind::Journal,
        PageKind::Templates,
        PageKind::Database,
        PageKind::Canvas,
    ] {
        show("PageKind", &k);
    }
    for k in [
        PropType::Text,
        PropType::Number,
        PropType::Select,
        PropType::MultiSelect,
        PropType::Date,
        PropType::Checkbox,
        PropType::Url,
        PropType::Relation,
        PropType::Formula,
        PropType::Created,
        PropType::Edited,
        PropType::Rollup,
        PropType::Button,
    ] {
        show("PropType", &k);
    }
    de::<PageKind>("PageKind bad", json!("note"));
    de::<PageKind>("PageKind upper", json!("Page"));
    de::<PropType>("PropType bad", json!("multiselect"));
    de::<PropType>("PropType multi_select", json!("multi_select"));
    println!("PageKind default? {:?}", std::mem::size_of::<PageKind>());

    println!("## PropValue");
    for v in [
        PropValue::Null,
        PropValue::Bool(true),
        PropValue::Number(1.5),
        PropValue::Number(3.0),
        PropValue::Text("x".into()),
        PropValue::List(vec!["a".into(), "b".into()]),
    ] {
        show("PropValue", &v);
    }
    de::<PropValue>("pv null", json!(null));
    de::<PropValue>("pv int", json!(3));
    de::<PropValue>("pv float", json!(2.5));
    de::<PropValue>("pv obj", json!({"a":1}));
    de::<PropValue>("pv list num", json!([1, 2]));
    de::<PropValue>("pv list mixed", json!(["a", 1]));
    de::<PropValue>("pv list empty", json!([]));
    de::<PropValue>("pv string", json!("hello"));
    de::<PropValue>("pv bool", json!(false));
    println!("PropValue default? {:?}", PropValue::Null);

    println!("## DocNode");
    let n = DocNode::new("paragraph");
    show("DocNode::new", &n);
    let n = DocNode::text("hi");
    show("DocNode::text", &n);
    let n = DocNode::new("doc").with_content(vec![DocNode::text("a")]);
    show("with_content", &n);
    let mut a = serde_json::Map::new();
    a.insert("level".into(), json!(2));
    let n = DocNode::new("heading").with_attrs(a);
    show("with_attrs", &n);
    println!(
        "children(empty)={:?} attr(level)={:?} attr(missing)={:?}",
        DocNode::new("x").children().len(),
        n.attr("level"),
        n.attr("zz")
    );
    de::<DocNode>(
        "docnode full",
        json!({"type":"text","text":"a","marks":[{"type":"bold"},{"type":"link","attrs":{"href":"x"}}],"attrs":{"a":1},"content":[]}),
    );
    de::<DocNode>("docnode no type", json!({"text":"a"}));
    de::<DocNode>("docnode extra key", json!({"type":"x","zzz":1}));
    de::<DocNode>(
        "docnode null content",
        json!({"type":"x","content":null,"attrs":null}),
    );
    de::<DocNode>("docnode text number", json!({"type":"text","text":5}));
    de::<DocMark>("mark", json!({"type":"link","attrs":{"href":"x"}}));
    de::<DocMark>("mark null attrs", json!({"type":"bold","attrs":null}));
    let n: DocNode = serde_json::from_value(json!({"type":"x","attrs":{"b":1,"a":2}})).unwrap();
    show("attr order kept", &n);

    println!("## small defs");
    de::<SelectOption>("SelectOption", json!({"id":"a","name":"A","color":"red"}));
    de::<SelectOption>("SelectOption no color", json!({"id":"a","name":"A"}));
    de::<SelectOption>(
        "SelectOption weird color",
        json!({"id":"a","name":"A","color":"magenta"}),
    );
    de::<RelationDef>("RelationDef empty", json!({}));
    de::<RelationDef>(
        "RelationDef full",
        json!({"database":"d","reverseOf":"p","limit":1}),
    );
    de::<RelationDef>("RelationDef snake", json!({"reverse_of":"p"}));
    de::<RollupDef>(
        "RollupDef",
        json!({"relation":"r","property":"p","function":"sum"}),
    );
    de::<RollupDef>("RollupDef missing", json!({"relation":"r"}));
    de::<ChartY>("ChartY", json!({"function":"countAll"}));
    de::<ChartY>("ChartY prop", json!({"function":"sum","property":"x"}));
    de::<ChartDef>(
        "ChartDef",
        json!({"kind":"bar","x":"s","y":{"function":"countAll"}}),
    );
    de::<ChartDef>(
        "ChartDef full",
        json!({"kind":"bar","x":"s","y":{"function":"countAll"},"sort":"value","hideEmpty":true}),
    );
    de::<ChartDef>(
        "ChartDef snake",
        json!({"kind":"bar","x":"s","y":{"function":"countAll"},"hide_empty":true}),
    );
    de::<FilterRule>(
        "FilterRule",
        json!({"id":"f","prop":"p","op":"is","value":"x"}),
    );
    de::<FilterRule>(
        "FilterRule no value",
        json!({"id":"f","prop":"p","op":"empty"}),
    );
    de::<FilterRule>(
        "FilterRule null value",
        json!({"id":"f","prop":"p","op":"empty","value":null}),
    );
    de::<FilterRule>(
        "FilterRule relative",
        json!({"id":"f","prop":"p","op":"is","relative":"today"}),
    );
    de::<SortRule>("SortRule", json!({"prop":"p","dir":"asc"}));
    de::<SortRule>("SortRule nodir", json!({"prop":"p"}));

    println!("## PropDef");
    de::<PropDef>("PropDef min", json!({"id":"a","name":"A","type":"text"}));
    de::<PropDef>("PropDef no id", json!({"name":"A","type":"text"}));
    de::<PropDef>("PropDef no type", json!({"id":"a","name":"A"}));
    de::<PropDef>(
        "PropDef no options",
        json!({"id":"a","name":"A","type":"select"}),
    );
    de::<PropDef>(
        "PropDef full",
        json!({"id":"a","name":"A","type":"formula","options":[{"id":"o","name":"O","color":"red"}],"formula":"1","display":"bar","max":5,"description":"d","dateFormat":"YYYY","result":"number","relation":{"database":"d"},"rollup":{"relation":"r","property":"p","function":"sum"},"numberFormat":"commas","currency":"USD","decimals":2,"button":{"label":"x"}}),
    );
    de::<PropDef>(
        "PropDef snake",
        json!({"id":"a","name":"A","type":"date","date_format":"YYYY"}),
    );
    de::<PropDef>(
        "PropDef nulls",
        json!({"id":"a","name":"A","type":"date","formula":null,"max":null}),
    );
    for (label, def) in [
        ("text", json!({"id":"a","name":"A","type":"text"})),
        (
            "relation fwd",
            json!({"id":"a","name":"A","type":"relation","relation":{"database":"d"}}),
        ),
        (
            "relation rev",
            json!({"id":"a","name":"A","type":"relation","relation":{"database":"d","reverseOf":"x"}}),
        ),
        (
            "relation none",
            json!({"id":"a","name":"A","type":"relation"}),
        ),
        ("formula", json!({"id":"a","name":"A","type":"formula"})),
        ("rollup", json!({"id":"a","name":"A","type":"rollup"})),
        ("created", json!({"id":"a","name":"A","type":"created"})),
        ("edited", json!({"id":"a","name":"A","type":"edited"})),
        ("button", json!({"id":"a","name":"A","type":"button"})),
        (
            "text w/ reverseOf",
            json!({"id":"a","name":"A","type":"text","relation":{"reverseOf":"x"}}),
        ),
    ] {
        let p: PropDef = serde_json::from_value(def).unwrap();
        println!(
            "is_reverse_relation/is_computed[{label}] = {} / {}",
            p.is_reverse_relation(),
            p.is_computed()
        );
    }

    println!("## ViewDef");
    de::<ViewDef>("ViewDef min", json!({"id":"v","name":"V","type":"table"}));
    de::<ViewDef>(
        "ViewDef min+lists",
        json!({"id":"v","name":"V","type":"table","filters":[],"sorts":[],"hidden":[]}),
    );
    de::<ViewDef>(
        "ViewDef nullables",
        json!({"id":"v","name":"V","type":"table","groupBy":null,"dateProp":null}),
    );
    de::<ViewDef>(
        "ViewDef groupBy str",
        json!({"id":"v","name":"V","type":"board","groupBy":"s","dateProp":"d"}),
    );
    de::<ViewDef>(
        "ViewDef full",
        json!({"id":"v","name":"V","type":"table","filters":[{"id":"f","prop":"p","op":"is","value":"x"}],"sorts":[{"prop":"p","dir":"desc"}],"groupBy":"g","dateProp":"d","hidden":["h"],"widths":{"a":120,"b":80.5},"filterMode":"or","properties":["a"],"wrap":true,"pageIcons":true,"frozen":2,"groupOrder":["x",""],"groupHidden":["y"],"calcs":{"a":"sum"},"chart":{"kind":"bar","x":"s","y":{"function":"countAll"}},"endProp":"e","zoom":"week","subItems":"nested","subGroupBy":"sg"}),
    );
    de::<ViewDef>(
        "ViewDef wrap false",
        json!({"id":"v","name":"V","type":"table","wrap":false,"pageIcons":false}),
    );
    de::<ViewDef>(
        "ViewDef type calendar",
        json!({"id":"v","name":"V","type":"calendar"}),
    );
    de::<ViewDef>(
        "ViewDef type bogus",
        json!({"id":"v","name":"V","type":"bogus"}),
    );
    de::<ViewDef>(
        "ViewDef snake",
        json!({"id":"v","name":"V","type":"table","group_by":"g"}),
    );
    de::<ViewDef>("ViewDef no type", json!({"id":"v","name":"V"}));
    println!("## DatabaseDef");
    de::<DatabaseDef>("DB empty obj", json!({}));
    de::<DatabaseDef>("DB min", json!({"properties":[],"views":[]}));
    de::<DatabaseDef>("DB no views", json!({"properties":[]}));
    de::<DatabaseDef>(
        "DB full",
        json!({"properties":[],"views":[],"description":"d","defaultTemplate":"t","subItems":"s","dependencies":"x"}),
    );
    println!("## PageMeta de");
    de::<PageMeta>("PageMeta empty", json!({}));
    de::<PageMeta>("PageMeta min", json!({"id":"p","title":"T","path":"T.md"}));
    de::<PageMeta>(
        "PageMeta camel",
        json!({"id":"p","parentId":"q","title":"T","icon":"x","kind":"database","order":2,"createdAt":1,"updatedAt":2,"trashedAt":3,"archivedAt":4,"hideTasks":true,"favorite":true,"dailyDate":"2026-01-01","lastOpenedAt":5,"tags":["a"],"properties":{"x":"y","n":1,"b":true,"l":["a"],"z":null},"extra":{"k":1},"database":{"properties":[],"views":[]},"cover":"c","encrypted":true,"path":"T.md","orderKey":"i","favoriteKey":"j","idStored":true}),
    );
    de::<PageMeta>(
        "PageMeta snake",
        json!({"id":"p","title":"T","parent_id":"q","path":"T.md"}),
    );
    show("WorkspaceState default", &WorkspaceState::default());
    de::<WorkspaceState>("WorkspaceState empty", json!({}));
    de::<WorkspaceState>(
        "WorkspaceState",
        json!({"pages":{"p":{"id":"p","title":"T","path":"T.md"}},"docs":{"p":{"type":"doc"}}}),
    );
    println!("WorkspaceState derives: {:?}", WorkspaceState::default());
}
