//! The YAML writer compared with the npm package `yaml` 2.9.1.
//!
//! `data/emit-join-random.jsonl` holds 2,000 random mappings (the generator of
//! `js/gen_join.mjs`, seed 1) and `data/emit-join-edge.jsonl` the hand-picked values of
//! `js/edge_join.mjs`, each with the text `YAML.stringify` writes for it with
//! `{ lineWidth: 0, defaultStringType: 'PLAIN', defaultKeyType: 'PLAIN' }`, framed as
//! `---\n<yaml>\n---\nBODY\n`. The seven edge cases the writer is documented to write
//! differently (EM-8, EM-12, negative zero through JSON, and a decimal that `serde_json` reads one unit in the last place off) are tested below.

use basa_core::frontmatter::join_frontmatter;
use serde_json::{Map, Value};

fn replay(table: &str) -> usize {
    let mut count = 0;
    for line in table.lines() {
        let row: Value = serde_json::from_str(line).expect("a JSON line");
        let map: Map<String, Value> = serde_json::from_str(row["map"].as_str().unwrap()).unwrap();
        let got = join_frontmatter(&map, "BODY\n");
        assert_eq!(got, row["yaml"].as_str().unwrap(), "{}", row["map"]);
        count += 1;
    }
    count
}

#[test]
fn two_thousand_random_mappings_equal_yaml() {
    assert_eq!(replay(include_str!("data/emit-join-random.jsonl")), 2000);
}

#[test]
fn hand_picked_values_equal_yaml() {
    assert!(replay(include_str!("data/emit-join-edge.jsonl")) >= 160);
}

fn join(json: &str) -> String {
    join_frontmatter(
        &serde_json::from_str::<Map<String, Value>>(json).unwrap(),
        "BODY\n",
    )
}

#[test]
fn where_the_writer_differs_from_yaml() {
    // EM-8 (1): an empty mapping is no block.
    assert_eq!(join("{}"), "BODY\n");
    // EM-8 (2): a key over 1,024 characters is a simple key, where yaml writes `? key`.
    let key = "k".repeat(1030);
    assert_eq!(
        join(&format!("{{\"{key}\": 1}}")),
        format!("---\n{key}: 1\n---\nBODY\n")
    );
    assert_eq!(
        join(&format!("{{\"{key}\": [1, 2]}}")),
        format!("---\n{key}:\n  - 1\n  - 2\n---\nBODY\n")
    );
    // EM-5: negative zero keeps its sign (JSON text `0` would not).
    assert_eq!(join("{\"a\": -0.0}"), "---\na: -0\n---\nBODY\n");
    // EM-12: the digits of a tie are the larger candidate.
    assert_eq!(
        join("{\"a\": 1243288220110277.25}"),
        "---\na: 1243288220110277.3\n---\nBODY\n"
    );
}

#[test]
fn layout_of_collections() {
    let text = join(r#"{"a": {"b": {"c": [1, {"e": 2}]}}, "l": [[1, 2], [3]], "x": [], "y": {}}"#);
    assert_eq!(
        text,
        "---\na:\n  b:\n    c:\n      - 1\n      - e: 2\nl:\n  - - 1\n    - 2\n  - - 3\nx: []\ny: {}\n---\nBODY\n"
    );
}

#[test]
fn strings_are_quoted_as_yaml_quotes_them() {
    let table: [(&str, &str); 22] = [
        ("yes", "yes"),
        ("2026-01-02", "2026-01-02"),
        ("0b1", "0b1"),
        ("", "\"\""),
        ("a b", "a b"),
        ("a: b", "\"a: b\""),
        ("x #y", "\"x #y\""),
        ("x:", "\"x:\""),
        ("Null", "\"Null\""),
        ("true", "\"true\""),
        ("0o7", "\"0o7\""),
        ("007", "\"007\""),
        (".inf", "\".inf\""),
        ("-", "\"-\""),
        (" lead", "\" lead\""),
        ("---", "---"),
        ("a\"b", "a\"b"),
        ("\"", "'\"'"),
        ("\u{1b}", "\"\\e\""),
        ("a\nb", "|-\n  a\n  b"),
        ("a\n", "|\n  a"),
        ("  lead\nx", "|2-\n    lead\n  x"),
    ];
    for (value, written) in table {
        let map: Map<String, Value> = [("k".to_string(), Value::String(value.to_string()))]
            .into_iter()
            .collect();
        assert_eq!(
            join_frontmatter(&map, ""),
            format!("---\nk: {written}\n---\n"),
            "{value:?}"
        );
    }
}
