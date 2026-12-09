use basa_core::frontmatter_patch::*;
fn run(yaml: &str) {
    println!("yaml={:?}", yaml);
    match split_frontmatter_keys(yaml) {
        None => println!("   None"),
        Some(v) => {
            if v.is_empty() {
                println!("   (no entries)");
            }
            for (k, r) in v {
                println!("   {k:?} {r:?} = {:?}", &yaml[r.clone()]);
            }
        }
    }
}
fn main() {
    for y in [
        "\n# c\na: 1\n",
        "\n\n# c\n\na: 1\nb: 2\n",
        "# c1\n\n# c2\na: 1\n",
        "# c1\n\na: 1\n",
        "a: 1\n# c1\n\n# c2\nb: 2\n",
        "a: 1\n\n# c1\n\nb: 2\n",
        "a:\n# col0 comment under empty\nb: 1\n",
        "a:\n  # indented under empty\nb: 1\n",
        "a:\n\n  # indented after blank under empty\nb: 1\n",
        "a: 1\n  # indented\n\n  # indented2\nb: 2\n",
        "a: [x,\n  y]\nb: 1\n",
        "a: x\n\n  y\nb: 1\n",
        "a: |\n  x\n\n  y\n\nb: 1\n",
        "a: |+\n  x\n\nb: 1\n",
        "a:\n  - x\n\n  - y\nb: 1\n",
        "a:\n  k: 1\n\n  j: 2\nb: 1\n",
        "a: 1 # c\n# above b\nb: 2\n",
        "a: 1\n#\nb: 2\n",
        "a: 1\n   \nb: 2\n",
        "a: 1\n\t\nb: 2\n",
        "a: 1\nb: 2\n# t1\n\n# t2\n",
        "# only comments\n\n# more\n",
        "\n\n\n",
        "a: 1\r\n\r\n# c\r\nb: 2\r\n",
    ] {
        run(y);
    }
}
