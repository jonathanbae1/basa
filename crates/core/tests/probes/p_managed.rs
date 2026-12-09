include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    fn meta(f: impl Fn(&mut PageMeta)) -> PageMeta {
        let mut m = PageMeta::new("pid".into(), None, "A.md".into());
        m.title = "Note".into();
        f(&mut m);
        m
    }
    fn mf(label: &str, m: &PageMeta, base: &str, parent: Option<&DatabaseDef>) {
        let r = managed_frontmatter(m, base, parent);
        println!(
            "## {label} (base={base:?}): {}",
            serde_json::to_string(&r).unwrap()
        );
    }
    mf("plain, title == base", &meta(|_| {}), "Note", None);
    mf(
        "title differs",
        &meta(|m| m.title = "Other".into()),
        "Note",
        None,
    );
    mf(
        "title empty",
        &meta(|m| m.title = String::new()),
        "Note",
        None,
    );
    mf(
        "title blank",
        &meta(|m| m.title = "  ".into()),
        "Note",
        None,
    );
    mf(
        "title padded same as base",
        &meta(|m| m.title = " Note ".into()),
        "Note",
        None,
    );
    mf(
        "base empty title Untitled",
        &meta(|m| m.title = "Untitled".into()),
        "",
        None,
    );
    mf(
        "base empty title empty",
        &meta(|m| m.title = String::new()),
        "",
        None,
    );
    mf(
        "icon cover",
        &meta(|m| {
            m.icon = Some("📚".into());
            m.cover = Some("a.png".into());
        }),
        "Note",
        None,
    );
    mf(
        "icon empty string",
        &meta(|m| m.icon = Some(String::new())),
        "Note",
        None,
    );
    mf(
        "cover empty string",
        &meta(|m| m.cover = Some(String::new())),
        "Note",
        None,
    );
    mf(
        "tags",
        &meta(|m| m.tags = vec!["a".into(), "b c".into()]),
        "Note",
        None,
    );
    mf("tags empty", &meta(|m| m.tags = vec![]), "Note", None);
    mf(
        "kind journal",
        &meta(|m| m.kind = PageKind::Journal),
        "Note",
        None,
    );
    mf(
        "kind journal daily",
        &meta(|m| {
            m.kind = PageKind::Journal;
            m.daily_date = Some("2026-03-04".into());
            m.title = "Wednesday, March 4, 2026".into();
        }),
        "2026-03-04",
        None,
    );
    mf(
        "kind journal daily explicit title",
        &meta(|m| {
            m.kind = PageKind::Journal;
            m.daily_date = Some("2026-03-04".into());
            m.title = "Mine".into();
        }),
        "2026-03-04",
        None,
    );
    mf(
        "kind journal daily title==base",
        &meta(|m| {
            m.kind = PageKind::Journal;
            m.daily_date = Some("2026-03-04".into());
            m.title = "2026-03-04".into();
        }),
        "2026-03-04",
        None,
    );
    mf(
        "kind templates",
        &meta(|m| m.kind = PageKind::Templates),
        "Note",
        None,
    );
    mf(
        "kind database no def",
        &meta(|m| m.kind = PageKind::Database),
        "Note",
        None,
    );
    mf(
        "kind canvas",
        &meta(|m| m.kind = PageKind::Canvas),
        "Note",
        None,
    );
    mf(
        "order key",
        &meta(|m| m.order_key = Some("i".into())),
        "Note",
        None,
    );
    mf(
        "favorite key",
        &meta(|m| {
            m.favorite_key = Some("j".into());
            m.favorite = true;
        }),
        "Note",
        None,
    );
    mf(
        "favorite true no key",
        &meta(|m| m.favorite = true),
        "Note",
        None,
    );
    mf("hide tasks", &meta(|m| m.hide_tasks = true), "Note", None);
    mf("id stored", &meta(|m| m.id_stored = true), "Note", None);
    mf(
        "id not stored",
        &meta(|m| m.id_stored = false),
        "Note",
        None,
    );
    mf(
        "extra",
        &meta(|m| {
            m.extra.insert("foo".into(), json!(1));
            m.extra.insert("bar".into(), json!("x"));
        }),
        "Note",
        None,
    );
    let db: DatabaseDef = serde_json::from_value(json!({"properties":[{"id":"s","name":"Status","type":"select","options":[{"id":"a","name":"A","color":"red"}]},{"id":"n","name":"Count","type":"number"},{"id":"c","name":"Done","type":"checkbox"},{"id":"d","name":"Due","type":"date"},{"id":"m","name":"Tags2","type":"multiSelect","options":[{"id":"x","name":"X","color":"blue"}]},{"id":"r","name":"Rel","type":"relation","relation":{"database":"dbid"}},{"id":"f","name":"F","type":"formula","formula":"1"},{"id":"u","name":"U","type":"url"},{"id":"t","name":"T","type":"text"}],"views":[{"id":"v","name":"All","type":"table"}]})).unwrap();
    mf(
        "database page",
        &meta(|m| {
            m.kind = PageKind::Database;
            m.database = Some(db.clone());
        }),
        "Note",
        None,
    );
    mf(
        "database on page kind (ignored?)",
        &meta(|m| {
            m.database = Some(db.clone());
        }),
        "Note",
        None,
    );
    let row = meta(|m| {
        m.properties.insert("s".into(), PropValue::Text("a".into()));
        m.properties.insert("n".into(), PropValue::Number(3.0));
        m.properties.insert("c".into(), PropValue::Bool(true));
        m.properties
            .insert("d".into(), PropValue::Text("2026-01-02".into()));
        m.properties
            .insert("m".into(), PropValue::List(vec!["x".into()]));
        m.properties
            .insert("r".into(), PropValue::List(vec!["Other".into()]));
        m.properties
            .insert("f".into(), PropValue::Text("zzz".into()));
        m.properties
            .insert("u".into(), PropValue::Text("https://x".into()));
        m.properties
            .insert("t".into(), PropValue::Text("hello".into()));
    });
    mf("row with properties", &row, "Note", Some(&db));
    mf("row with properties, no parent db", &row, "Note", None);
    mf(
        "row w/ extra collision",
        &meta(|m| {
            m.properties
                .insert("t".into(), PropValue::Text("hello".into()));
            m.extra.insert("T".into(), json!("extra-T"));
            m.extra.insert("t".into(), json!("extra-t"));
        }),
        "Note",
        Some(&db),
    );
    mf(
        "row empty values",
        &meta(|m| {
            m.properties
                .insert("t".into(), PropValue::Text(String::new()));
            m.properties.insert("n".into(), PropValue::Null);
            m.properties.insert("c".into(), PropValue::Bool(false));
            m.properties.insert("m".into(), PropValue::List(vec![]));
        }),
        "Note",
        Some(&db),
    );
    mf(
        "row prop value for unknown prop id",
        &meta(|m| {
            m.properties
                .insert("zzz".into(), PropValue::Text("q".into()));
        }),
        "Note",
        Some(&db),
    );
    mf("row props where prop name collides with managed", &meta(|m| { m.properties.insert("t1".into(), PropValue::Text("q".into())); }), "Note", Some(&serde_json::from_value(json!({"properties":[{"id":"t1","name":"title","type":"text"},{"id":"t2","name":"id","type":"text"}],"views":[]})).unwrap()));
    mf(
        "database page has properties itself and parent db",
        &meta(|m| {
            m.kind = PageKind::Database;
            m.database = Some(db.clone());
            m.properties
                .insert("t".into(), PropValue::Text("hello".into()));
        }),
        "Note",
        Some(&db),
    );
    mf(
        "all together",
        &meta(|m| {
            m.title = "Other".into();
            m.icon = Some("x".into());
            m.cover = Some("c.png".into());
            m.kind = PageKind::Journal;
            m.tags = vec!["a".into()];
            m.order_key = Some("i".into());
            m.favorite_key = Some("j".into());
            m.hide_tasks = true;
            m.id_stored = true;
            m.extra.insert("foo".into(), json!(1));
        }),
        "Note",
        None,
    );
}
