include!("common_patch_pub.rs.inc");
fn main() {
    run(
        "replace comment-after-colon empty value",
        "---\na: # about a\nb: 1\n---\n",
        json!({"a":"x"}),
    );
    run(
        "replace empty value w/ comment lines under",
        "---\na:\n  # under a\nb: 1\n---\n",
        json!({"a":"x"}),
    );
    run(
        "replace empty value w/ comment under, to list",
        "---\na:\n  # under a\nb: 1\n---\n",
        json!({"a":["x","y"]}),
    );
    run(
        "replace list having comments",
        "---\na:\n  # c\n  - x # t\n  - y\nb: 1\n---\n",
        json!({"a":["z"]}),
    );
    run(
        "replace map value",
        "---\na:\n  k: 1\n  j: 2\nb: 1\n---\n",
        json!({"a":{"k":9}}),
    );
    run(
        "replace scalar with map",
        "---\na: x # c\nb: 1\n---\n",
        json!({"a":{"k":9}}),
    );
    run(
        "replace flow map with scalar",
        "---\na: {k: 1} # c\nb: 1\n---\n",
        json!({"a":"s"}),
    );
    run(
        "replace multi-line flow list",
        "---\na: [x,\n  y]\nb: 1\n---\n",
        json!({"a":["q"]}),
    );
    run(
        "replace multiline plain",
        "---\na: x\n  y # nope\nb: 1\n---\n",
        json!({"a":"q"}),
    );
    run(
        "replace multiline double-quoted",
        "---\na: \"x\n  y\" # c\nb: 1\n---\n",
        json!({"a":"q"}),
    );
    run(
        "replace plain with empty string",
        "---\na: x\nb: 1\n---\n",
        json!({"a":""}),
    );
    run(
        "replace with null is removal (covered); replace with empty list",
        "---\na: x\nb: 1\n---\n",
        json!({"a":[]}),
    );
    run(
        "replace with empty map",
        "---\na: x\nb: 1\n---\n",
        json!({"a":{}}),
    );
    run(
        "replace double-quoted with number",
        "---\na: \"x\"\n---\n",
        json!({"a":5}),
    );
    run(
        "replace number with string",
        "---\na: 5\n---\n",
        json!({"a":"five"}),
    );
    run(
        "replace number with digit string",
        "---\na: 5\n---\n",
        json!({"a":"6"}),
    );
    run(
        "replace plain str with digit string",
        "---\na: x\n---\n",
        json!({"a":"6"}),
    );
    run(
        "replace double-quoted w digit string",
        "---\na: \"x\"\n---\n",
        json!({"a":"6"}),
    );
    run(
        "replace single-quoted w digit string",
        "---\na: 'x'\n---\n",
        json!({"a":"6"}),
    );
    run(
        "replace plain with bool",
        "---\na: x\n---\n",
        json!({"a":true}),
    );
    run(
        "replace bool with str true",
        "---\na: true\n---\n",
        json!({"a":"true"}),
    );
    run(
        "replace quoted by needs-quote plain",
        "---\na: x\n---\n",
        json!({"a":"- x"}),
    );
    run(
        "replace literal block scalar value declined",
        "---\na: |\n  l1\n  l2\n---\n",
        json!({"a":"l1\nl2\n"}),
    );
    run(
        "replace literal block same value is unchanged",
        "---\na: |\n  l1\n  l2\n---\n",
        json!({"a":"l1\nl2\n"}),
    );
    run(
        "replace folded block",
        "---\na: >\n  l1\n  l2\nb: 1\n---\n",
        json!({"a":"z"}),
    );
    run(
        "replace plain with literal-needing text w/ comment",
        "---\na: x # c\n---\n",
        json!({"a":"l1\nl2\n"}),
    );
    run(
        "replace plain with text ending nl",
        "---\na: x\nb: 1\n---\n",
        json!({"a":"l1\n"}),
    );
    run(
        "replace key whose value on next line",
        "---\na:\n  x\nb: 1\n---\n",
        json!({"a":"z"}),
    );
    run(
        "replace quoted value on next line",
        "---\na:\n  \"x\"\nb: 1\n---\n",
        json!({"a":"z"}),
    );
    run(
        "replace plain with tab-after-colon",
        "---\na:\tx\nb: 1\n---\n",
        json!({"a":"z"}),
    );
    run(
        "replace with many spaces after colon",
        "---\na:     x\nb: 1\n---\n",
        json!({"a":"z"}),
    );
    run(
        "replace one of two keys same line? n/a flow",
        "---\na: 1\nb: 2\n---\n",
        json!({"a":2,"b":1}),
    );
    run(
        "replace null value (explicit null)",
        "---\na: null\nb: 1\n---\n",
        json!({"a":"x"}),
    );
    run(
        "replace ~ value",
        "---\na: ~\nb: 1\n---\n",
        json!({"a":"x"}),
    );
    run(
        "replace plain null-ish with comment",
        "---\na: ~ # c\nb: 1\n---\n",
        json!({"a":"x"}),
    );
    run(
        "replace empty-string quoted with comment",
        "---\na: \"\" # c\n---\n",
        json!({"a":"x"}),
    );
    run(
        "replace value last entry no trailing nl in yaml",
        "---\na: 1\n---",
        json!({"a":2}),
    );
    run(
        "replace plain string w/ unicode",
        "---\na: x\n---\n",
        json!({"a":"한글 é 🙂"}),
    );
    run(
        "replace url",
        "---\nu: http://x\n---\n",
        json!({"u":"https://example.com/a?b=c#d"}),
    );
    run(
        "replace date",
        "---\nd: 2026-01-02\n---\n",
        json!({"d":"2026-02-03"}),
    );
    run(
        "replace date quoted",
        "---\nd: \"2026-01-02\"\n---\n",
        json!({"d":"2026-02-03"}),
    );
}
