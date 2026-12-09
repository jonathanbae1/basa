include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    let db = "---\nkind: database\ndatabase:\n  properties:\n    - id: s\n      name: Status\n      type: select\n      options:\n        - {id: a, name: A, color: red}\n  views:\n    - id: v\n      name: All\n      type: table\n---\nbody\n";
    run("database page", db);
    run(
        "database key on page kind",
        "---\ndatabase:\n  properties: []\n  views: []\n---\n",
    );
    run(
        "database key kind journal",
        "---\nkind: journal\ndatabase:\n  properties: []\n  views: []\n---\n",
    );
    run("database kind but no key", "---\nkind: database\n---\n");
    run(
        "database invalid",
        "---\nkind: database\ndatabase: 5\n---\n",
    );
    run(
        "database empty map",
        "---\nkind: database\ndatabase: {}\n---\n",
    );
    run(
        "database props only",
        "---\nkind: database\ndatabase:\n  properties: []\n---\n",
    );
    run("aliases list", "---\naliases: [a, b]\n---\n");
    run("aliases string", "---\naliases: x\n---\n");
    run("aliases alias key", "---\nalias: [a]\n---\n");
    run("aliases Aliases cap", "---\nAliases: [a]\n---\n");
    run(
        "aliases mixed",
        "---\naliases: [a, 1, null, \" b \", \"\", [x]]\n---\n",
    );
    run("aliases dup", "---\naliases: [a, a, A]\n---\n");
    run("aliases comma string", "---\naliases: a, b\n---\n");
    run(
        "extra many",
        "---\nzz: 1\naa: [1,2]\nm: {k: v}\ntitle: T\nfoo: null\n---\n",
    );
    run(
        "extra limit keys",
        &format!(
            "---\n{}\n---\n",
            (0..250)
                .map(|i| format!("k{i}: {i}"))
                .collect::<Vec<_>>()
                .join("\n")
        ),
    );
    run("frontmatter error", "---\na: [1\n---\nbody\n");
    run("frontmatter not mapping", "---\n- a\n---\nbody\n");
    run("crlf", "---\r\ntitle: A\r\n---\r\nbody\r\n");
    run("body leading blank", "---\ntitle: A\n---\n\n\nbody");
    run("empty block", "---\n---\nbody");
    run("dots closer", "---\ntitle: A\n...\nbody");
    run("no fm starts with dashes", "---\ntext\n");
    run(
        "tag + tags + aliases order",
        "---\ntags: [b]\ntag: [a]\n---\n",
    );
}
