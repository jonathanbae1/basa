//! The frontmatter patcher: 12,000 golden cases, probe tables, number formats and decline conditions.
//!
//! `data/patch-golden-12k.jsonl` records the output bytes and rewrite flag for each `{file, set}`.
//! `data/patch-probes.jsonl` holds the cases of the ten probe outputs `p_patch1` to `p_patch10`.
#![allow(unused, clippy::all)]

#[macro_use]
mod probe_harness;

use basa_core::frontmatter_patch::{patch_frontmatter, split_frontmatter_keys};
use serde_json::{Map, Value, json};

fn set_of(value: Value) -> Map<String, Value> {
    value.as_object().expect("an object").clone()
}

fn patch(file: &str, set: Value) -> (String, bool) {
    let patched = patch_frontmatter(file.as_bytes(), &set_of(set));
    (
        String::from_utf8(patched.bytes).expect("UTF-8"),
        patched.rewritten_whole,
    )
}

fn replay(table: &str) -> usize {
    let mut count = 0;
    for line in table.lines() {
        let row: Value = serde_json::from_str(line).expect("a JSON line");
        let file = row["file"].as_str().unwrap();
        let (out, whole) = patch(file, row["set"].clone());
        let label = row.get("label").and_then(Value::as_str).unwrap_or("golden");
        assert_eq!(
            (out.as_str(), whole),
            (
                row["out"].as_str().unwrap(),
                row["whole"].as_bool().unwrap()
            ),
            "{label}: {file:?} with {}",
            row["set"]
        );
        count += 1;
    }
    count
}

#[test]
fn the_12000_golden_cases_have_no_difference() {
    assert_eq!(replay(include_str!("data/patch-golden-12k.jsonl")), 12_000);
}

#[test]
fn the_cases_of_the_probe_tables() {
    assert!(replay(include_str!("data/patch-probes.jsonl")) >= 350);
}

#[test]
fn a_number_over_a_hexadecimal_token_declines_from_3_4e38() {
    // PT-12: the boundary is exact; `3.4e38` cannot be written as hexadecimal, the double below it can.
    let (out, whole) = patch("---\nn: 0x1A\n---\n", json!({"n": 3.4e38}));
    assert!(whole, "{out:?}");
    let below = f64::from_bits(3.4e38_f64.to_bits() - 1);
    let (out, whole) = patch("---\nn: 0x1A\n---\n", json!({"n": below}));
    assert!(!whole && out.starts_with("---\nn: 0x"), "{out:?}");
    let (out, whole) = patch("---\nn: 0x1A\n---\n", json!({"n": f64::from(f32::MAX)}));
    assert!(whole, "{out:?}");
}

#[test]
fn number_formats_follow_the_old_token() {
    let cases: [(&str, Value, &str); 22] = [
        ("0x1A", json!(255), "0xff"),
        ("0x1A", json!(9_007_199_254_740_992_u64), "0x20000000000000"),
        ("0x1A", json!(0), "0x0"),
        ("0x1A", json!(-1), "-1"),
        ("0x1A", json!(0.5), "0.5"),
        ("0X1A", json!(255), "255"),
        ("+0x1a", json!(255), "255"),
        ("0xg", json!(255), "255"),
        ("0o17", json!(64), "0o100"),
        ("0O7", json!(64), "64"),
        ("017", json!(64), "64"),
        ("1e3", json!(5), "5e+0"),
        ("1E3", json!(0.25), "2.5e-1"),
        ("1e+3", json!(0), "0e+0"),
        ("-1.5e-3", json!(-5), "-5e+0"),
        ("1.5e3", json!(1e21), "1e+21"),
        ("4.50", json!(3), "3.00"),
        ("4.0", json!(3.5), "3.5"),
        ("4.50", json!(0.1), "0.10"),
        ("4.50", json!(3.14159), "3.14159"),
        ("1.5", json!(3), "3"),
        ("12", json!(7), "7"),
    ];
    for (old, new, written) in cases {
        let (out, whole) = patch(&format!("---\nn: {old}\n---\n"), json!({"n": new}));
        assert!(!whole, "{old} -> {new}");
        assert_eq!(out, format!("---\nn: {written}\n---\n"), "{old} -> {new}");
    }
    // A number over a token that is no number is written plainly; padding stops at an exponent.
    assert_eq!(
        patch("---\nn: abc\n---\n", json!({"n": 3})).0,
        "---\nn: 3\n---\n"
    );
    assert_eq!(
        patch("---\nn: 4.50\n---\n", json!({"n": 1e21})).0,
        "---\nn: 1e+21\n---\n"
    );
    assert_eq!(
        patch("---\nn: 4.50\n---\n", json!({"n": 1e-7})).0,
        "---\nn: 1e-7\n---\n"
    );
}

#[test]
fn each_decline_condition_writes_the_block_again() {
    let declines: [(&str, &str, Value); 12] = [
        (
            "flow mapping",
            "---\n{a: 1, b: 2}\n---\nbody\n",
            json!({"a": 5}),
        ),
        (
            "key indented",
            "---\n a: 1\n b: 2\n---\nbody\n",
            json!({"a": 5}),
        ),
        (
            "explicit key",
            "---\n? a\n: 1\nb: 2\n---\nbody\n",
            json!({"b": 5}),
        ),
        (
            "tag on a value",
            "---\na: !!str 1\nb: 2\n---\nbody\n",
            json!({"b": 5}),
        ),
        ("anchor", "---\na: &x 1\nb: 2\n---\nbody\n", json!({"b": 5})),
        ("alias", "---\na: &x 1\nb: *x\n---\nbody\n", json!({"a": 5})),
        (
            "anchor of a merge key",
            "---\nx: &m {a: 1}\n<<: *m\nb: 2\n---\nbody\n",
            json!({"b": 5}),
        ),
        (
            "duplicate keys",
            "---\na: 1\na: 2\nb: 3\n---\nbody\n",
            json!({"b": 5}),
        ),
        (
            "changed literal block",
            "---\na: |\n  x\nb: 2\n---\nbody\n",
            json!({"a": "y"}),
        ),
        (
            "changed folded block",
            "---\na: >-\n  x\nb: 2\n---\nbody\n",
            json!({"a": 3}),
        ),
        (
            "tag line above the first key",
            "---\n!!map\na: 1\nb: 2\n---\nbody\n",
            json!({"a": 5}),
        ),
        (
            "anchor line above the first key",
            "---\n&r\na: 1\nb: 2\n---\nbody\n",
            json!({"a": 5}),
        ),
    ];
    for (label, file, set) in declines {
        let (out, whole) = patch(file, set.clone());
        assert!(whole, "{label}: {out:?}");
        // The block is written again in the opener's line terminator, the body is kept.
        assert!(out.ends_with("---\nbody\n"), "{label}: {out:?}");
        let again = patch(&out, set);
        assert_eq!(
            again.0, out,
            "{label}: a second patch with the same keys changes nothing"
        );
    }
    // Nothing changes: the file is returned as it is, whatever the layout.
    for (label, file, _) in [("flow", "---\n{a: 1}\n---\nb", json!({}))] {
        assert_eq!(
            patch(file, json!({"a": 1})),
            (file.to_string(), false),
            "{label}"
        );
    }
    // A block scalar that is not changed is kept as it is.
    let (out, whole) = patch("---\na: |\n  x\nb: 2\n---\n", json!({"b": 3}));
    assert_eq!(
        (out.as_str(), whole),
        ("---\na: |\n  x\nb: 3\n---\n", false)
    );
    // A block that cannot be read is returned as it is; so is a file with nothing to remove.
    assert_eq!(
        patch("---\na: [1\n---\nbody", json!({"a": 2})),
        ("---\na: [1\n---\nbody".to_string(), false)
    );
    assert_eq!(
        patch("body\n", json!({"a": null})),
        ("body\n".to_string(), false)
    );
}

#[test]
fn creating_removing_and_ordering_keys() {
    // PT-2.1: no block gives a block, after a byte order mark, in the first line terminator of the file.
    assert_eq!(
        patch("body\n", json!({"id": "x"})).0,
        "---\nid: \"x\"\n---\nbody\n"
    );
    assert_eq!(patch("", json!({"id": "x"})).0, "---\nid: \"x\"\n---\n");
    assert_eq!(
        patch("---\ntext", json!({"id": "x"})).0,
        "---\nid: \"x\"\n---\n---\ntext"
    );
    assert_eq!(
        patch("\u{feff}a\r\nb\n", json!({"id": "x"})).0,
        "\u{feff}---\r\nid: \"x\"\r\n---\r\na\r\nb\n"
    );
    assert_eq!(
        patch("a\rb\r\n", json!({"id": "x"})).0,
        "---\nid: \"x\"\n---\na\rb\r\n"
    );
    // PT-5: every key removed deletes the block, comments with it, and keeps a byte order mark.
    assert_eq!(patch("---\na: 1\n---\nbody", json!({"a": null})).0, "body");
    assert_eq!(
        patch("\u{feff}---\r\na: 1\r\n---\r\nbody", json!({"a": null})).0,
        "\u{feff}body"
    );
    assert_eq!(patch("---\n# c\na: 1\n---\n", json!({"a": null})).0, "");
    // PT-3: new keys follow the order of the set, and `id` goes before `order` when `order` is first.
    let order = |set: Value| {
        let out = patch("---\na: 1\n---\n", set).0;
        out.lines()
            .filter_map(|line| line.split(':').next())
            .filter(|key| !key.starts_with('-'))
            .skip(1)
            .take(3)
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        order(json!({"order": "o", "zz": 1, "id": "i"})),
        ["id", "zz", "order"]
    );
    assert_eq!(
        order(json!({"order": "o", "id": "i", "zz": 1})),
        ["id", "order", "zz"]
    );
    assert_eq!(order(json!({"id": "i", "order": "o"})), ["id", "order"]);
    // PT-13: the four keys are written in double quotes, in place too.
    assert_eq!(
        patch("---\nid: abc # c\n---\n", json!({"id": "new1"})).0,
        "---\nid: \"new1\" # c\n---\n"
    );
    assert_eq!(
        patch("---\nId: a\n---\n", json!({"Id": "n"})).0,
        "---\nId: n\n---\n"
    );
    assert_eq!(
        patch("---\n{a: 1}\n---\n", json!({"hideTasks": "t"})).0,
        "---\na: 1\nhideTasks: \"t\"\n---\n"
    );
    // PT-7: the block written again takes the terminator of the opener.
    assert_eq!(
        patch("---\r\n{a: 1}\r\n---\r\nbody", json!({"b": 2})).0,
        "---\r\na: 1\r\nb: 2\r\n---\r\nbody"
    );
    assert_eq!(
        patch("---  \n{a: 1}\n...\nbody", json!({"b": 2})).0,
        "---\na: 1\nb: 2\n---\nbody"
    );
}

#[test]
fn key_spans() {
    let spans = |yaml: &str| {
        split_frontmatter_keys(yaml).map(|keys| {
            keys.into_iter()
                .map(|(key, range)| (key, yaml[range].to_string()))
                .collect::<Vec<_>>()
        })
    };
    let yaml = "# lead\na: 1\n\n# above b\nb: 2 # trail\n\n# tail\n";
    assert_eq!(
        spans(yaml),
        Some(vec![
            ("a".to_string(), "# lead\na: 1".to_string()),
            ("b".to_string(), "\n# above b\nb: 2 # trail".to_string())
        ])
    );
    assert_eq!(
        spans("a: 1\n...\n"),
        Some(vec![("a".to_string(), "a: 1\n...".to_string())])
    );
    assert_eq!(
        spans("a: x\n  cont\nb: 1"),
        Some(vec![
            ("a".to_string(), "a: x\n  cont".to_string()),
            ("b".to_string(), "b: 1".to_string())
        ])
    );
    assert_eq!(spans(""), Some(Vec::new()));
    assert_eq!(spans("# only comments\n\n"), Some(Vec::new()));
    let keys = |yaml: &str| {
        split_frontmatter_keys(yaml)
            .map(|keys| keys.into_iter().map(|(key, _)| key).collect::<Vec<_>>())
    };
    assert_eq!(
        keys("1: x\ntrue: y\nnull: z\n"),
        Some(vec!["1".into(), "true".into(), String::new()])
    );
    assert_eq!(
        keys("\"a b\": 1\n'': 2\n"),
        Some(vec!["a b".into(), String::new()])
    );
    for declined in [
        "{a: 1}\n",
        "a: 1\na: 2\n",
        "a: &x 1\n",
        "? a\n: 1\n",
        "  a: 1\n",
        "- a\n",
        "just text\n",
        "a: [1\n",
    ] {
        assert_eq!(keys(declined), None, "{declined:?}");
    }
    // CRLF ranges end before the carriage return.
    assert_eq!(
        spans("a: 1\r\nb: 2\r\n"),
        Some(vec![
            ("a".to_string(), "a: 1".to_string()),
            ("b".to_string(), "b: 2".to_string())
        ])
    );
}

snapshots!(
    p_patch1_pub,
    p_patch2_pub,
    p_patch3_pub,
    p_patch4_pub,
    p_patch5_pub,
    p_decl_pub,
    p_keepchomp,
    p_keys,
    p_keys2,
    p_bytes
);
