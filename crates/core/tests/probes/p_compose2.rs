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
            "{label}: file={:?} managed={} extra={}\n      => {}",
            file,
            managed,
            extra,
            serde_json::to_string(&Value::Object(out)).unwrap()
        );
    }
    comp(
        "tag position",
        Some("---\na: 1\ntag: [x]\nb: 2\n---\n"),
        json!({"tags":["x","y"]}),
        json!({"a":1,"b":2}),
    );
    comp(
        "tag removed",
        Some("---\na: 1\ntag: [x]\nb: 2\n---\n"),
        json!({}),
        json!({"a":1,"b":2}),
    );
    comp(
        "tags and tag both in file",
        Some("---\ntag: [x]\ntags: [y]\n---\n"),
        json!({"tags":["y","z"]}),
        json!({}),
    );
    comp(
        "tags and tag both, managed tags",
        Some("---\ntags: [y]\ntag: [x]\n---\n"),
        json!({"tags":["y","z"]}),
        json!({}),
    );
    comp(
        "Tags (cap) file key, managed tags",
        Some("---\nTags: [y]\n---\n"),
        json!({"tags":["y","z"]}),
        json!({"Tags":["y"]}),
    );
    comp(
        "prop ci: status",
        Some("---\nstatus: Old\n---\n"),
        json!({"Status":"New"}),
        json!({}),
    );
    comp(
        "prop ci: STATUS",
        Some("---\nSTATUS: Old\n---\n"),
        json!({"Status":"New"}),
        json!({}),
    );
    comp(
        "prop ci both: status & Status",
        Some("---\nstatus: Old\nStatus: Old2\n---\n"),
        json!({"Status":"New"}),
        json!({}),
    );
    comp(
        "prop ci both reversed",
        Some("---\nStatus: Old2\nstatus: Old\n---\n"),
        json!({"Status":"New"}),
        json!({}),
    );
    comp(
        "prop ci: two props same lower",
        Some("---\nstatus: Old\n---\n"),
        json!({"Status":"New","STATUS":"N2"}),
        json!({}),
    );
    comp(
        "prop ci vs extra same key",
        Some("---\nstatus: Old\n---\n"),
        json!({"Status":"New"}),
        json!({"status":"E"}),
    );
    comp(
        "prop removed (not in managed)",
        Some("---\nstatus: Old\nx: 1\n---\n"),
        json!({}),
        json!({"x":1}),
    );
    comp(
        "prop key in file but managed has other-case and extra has exact",
        Some("---\nStatus: Old\n---\n"),
        json!({"status":"New"}),
        json!({}),
    );
    comp(
        "id file key id",
        Some("---\na: 1\nid: old\nb: 2\n---\n"),
        json!({"id":"new"}),
        json!({"a":1,"b":2}),
    );
    comp(
        "id removed (managed lacks id)",
        Some("---\na: 1\nid: old\n---\n"),
        json!({}),
        json!({"a":1}),
    );
    comp(
        "order position",
        Some("---\na: 1\norder: i\nb: 2\n---\n"),
        json!({"order":"j"}),
        json!({"a":1,"b":2}),
    );
    comp(
        "favorite position",
        Some("---\nfavorite: i\na: 1\n---\n"),
        json!({"favorite":"j"}),
        json!({"a":1}),
    );
    comp(
        "hideTasks removed",
        Some("---\nhideTasks: true\na: 1\n---\n"),
        json!({}),
        json!({"a":1}),
    );
    comp(
        "title position",
        Some("---\na: 1\ntitle: T\nb: 2\n---\n"),
        json!({"title":"T2"}),
        json!({"a":1,"b":2}),
    );
    comp(
        "title removed then added again new position",
        Some("---\na: 1\n---\n"),
        json!({"title":"T2"}),
        json!({"a":1}),
    );
    comp(
        "kind/database",
        Some("---\nkind: database\nzz: 1\ndatabase:\n  properties: []\n---\n"),
        json!({"kind":"database","database":{"properties":[],"views":[]}}),
        json!({"zz":1}),
    );
    comp(
        "managed key unknown to source and extra has same lower",
        None,
        json!({"Status":"N"}),
        json!({"status":"E"}),
    );
    comp(
        "extra key in file but missing from extra arg",
        Some("---\nfoo: 1\nbar: 2\n---\n"),
        json!({}),
        json!({"bar":2}),
    );
    comp(
        "file key null value",
        Some("---\nfoo:\nbar: 2\n---\n"),
        json!({}),
        json!({"foo":null,"bar":2}),
    );
    comp(
        "aliases",
        Some("---\naliases: [a]\n---\n"),
        json!({}),
        json!({"aliases":["a","b"]}),
    );
}
