include!("common_patch_pub.rs.inc");
fn main() {
    run(
        "id appended",
        "---\ntitle: A\n---\nbody\n",
        json!({"id":"x1"}),
    );
    run(
        "id appended after comment-keep",
        "---\n# note\ntitle: A # keep\n---\n",
        json!({"id":"Qk3_x9Lm-0aBcD2e"}),
    );
    run(
        "flow root declined",
        "---\n{a: 1, b: 2}\n---\nbody\n",
        json!({"id":"Qk3_x9Lm-0aBcD2e"}),
    );
    run(
        "replace id keeps comment",
        "---\nid: abc # c\ntitle: T\n---\n",
        json!({"id":"new1"}),
    );
    run(
        "replace id numeric old",
        "---\nid: 12345\n---\n",
        json!({"id":"new1"}),
    );
    run(
        "scalar style kept double",
        "---\ntitle: \"Old\"\n---\n",
        json!({"title":"New"}),
    );
    run(
        "scalar style kept single",
        "---\ntitle: 'Old'\n---\n",
        json!({"title":"New"}),
    );
    run(
        "scalar style plain",
        "---\ntitle: Old\n---\n",
        json!({"title":"New"}),
    );
    run(
        "plain needs quotes",
        "---\ntitle: Old\n---\n",
        json!({"title":"a: b"}),
    );
    run(
        "plain needs quotes 2",
        "---\ntitle: Old\n---\n",
        json!({"title":"true"}),
    );
    run(
        "plain newline",
        "---\ntitle: Old\n---\n",
        json!({"title":"a\nb"}),
    );
    run(
        "single needs double",
        "---\ntitle: 'Old'\n---\n",
        json!({"title":"a\nb"}),
    );
    run(
        "single with quote",
        "---\ntitle: 'Old'\n---\n",
        json!({"title":"it's"}),
    );
    run(
        "double with quote",
        "---\ntitle: \"Old\"\n---\n",
        json!({"title":"say \"x\""}),
    );
    run(
        "null removes with comments",
        "---\n# before a\na: 1\n# before b\nb: 2 # trailing\nc: 3\n---\nbody",
        json!({"b":null}),
    );
    run(
        "null removes last",
        "---\na: 1\nb: 2\n---\nbody",
        json!({"b":null}),
    );
    run(
        "remove all keys",
        "---\na: 1\nb: 2\n---\nbody",
        json!({"a":null,"b":null}),
    );
    run(
        "remove all keys bom crlf",
        "\u{feff}---\r\na: 1\r\n---\r\nbody",
        json!({"a":null}),
    );
    run(
        "unchanged",
        "---\na: 1   # c\nb:    x\n---\nbody",
        json!({"a":1}),
    );
    run(
        "unchanged empty set",
        "---\na: 1   # c\nb:    x\n---\nbody",
        json!({}),
    );
    run(
        "untouched lines kept",
        "---\na:   1\nb: [ x,y ]\nc:\n    - p\n    - q\nd: |\n  text\n---\nbody",
        json!({"a":2}),
    );
    run(
        "crlf + bom",
        "\u{feff}---\r\ntitle: A\r\nb: 1\r\n---\r\nbody\r\n",
        json!({"title":"B","new":"v"}),
    );
    run(
        "declined keeps bom and terminator",
        "\u{feff}---\r\n{a: 1}\r\n---\r\nbody",
        json!({"a":2}),
    );
    run(
        "mixed terminators",
        "---\r\na: 1\nb: 2\r\n---\nbody",
        json!({"c":3}),
    );
    run(
        "opener closer trailing spaces",
        "---  \na: 1\n---\t\nbody",
        json!({"a":2}),
    );
    run("no frontmatter lf", "body\nmore\n", json!({"id":"x"}));
    run("no frontmatter crlf", "body\r\nmore\r\n", json!({"id":"x"}));
    run("no frontmatter bom", "\u{feff}body\n", json!({"id":"x"}));
    run("no frontmatter empty file", "", json!({"id":"x"}));
    run("no frontmatter null only", "body\n", json!({"id":null}));
    run("empty block", "---\n# c\n---\nbody", json!({"id":"x"}));
    run(
        "empty block no comment",
        "---\n---\nbody",
        json!({"id":"x"}),
    );
    run("unreadable", "---\na: [1\n---\nbody", json!({"id":"x"}));
    run("non-mapping", "---\n- a\n---\nbody", json!({"id":"x"}));
    run(
        "body untouched",
        "---\na: 1\n---\n---\n a: not fm\n",
        json!({"a":2}),
    );
    run(
        "dup keys declined",
        "---\na: 1\na: 2\n---\n",
        json!({"b":1}),
    );
    run(
        "anchor declined",
        "---\na: &x 1\nb: *x\n---\n",
        json!({"c":1}),
    );
    run("tag declined", "---\na: !!str 1\n---\n", json!({"c":1}));
    run(
        "explicit key declined",
        "---\n? a\n: 1\n---\n",
        json!({"c":1}),
    );
    run(
        "block scalar changed declined",
        "---\na: |\n  x\n---\n",
        json!({"a":"y"}),
    );
    run(
        "block scalar other key changed",
        "---\na: |\n  x\nb: 1\n---\n",
        json!({"b":2}),
    );
    run(
        "text above first key declined",
        "---\n---\n---\n",
        json!({"a":1}),
    );
    run(
        "unusual key declined (indented root)",
        "---\n  a: 1\n---\n",
        json!({"b":1}),
    );
    run(
        "quoted key ok",
        "---\n\"a b\": 1\nc: 2\n---\n",
        json!({"c":3}),
    );
    run(
        "multiline plain old value",
        "---\na: x\n  y\nb: 1\n---\n",
        json!({"a":"z"}),
    );
    run(
        "list replace",
        "---\ntags: [a, b]\nx: 1\n---\n",
        json!({"tags":["c","d"]}),
    );
    run(
        "list block replace",
        "---\ntags:\n  - a\n  - b\nx: 1\n---\n",
        json!({"tags":["c"]}),
    );
    run(
        "list to scalar",
        "---\ntags:\n  - a\nx: 1\n---\n",
        json!({"tags":"s"}),
    );
    run(
        "scalar to list",
        "---\ntags: s\nx: 1\n---\n",
        json!({"tags":["a","b"]}),
    );
    run(
        "empty to value",
        "---\nstatus: \"\"\nx: 1\n---\n",
        json!({"status":"Done"}),
    );
    run(
        "null to value",
        "---\nstatus:\nx: 1\n---\n",
        json!({"status":"Done"}),
    );
    run(
        "value to empty list",
        "---\ntags: [a]\n---\n",
        json!({"tags":[]}),
    );
    run(
        "nested map new",
        "---\na: 1\n---\n",
        json!({"database":{"properties":[{"id":"x","name":"X"}]}}),
    );
    run(
        "new key appended",
        "---\na: 1\nb: 2\n\n# trailing comment\n---\n",
        json!({"c":3}),
    );
    run(
        "order of new keys",
        "---\na: 1\n---\n",
        json!({"order":"i","id":"x","zeta":1,"alpha":2}),
    );
    run("number kept hex", "---\nn: 0x1A\n---\n", json!({"n":255}));
    run(
        "number kept float",
        "---\nn: 4.50\n---\n",
        json!({"n":1.25}),
    );
    run("number kept exp", "---\nn: 1e3\n---\n", json!({"n":2500}));
    run("bool", "---\nb: true\n---\n", json!({"b":false}));
    run(
        "comment after value kept",
        "---\na: 1 # why\n---\n",
        json!({"a":2}),
    );
    run(
        "block scalar new w/ comment",
        "---\na: x # why\n---\n",
        json!({"a":"l1\nl2"}),
    );
    run(
        "key moved order irrelevant",
        "---\nb: 1\na: 2\n---\n",
        json!({"a":3,"b":4}),
    );
    run(
        "integer-like keys",
        "---\n2024: x\na: 1\n---\n",
        json!({"a":2}),
    );
    run(
        "set key case differs",
        "---\nTitle: A\n---\n",
        json!({"title":"B"}),
    );
}
