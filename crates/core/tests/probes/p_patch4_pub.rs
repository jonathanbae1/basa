include!("common_patch_pub.rs.inc");
fn main() {
    run(
        "insert after content, blank lines after",
        "---\na: 1\n\n\n---\n",
        json!({"b":2}),
    );
    run(
        "insert after content, trailing col0 comment",
        "---\na: 1\n# end\n---\n",
        json!({"b":2}),
    );
    run(
        "insert after content, trailing indented comment",
        "---\na: 1\n  # end\n---\n",
        json!({"b":2}),
    );
    run(
        "insert after multi-line entry",
        "---\na:\n  - x\n---\n",
        json!({"b":2}),
    );
    run(
        "insert nested map",
        "---\na: 1\n---\n",
        json!({"b":{"c":{"d":[1,{"e":2}]}}}),
    );
    run(
        "insert list of lists",
        "---\na: 1\n---\n",
        json!({"b":[[1,2],[3]]}),
    );
    run(
        "insert list of maps",
        "---\na: 1\n---\n",
        json!({"b":[{"x":1,"y":2},{"z":3}]}),
    );
    run(
        "insert empty list/map",
        "---\na: 1\n---\n",
        json!({"b":[],"c":{}}),
    );
    run(
        "insert multi-line string",
        "---\na: 1\n---\n",
        json!({"b":"l1\nl2\n"}),
    );
    run(
        "insert string with leading space",
        "---\na: 1\n---\n",
        json!({"b":" x"}),
    );
    run(
        "insert key needing quotes",
        "---\na: 1\n---\n",
        json!({"b: c":"v"}),
    );
    run("insert empty key", "---\na: 1\n---\n", json!({"":"v"}));
    run(
        "insert key with newline",
        "---\na: 1\n---\n",
        json!({"k\nl":"v"}),
    );
    run(
        "insert numbers",
        "---\na: 1\n---\n",
        json!({"i":3,"f":1.5,"neg":-2,"big":12_345_678_901_234_567_890_u64,"exp":1e21,"small":1e-7,"zero":0,"nz":-0.0}),
    );
    run(
        "insert bool/null",
        "---\na: 1\n---\n",
        json!({"t":true,"f":false}),
    );
    run(
        "insert after file with CRLF terminators",
        "---\r\na: 1\r\n---\r\n",
        json!({"b":"x\ny","c":[1]}),
    );
    run(
        "insert special keys order",
        "---\na: 1\n---\n",
        json!({"zz":1,"favorite":"i","hideTasks":true,"id":"x","order":"o","title":"T","tags":["a"]}),
    );
    run(
        "insert id only first",
        "---\na: 1\n---\n",
        json!({"b":1,"id":"x"}),
    );
    run(
        "insert order only",
        "---\na: 1\n---\n",
        json!({"b":1,"order":"x"}),
    );
    run(
        "insert favorite",
        "---\na: 1\n---\n",
        json!({"b":1,"favorite":"x"}),
    );
    run(
        "insert Id uppercase",
        "---\na: 1\n---\n",
        json!({"b":1,"Id":"x"}),
    );
    run(
        "insert into empty block with comments and blank lines",
        "---\n\n# c1\n\n# c2\n---\n",
        json!({"b":1}),
    );
    run(
        "insert into empty block crlf",
        "---\r\n# c\r\n---\r\n",
        json!({"b":1}),
    );
    run(
        "insert, closer at eof without newline",
        "---\na: 1\n---",
        json!({"b":1}),
    );
    run(
        "insert, closer dots",
        "---\na: 1\n...\nbody",
        json!({"b":1}),
    );
    run("insert no body", "---\na: 1\n---\n", json!({"b":1}));
    run(
        "no fm: several keys",
        "body",
        json!({"b":1,"id":"x","order":"y"}),
    );
    run("no fm: all null", "body", json!({"b":null}));
    run(
        "no fm: mixed null and value",
        "body",
        json!({"a":null,"b":2}),
    );
    run("no fm: empty set", "body", json!({}));
    run(
        "no fm: bom + crlf first terminator",
        "\u{feff}line1\r\nline2\n",
        json!({"id":"x"}),
    );
    run(
        "no fm: first terminator is lf, later crlf",
        "line1\nline2\r\n",
        json!({"id":"x"}),
    );
    run(
        "no fm: lone CR first",
        "line1\rline2\r\n",
        json!({"id":"x"}),
    );
    run(
        "no fm: no terminator at all",
        "text only",
        json!({"id":"x"}),
    );
    run(
        "no fm: starts with --- but unclosed",
        "---\ntext",
        json!({"id":"x"}),
    );
    run(
        "no fm: starts with --- unclosed crlf",
        "---\r\ntext",
        json!({"id":"x"}),
    );
    run(
        "no fm: file is empty with bom",
        "\u{feff}",
        json!({"id":"x"}),
    );
    run("no fm: leading blank line", "\nbody", json!({"id":"x"}));
}
