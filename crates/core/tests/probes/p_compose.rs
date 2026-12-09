include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    fn m(v: Value) -> serde_json::Map<String, Value> {
        v.as_object().unwrap().clone()
    }
    fn comp(label: &str, file: Option<&str>, managed: Value, extra: Value) {
        let read = file.map(read_page_text);
        let out = compose_frontmatter(
            m(managed.clone()),
            &m(extra.clone()),
            read.as_ref().map(|r| &r.source),
        );
        println!(
            "## {label}\n   file={:?}\n   managed={}\n   extra={}\n   => {}",
            file,
            managed,
            extra,
            serde_json::to_string(&Value::Object(out)).unwrap()
        );
    }
    comp(
        "no source",
        None,
        json!({"title":"T","icon":"i","id":"x","order":"o"}),
        json!({"foo":1,"bar":2}),
    );
    comp(
        "no source: only extra",
        None,
        json!({}),
        json!({"b":1,"a":2}),
    );
    comp(
        "source order kept",
        Some("---\nfoo: 1\ntitle: Old\nbar: 2\nicon: x\n---\n"),
        json!({"title":"New","icon":"y"}),
        json!({"foo":1,"bar":3}),
    );
    comp(
        "source: new key appended",
        Some("---\nfoo: 1\n---\n"),
        json!({"title":"T"}),
        json!({"foo":1,"zed":9}),
    );
    comp(
        "source: removed managed key",
        Some("---\nfoo: 1\ntitle: Old\nicon: x\n---\n"),
        json!({"title":"Old"}),
        json!({"foo":1}),
    );
    comp(
        "source: removed extra key",
        Some("---\nfoo: 1\nbar: 2\n---\n"),
        json!({}),
        json!({"foo":1}),
    );
    comp(
        "source: spelling kept for tags/tag",
        Some("---\ntag: [a]\n---\n"),
        json!({"tags":["a","b"]}),
        json!({}),
    );
    comp(
        "source: Tags cap key",
        Some("---\nTags: [a]\n---\n"),
        json!({"tags":["a","b"]}),
        json!({"Tags":["a"]}),
    );
    comp(
        "source: title cap key stays extra",
        Some("---\nTitle: X\n---\n"),
        json!({"title":"New"}),
        json!({"Title":"X"}),
    );
    comp(
        "source: id order exact",
        Some("---\nID: abc\nfoo: 1\n---\n"),
        json!({"id":"new","order":"i"}),
        json!({"ID":"abc","foo":1}),
    );
    comp(
        "source: id/order new go last among new keys",
        Some("---\nfoo: 1\n---\n"),
        json!({"id":"x","order":"o","title":"T","icon":"i"}),
        json!({"foo":1,"newk":2}),
    );
    comp(
        "source: id exists order new",
        Some("---\nid: old\nfoo: 1\n---\n"),
        json!({"id":"old","order":"o"}),
        json!({"foo":1}),
    );
    comp(
        "source: favorite hideTasks new",
        Some("---\nfoo: 1\n---\n"),
        json!({"favorite":"f","hideTasks":true,"id":"x"}),
        json!({"foo":1}),
    );
    comp(
        "source: unknown nested key kept?",
        Some("---\nfoo: {a: 1}\n---\n"),
        json!({}),
        json!({}),
    );
    comp(
        "source error (raw_data None)",
        Some("---\na: [1\n---\nbody"),
        json!({"title":"T"}),
        json!({"x":1}),
    );
    comp(
        "source no frontmatter",
        Some("body only"),
        json!({"title":"T"}),
        json!({"x":1}),
    );
    comp(
        "source: empty block",
        Some("---\n---\nbody"),
        json!({"title":"T"}),
        json!({}),
    );
    comp(
        "dup keys in source",
        Some("---\nb: 1\na: 2\nb: 3\n---\n"),
        json!({}),
        json!({"b":3,"a":2}),
    );
    comp("extra value null kept?", None, json!({}), json!({"n":null}));
    comp(
        "managed wins over extra on collision",
        None,
        json!({"title":"M"}),
        json!({"title":"E"}),
    );
    comp(
        "managed key not in source: where",
        Some("---\nz: 1\n---\n"),
        json!({"cover":"c","kind":"journal"}),
        json!({"z":1}),
    );
    comp(
        "props written from parent db interleave",
        Some("---\nStatus: Old\nfoo: 1\n---\n"),
        json!({"Status":"New","Count":3}),
        json!({"foo":1}),
    );
    comp(
        "source key case differs from managed prop (Status vs status)",
        Some("---\nstatus: Old\n---\n"),
        json!({"Status":"New"}),
        json!({}),
    );
    println!("## render_page_text");
    fn rend(label: &str, file: Option<&str>, fm: Value, body: &str) {
        let read = file.map(read_page_text);
        let out = render_page_text(m(fm.clone()), read.as_ref().map(|r| &r.source), body);
        println!(
            "## {label}\n   file={:?} fm={} body={:?}\n   => {:?}",
            file, fm, body, out
        );
    }
    rend("no source", None, json!({"title":"T","a":[1,2]}), "body\n");
    rend("no source empty fm", None, json!({}), "body\n");
    rend("no source empty fm empty body", None, json!({}), "");
    rend(
        "unchanged reuses head",
        Some("---\n# c\ntitle:   A # k\nb: [ x,y ]\n---\nold body"),
        json!({"title":"A","b":["x","y"]}),
        "new body",
    );
    rend(
        "changed patches in place",
        Some("---\n# c\ntitle:   A # k\nb: [ x,y ]\n---\nold body"),
        json!({"title":"B","b":["x","y"]}),
        "new body",
    );
    rend(
        "changed adds key",
        Some("---\ntitle: A\n---\n"),
        json!({"title":"A","icon":"x"}),
        "b",
    );
    rend(
        "key removed",
        Some("---\ntitle: A\nicon: x\n---\n"),
        json!({"title":"A"}),
        "b",
    );
    rend(
        "all removed",
        Some("---\ntitle: A\n---\nold"),
        json!({}),
        "b",
    );
    rend(
        "key moved (order change) => whole",
        Some("---\na: 1\nb: 2\n---\n"),
        json!({"b":2,"a":1}),
        "x",
    );
    rend(
        "key moved plus value change",
        Some("---\na: 1\nb: 2\n---\n"),
        json!({"b":3,"a":1}),
        "x",
    );
    rend(
        "source crlf unchanged",
        Some("---\r\ntitle: A\r\n---\r\nold"),
        json!({"title":"A"}),
        "new\r\n",
    );
    rend(
        "source crlf changed",
        Some("---\r\ntitle: A\r\n---\r\nold"),
        json!({"title":"B"}),
        "new",
    );
    rend(
        "source bom + changed",
        Some("\u{feff}---\ntitle: A\n---\nold"),
        json!({"title":"B"}),
        "new",
    );
    rend(
        "source no fm, fm given",
        Some("just body"),
        json!({"title":"B"}),
        "new",
    );
    rend(
        "source no fm, fm empty",
        Some("just body"),
        json!({}),
        "new",
    );
    rend(
        "source error, fm given",
        Some("---\na: [1\n---\nold"),
        json!({"title":"B"}),
        "new",
    );
    rend(
        "source error, fm empty",
        Some("---\na: [1\n---\nold"),
        json!({}),
        "new",
    );
    rend(
        "duplicates in source",
        Some("---\nb: 1\nb: 2\n---\n"),
        json!({"b":2}),
        "x",
    );
    rend(
        "duplicates in source changed",
        Some("---\nb: 1\nb: 2\n---\n"),
        json!({"b":3}),
        "x",
    );
    rend(
        "same_value numbers",
        Some("---\nn: 1.0\n---\n"),
        json!({"n":1}),
        "x",
    );
    rend(
        "same_value numbers 0x",
        Some("---\nn: 0x10\n---\n"),
        json!({"n":16}),
        "x",
    );
    rend(
        "same_value string vs number",
        Some("---\nn: 1\n---\n"),
        json!({"n":"1"}),
        "x",
    );
    rend(
        "same_value nested",
        Some("---\nn: {a: [1, 2]}\n---\n"),
        json!({"n":{"a":[1,2]}}),
        "x",
    );
    rend(
        "same_value nested order",
        Some("---\nn: {a: 1, b: 2}\n---\n"),
        json!({"n":{"b":2,"a":1}}),
        "x",
    );
    rend(
        "same_value null vs missing",
        Some("---\nn:\n---\n"),
        json!({}),
        "x",
    );
    rend("source body None (default)", None, json!({"a":1}), "");
    let mut s = PageSource::default();
    s.raw_head = "---\nz: 1\n---\n".into();
    s.raw_yaml = "z: 1".into();
    s.raw_data = Some(m(json!({"z":1})));
    s.key_order = vec!["z".into()];
    println!(
        "## default+raw source: {:?}",
        render_page_text(m(json!({"z":2})), Some(&s), "b")
    );
    let mut s = PageSource::default();
    s.raw_data = Some(m(json!({"z":1})));
    println!(
        "## raw_data without raw_head: {:?}",
        render_page_text(m(json!({"z":2})), Some(&s), "b")
    );
    println!(
        "## raw_data without raw_head unchanged: {:?}",
        render_page_text(m(json!({"z":1})), Some(&s), "b")
    );
}
