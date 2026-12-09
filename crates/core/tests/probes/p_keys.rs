use basa_core::frontmatter_patch::*;
fn run(yaml: &str) {
    println!("yaml={:?}", yaml);
    match split_frontmatter_keys(yaml) {
        None => println!("   None"),
        Some(v) => {
            for (k, r) in v {
                println!("   {k:?} {r:?} = {:?}", &yaml[r.clone()]);
            }
        }
    }
}
fn main() {
    for y in [
        "a: 1\nb: 2\n",
        "a: 1\nb: 2",
        "",
        "\n",
        "# c\n",
        "# lead\na: 1\n\n# above b\nb: 2 # trail\n\n# tail\n",
        "a: 1\r\nb: 2\r\n",
        "a:\n  - x\n  - y\nb: {c: 1}\n",
        "a: |\n  text\n  more\nb: 1\n",
        "a: x\n  cont\nb: 1\n",
        "a:   # c under\n  # c2\nb: 1\n",
        "{a: 1}\n",
        "a: 1\na: 2\n",
        "a: &x 1\n",
        "? a\n: 1\n",
        "  a: 1\n",
        "a: 1\n  b: 2\n",
        "- a\n",
        "just text\n",
        "a: [1\n",
        "\"a b\": 1\n'c': 2\n",
        "a: 1\n\n\nb: 2\n\n\n",
        "a: 1\n# between\n\nb: 2\n",
        "a: 1\n  # indented comment after a\nb: 2\n",
        "a:\n  b:\n    c: 1\n# col0 comment\nd: 2\n",
        "a: 1 # c\n",
        "\ta: 1\n",
        "a:\tb\n",
        "---\na: 1\n",
        "a: 1\n...\n",
        "1: x\ntrue: y\nnull: z\n",
        "'': 1\n",
        "a: 1\nb: 2\n\n\n\n",
    ] {
        run(y);
    }
}
