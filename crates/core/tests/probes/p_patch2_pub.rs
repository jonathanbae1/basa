include!("common_patch_pub.rs.inc");
fn main() {
    run(
        "remove first with leading comment",
        "---\n# lead\na: 1\nb: 2\n---\n",
        json!({"a":null}),
    );
    run(
        "remove first, blank before b",
        "---\na: 1\n\nb: 2\n---\n",
        json!({"a":null}),
    );
    run(
        "remove middle blank-above",
        "---\na: 1\n\nb: 2\n\nc: 3\n---\n",
        json!({"b":null}),
    );
    run(
        "remove middle, comment above and below",
        "---\na: 1\n# about b\nb: 2\n# about c\nc: 3\n---\n",
        json!({"b":null}),
    );
    run(
        "remove middle, indented comment after b",
        "---\na: 1\nb: 2\n  # tail of b\nc: 3\n---\n",
        json!({"b":null}),
    );
    run(
        "remove last with trailing comments",
        "---\na: 1\nb: 2\n# end comment\n---\n",
        json!({"b":null}),
    );
    run(
        "remove only key with comment",
        "---\n# c\na: 1\n---\nbody",
        json!({"a":null}),
    );
    run(
        "remove only key, blank around",
        "---\n\na: 1\n\n---\nbody",
        json!({"a":null}),
    );
    run(
        "remove first, leading blank lines",
        "---\n\n\na: 1\nb: 2\n---\n",
        json!({"a":null}),
    );
    run(
        "remove two adjacent",
        "---\na: 1\nb: 2\nc: 3\nd: 4\n---\n",
        json!({"b":null,"c":null}),
    );
    run(
        "remove two nonadjacent",
        "---\na: 1\nb: 2\nc: 3\nd: 4\n---\n",
        json!({"a":null,"c":null}),
    );
    run(
        "remove last two",
        "---\na: 1\nb: 2\nc: 3\n---\n",
        json!({"b":null,"c":null}),
    );
    run(
        "remove block list entry",
        "---\na: 1\ntags:\n  - x\n  - y\nb: 2\n---\n",
        json!({"tags":null}),
    );
    run(
        "remove multi-line scalar",
        "---\na: 1\nt: |\n  l1\n  l2\nb: 2\n---\n",
        json!({"t":null}),
    );
    run("remove key absent", "---\na: 1\n---\n", json!({"zzz":null}));
    run("remove from empty block", "---\n---\n", json!({"zzz":null}));
    run(
        "remove all with comments",
        "---\n# c1\na: 1\n# c2\nb: 2\n# end\n---\nbody",
        json!({"a":null,"b":null}),
    );
    run(
        "remove all crlf",
        "---\r\na: 1\r\nb: 2\r\n---\r\nbody",
        json!({"a":null,"b":null}),
    );
    run("remove all no body", "---\na: 1\n---\n", json!({"a":null}));
    run(
        "remove all no body eof closer",
        "---\na: 1\n---",
        json!({"a":null}),
    );
    run(
        "remove first and add other",
        "---\na: 1\nb: 2\n---\n",
        json!({"a":null,"c":3}),
    );
    run(
        "remove all and add other",
        "---\na: 1\n---\n",
        json!({"a":null,"c":3}),
    );
    run(
        "remove with set same key twice impossible; remove then unchanged",
        "---\na: 1\n---\n",
        json!({"a":null,"a2":null}),
    );
    run(
        "remove entry whose comment after colon",
        "---\na: # about a\n  - x\nb: 1\n---\n",
        json!({"a":null}),
    );
    run(
        "remove first when file has dots closer",
        "---\na: 1\nb: 2\n...\nbody",
        json!({"a":null}),
    );
    run(
        "remove all dots closer",
        "---\na: 1\n...\nbody",
        json!({"a":null}),
    );
    run(
        "remove all, body begins blank",
        "---\na: 1\n---\n\nbody",
        json!({"a":null}),
    );
}
