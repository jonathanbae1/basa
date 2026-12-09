include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    for (l, t) in [
        ("tags only", "---\ntags: [a, b]\n---\n"),
        ("tag only", "---\ntag: x\n---\n"),
        ("tags+tag", "---\ntags: [a]\ntag: b\n---\n"),
        ("tag+tags", "---\ntag: b\ntags: [a]\n---\n"),
        ("Tags cap", "---\nTags: [a]\n---\n"),
        ("TAGS upper+tags", "---\nTAGS: [x]\ntags: [a]\n---\n"),
        ("tags empty", "---\ntags: []\ntag: b\n---\n"),
        ("tags null + tag", "---\ntags:\ntag: b\n---\n"),
        (
            "tags invalid items + tag",
            "---\ntags: [\"a b\"]\ntag: b\n---\n",
        ),
        ("tags string", "---\ntags: a b, c\n---\n"),
        ("tag Tag cap", "---\nTag: x\n---\n"),
        ("tags number + tag", "---\ntags: 5\ntag: z\n---\n"),
        ("tags map + tag", "---\ntags: {a: 1}\ntag: z\n---\n"),
        (
            "tags all invalid + tag",
            "---\ntags: [\"#\", \"1\"]\ntag: z\n---\n",
        ),
    ] {
        let r = read_page_text(t);
        println!(
            "{l}: tags={:?} extra={}",
            r.tags,
            serde_json::to_string(&r.extra).unwrap()
        );
    }
    run("bom crlf", "\u{feff}---\r\ntitle: A\r\n---\r\nbody");
    run("dup keys", "---\nb: 1\na: 2\nb: 3\n---\n");
    run("numeric-like keys", "---\n10: a\n2: b\nx: c\n---\n");
    run("null key", "---\n~: a\nb: 1\n---\n");
    run("empty yaml but spaces", "---\n   \n---\nbody");
}
