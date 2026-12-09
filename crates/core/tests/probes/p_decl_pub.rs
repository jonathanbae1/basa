include!("common_patch_pub.rs.inc");
fn main() {
    let cands = [
        ("directive above", "---\n%YAML 1.2\n---\na: 1\n---\n"),
        ("doc start inside", "---\na: 1\n--- \nb: 2\n---\n"),
        ("text above first key scalar", "---\n\"x\"\na: 1\n---\n"),
        ("trailing text after entries", "---\na: 1\n...\n---\n"),
        (
            "multiline next to comment",
            "---\na: \"x\n  y\" # c\nb: 1\n---\n",
        ),
        (
            "multiline plain next to comment",
            "---\na: x\n  y # c\nb: 1\n---\n",
        ),
        ("block scalar comment", "---\na: | # c\n  x\n---\n"),
        ("key spans lines", "---\n\"a\n b\": 1\n---\n"),
        ("two keys one line flow", "---\n{a: 1}\n---\n"),
        ("empty yaml with only dots", "---\n...\n---\n"),
        ("comment between key and value", "---\na: # c\n  x\n---\n"),
        ("value on next line", "---\na:\n  x\n---\n"),
        ("key indent 1", "---\n a: 1\n b: 2\n---\n"),
        ("tab indent key", "---\n\ta: 1\n---\n"),
        ("sequence root", "---\n- a\n---\n"),
        ("scalar root", "---\nx\n---\n"),
        ("explicit doc end in middle", "---\na: 1\n...\nb: 2\n---\n"),
        ("a: b: c", "---\na: b: c\n---\n"),
        ("anchor on seq value", "---\na: &x [1]\n---\n"),
        ("tag on map", "---\na: !!map {b: 1}\n---\n"),
        ("merge", "---\nx: &m {a: 1}\ny:\n  <<: *m\n---\n"),
        ("long plain", "---\na: x\nb: y\nc: z\n---\n"),
        ("value with # in quotes", "---\na: \"x # y\" # c\n---\n"),
        ("single quote multi-line", "---\na: 'x\n  y'\nb: 1\n---\n"),
        (
            "key with trailing spaces before colon",
            "---\na : 1\nb: 2\n---\n",
        ),
        ("key colon no space quoted value", "---\na:\"x\"\n---\n"),
        (
            "crlf in block scalar",
            "---\r\na: |\r\n  x\r\nb: 1\r\n---\r\n",
        ),
        ("null value then comment lines", "---\na:\n# c\nb: 1\n---\n"),
        (
            "comment line with less indent in list",
            "---\na:\n  - x\n# c\n  - y\nb: 1\n---\n",
        ),
        (
            "seq at same indent as key",
            "---\na:\n- x\n- y\nb: 1\n---\n",
        ),
        (
            "nested map comment",
            "---\na:\n  b: 1\n  # c\n  d: 2\nz: 1\n---\n",
        ),
    ];
    for (l, f) in cands {
        for set in [json!({"zz":1}), json!({"a":"new"})] {
            run(
                &format!("{l} / {}", serde_json::to_string(&set).unwrap()),
                f,
                set,
            );
        }
    }
}
