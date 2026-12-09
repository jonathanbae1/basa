use basa_core::frontmatter::*;
fn main() {
    let cases = [
        "",
        "   ",
        "\n\n",
        "~",
        "null",
        "# c",
        "a: 1",
        "a: 1\nb: [x, y]",
        "a: {b: 1}",
        "- a",
        "a",
        "[a]",
        "{a: 1}",
        "{}",
        "[]",
        "a: [1",
        "a: 1\n  b: 2",
        "a: 1\na: 2",
        "a: &x 1\nb: *x",
        "a: !tag 1",
        "<<: {a: 1}\nb: 2",
        "a: 1\n---\nb: 2",
        "%YAML 1.2\n---\na: 1",
        "? [a]\n: 1",
        "a: 0x1f\nb: 1e3\nc: .5\nd: 'x'\ne: 007\nf: yes\ng: ~\nh: 2026-01-02",
        "\ta: 1",
        "a:\n\t- x",
        "a:\tb",
        "a: |\n  x\n  y\nb: >\n  p\n  q",
        "a: \"\\u00e9\\t\"",
        "'k': 1\n\"j\": 2",
        "1: a\n2: b",
        "true: 1",
        "null: 1",
        "? a\n: b",
        "a: [1, 2,]",
        "a: b: c",
        "a: 'unterminated",
        "title: A # c\nicon: 🙂",
        "a: -\nb: - x",
        "a: 1\r\nb: 2\r\n",
        "a: 1\rb: 2",
        "key with spaces: v",
        "a: 999999999999999999999",
        "a: 1.0\nb: 1e400\nc: -0",
        "a: .inf\nb: -.INF\nc: .nan",
    ];
    for c in cases {
        let r = read_mapping(c);
        let q = parse_simple(c);
        println!(
            "{c:?}\n   read_mapping={}\n   parse_simple={}",
            match &r {
                Ok(m) => format!("Ok({})", serde_json::to_string(m).unwrap()),
                Err(e) => format!("Err({e:?})"),
            },
            match &q {
                Some(m) => format!("Some({})", serde_json::to_string(m).unwrap()),
                None => "None".into(),
            }
        );
    }
    // depth and alias limits
    let deep = format!("a: {}{}", "[".repeat(200), "]".repeat(200));
    println!(
        "deep200 flow: {:?}",
        read_mapping(&deep)
            .map(|m| m.len())
            .map_err(|e| e.chars().take(120).collect::<String>())
    );
    let deep = format!("a: {}{}", "[".repeat(100), "]".repeat(100));
    println!(
        "deep100 flow: {:?}",
        read_mapping(&deep)
            .map(|m| m.len())
            .map_err(|e| e.chars().take(120).collect::<String>())
    );
    let mut s = String::from("base: &a [1,2,3]\n");
    for i in 0..120 {
        s.push_str(&format!("k{i}: *a\n"));
    }
    println!(
        "120 aliases: {:?}",
        read_mapping(&s)
            .map(|m| m.len())
            .map_err(|e| e.chars().take(150).collect::<String>())
    );
    let mut s = String::from("base: &a [1,2,3]\n");
    for i in 0..90 {
        s.push_str(&format!("k{i}: *a\n"));
    }
    println!(
        "90 aliases: {:?}",
        read_mapping(&s)
            .map(|m| m.len())
            .map_err(|e| e.chars().take(150).collect::<String>())
    );
    let long = format!("a: {}\n", "x".repeat(5_000_000));
    println!(
        "5MB value: {:?}",
        read_mapping(&long)
            .map(|m| m.len())
            .map_err(|e| e.chars().take(100).collect::<String>())
    );
}
