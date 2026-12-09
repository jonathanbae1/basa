include!("common_patch_pub.rs.inc");
fn main() {
    run("bom only keeps", "\u{feff}---\na: 1\n---\n", json!({"a":2}));
    run("bom + closer eof", "\u{feff}---\na: 1\n---", json!({"a":2}));
    run(
        "crlf entire",
        "---\r\na: 1\r\nb:\r\n  - x\r\n---\r\nbody\r\n",
        json!({"a":2,"b":["y","z"]}),
    );
    run(
        "crlf replace multi-line plain",
        "---\r\na: x\r\n  y\r\nb: 1\r\n---\r\n",
        json!({"a":"q"}),
    );
    run(
        "crlf removal",
        "---\r\na: 1\r\n# c\r\nb: 2\r\nc: 3\r\n---\r\n",
        json!({"b":null}),
    );
    run(
        "crlf new multi-line string",
        "---\r\na: 1\r\n---\r\n",
        json!({"b":"l1\nl2\n"}),
    );
    run("crlf in value", "---\na: x\r\nb: 1\n---\n", json!({"b":2}));
    run(
        "lone cr in comment",
        "---\na: 1 # c\rd\nb: 2\n---\n",
        json!({"b":3}),
    );
    run(
        "opener lf closer crlf",
        "---\na: 1\n---\r\nbody",
        json!({"b":3}),
    );
    run(
        "opener crlf closer lf",
        "---\r\na: 1\r\n---\nbody",
        json!({"b":3}),
    );
    run(
        "last interior line has no terminator? (closer eof)",
        "---\na: 1\n---",
        json!({"a":2}),
    );
    run(
        "whole rewrite: opener terminator kept (crlf)",
        "---\r\n{a: 1}\r\n---\r\nbody",
        json!({"b":2}),
    );
    run(
        "whole rewrite: closer eof",
        "---\n{a: 1}\n---",
        json!({"b":2}),
    );
    run(
        "whole rewrite: dots closer",
        "---\n{a: 1}\n...\nbody",
        json!({"b":2}),
    );
    run(
        "whole rewrite: trailing space opener",
        "---  \n{a: 1}\n---\t\nbody",
        json!({"b":2}),
    );
    run(
        "whole rewrite: removes all keys",
        "---\n{a: 1}\n---\nbody",
        json!({"a":null}),
    );
    run(
        "whole rewrite: bom removes all",
        "\u{feff}---\r\n{a: 1}\r\n---\r\nbody",
        json!({"a":null}),
    );
    run(
        "whole rewrite: nested value",
        "---\n{a: 1}\n---\n",
        json!({"b":{"c":[1,2]}}),
    );
    run(
        "whole rewrite: crlf multi-line string",
        "---\r\n{a: 1}\r\n---\r\n",
        json!({"b":"x\ny"}),
    );
    run(
        "whole rewrite: comments lost",
        "---\n# c\na: &x 1\nb: *x # d\n---\n",
        json!({"c":2}),
    );
    run(
        "whole rewrite: key order dup",
        "---\nb: 1\na: 2\nb: 3\n---\n",
        json!({"c":2}),
    );
    run(
        "whole rewrite: dup + set existing",
        "---\nb: 1\na: 2\nb: 3\n---\n",
        json!({"b":9}),
    );
    run(
        "whole rewrite: dup + remove",
        "---\nb: 1\na: 2\nb: 3\n---\n",
        json!({"a":null}),
    );
    run(
        "decline text above first key",
        "---\n# c\n\"x\"\na: 1\n---\n",
        json!({"b":2}),
    );
    run(
        "decline block scalar header with comment",
        "---\na: |  # c\n  x\n---\n",
        json!({"a":"y"}),
    );
    run(
        "decline multiline next to comment",
        "---\na: x\n  y # c\nb: 1\n---\n",
        json!({"a":"z"}),
    );
    run("anchor on key only", "---\n&k a: 1\n---\n", json!({"b":2}));
    run(
        "alias value untouched key changed",
        "---\na: &x 1\nb: *x\n---\n",
        json!({"a":2}),
    );
    run("merge key", "---\n<<: {a: 1}\nb: 2\n---\n", json!({"b":3}));
    run("key null", "---\nnull: z\nb: 2\n---\n", json!({"b":3}));
    run("key tilde", "---\n~: z\nb: 2\n---\n", json!({"b":3}));
    run("key true", "---\ntrue: z\nb: 2\n---\n", json!({"b":3}));
    run("key int", "---\n1: z\nb: 2\n---\n", json!({"b":3}));
    run("key int set", "---\n1: z\nb: 2\n---\n", json!({"1":"y"}));
    run(
        "key quoted number",
        "---\n\"1\": z\nb: 2\n---\n",
        json!({"1":"y"}),
    );
    run(
        "key with colon in quotes",
        "---\n\"a: b\": z\nc: 2\n---\n",
        json!({"a: b":"y"}),
    );
    run("number: leading plus", "---\nn: +3\n---\n", json!({"n":4}));
    run("number: octal 0o", "---\nn: 0o17\n---\n", json!({"n":64}));
    run(
        "number: legacy octal 017",
        "---\nn: 017\n---\n",
        json!({"n":64}),
    );
    run("number: hex upper", "---\nn: 0XFF\n---\n", json!({"n":16}));
    run(
        "number: hex negative new",
        "---\nn: 0x10\n---\n",
        json!({"n":-16}),
    );
    run(
        "number: hex fraction new",
        "---\nn: 0x10\n---\n",
        json!({"n":1.5}),
    );
    run(
        "number: exp float new",
        "---\nn: 1.5e3\n---\n",
        json!({"n":0.25}),
    );
    run("number: exp to int", "---\nn: 1e3\n---\n", json!({"n":5}));
    run(
        "number: exp negative",
        "---\nn: 1e-3\n---\n",
        json!({"n":0.00025}),
    );
    run(
        "number: minfrac 4.50",
        "---\nn: 4.50\n---\n",
        json!({"n":3}),
    );
    run(
        "number: minfrac 4.500",
        "---\nn: 4.500\n---\n",
        json!({"n":3.14159}),
    );
    run("number: minfrac 4.0", "---\nn: 4.0\n---\n", json!({"n":3}));
    run(
        "number: minfrac new needs more digits",
        "---\nn: 4.50\n---\n",
        json!({"n":3.14159}),
    );
    run("number: dot5", "---\nn: .5\n---\n", json!({"n":3.5}));
    run("number: 5.", "---\nn: 5.\n---\n", json!({"n":3.5}));
    run("number: inf", "---\nn: .inf\n---\n", json!({"n":3}));
    run(
        "number: string old",
        "---\nn: abc\n---\n",
        json!({"n":3.50}),
    );
    run("number: huge hex", "---\nn: 0x1A\n---\n", json!({"n":1e40}));
    run(
        "number: hex huge float 3.5e38",
        "---\nn: 0x1A\n---\n",
        json!({"n":3.5e38}),
    );
    run(
        "number: hex 2^53",
        "---\nn: 0x1A\n---\n",
        json!({"n":9_007_199_254_740_992_u64}),
    );
}
