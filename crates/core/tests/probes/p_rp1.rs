include!("common_read.rs.inc");
fn main() {
    run("empty", "");
    run("body only", "hello\n");
    run("minimal", "---\ntitle: A\n---\nbody\n");
    run("bom", "\u{feff}---\ntitle: A\n---\nbody\n");
    run(
        "all managed",
        "---\ntitle: T\nicon: 📚\ncover: \"linear-gradient(red,blue)\"\nkind: journal\ntags: [a, b]\nid: abc_12-X\norder: i\nfavorite: j\nhideTasks: true\nextra1: v\n---\nbody",
    );
    run("title spaces", "---\ntitle:   \"  spaced  \"\n---\n");
    run("title empty", "---\ntitle: \"\"\n---\n");
    run("title number", "---\ntitle: 123\n---\n");
    run("title bool", "---\ntitle: true\n---\n");
    run("title list", "---\ntitle: [a]\n---\n");
    run("title null", "---\ntitle:\n---\n");
    run("title multi-line", "---\ntitle: \"a\\nb\"\n---\n");
    run("title float", "---\ntitle: 1.50\n---\n");
    run("title Title cap key", "---\nTitle: Cap\n---\n");
    run(
        "title long 500",
        &format!("---\ntitle: {}\n---\n", "x".repeat(500)),
    );
    run(
        "title long 501",
        &format!("---\ntitle: {}\n---\n", "x".repeat(501)),
    );
    run(
        "title long 600 hangul",
        &format!("---\ntitle: {}\n---\n", "한".repeat(600)),
    );
    run(
        "title astral 300",
        &format!("---\ntitle: {}\n---\n", "𠀀".repeat(300)),
    );
    run(
        "icon long 16",
        &format!("---\nicon: {}\n---\n", "x".repeat(16)),
    );
    run(
        "icon long 17",
        &format!("---\nicon: {}\n---\n", "x".repeat(17)),
    );
    run("icon emoji seq", "---\nicon: \"👨‍👩‍👧‍👦\"\n---\n");
    run("icon empty", "---\nicon: \"\"\n---\n");
    run("icon number", "---\nicon: 5\n---\n");
    run(
        "icon astral 9",
        &format!("---\nicon: {}\n---\n", "𠀀".repeat(9)),
    );
    run(
        "icon astral 8",
        &format!("---\nicon: {}\n---\n", "𠀀".repeat(8)),
    );
    run("icon padded", "---\nicon: \"  x  \"\n---\n");
    run("kind each", "---\nkind: page\n---\n");
    run("kind journal", "---\nkind: journal\n---\n");
    run("kind templates", "---\nkind: templates\n---\n");
    run("kind database", "---\nkind: database\n---\n");
    run("kind canvas", "---\nkind: canvas\n---\n");
    run("kind Journal case", "---\nkind: Journal\n---\n");
    run("kind unknown", "---\nkind: notebook\n---\n");
    run("kind number", "---\nkind: 5\n---\n");
    run("kind padded", "---\nkind: \" journal \"\n---\n");
    run("tags list", "---\ntags: [a, \"#b\", c d]\n---\n");
    run("tag key", "---\ntag: x\n---\n");
    run("tags and tag", "---\ntags: [a]\ntag: b\n---\n");
    run("tag and tags order", "---\ntag: b\ntags: [a]\n---\n");
    run("Tags cap", "---\nTags: [a]\n---\n");
    run("tags string", "---\ntags: a, b c\n---\n");
    run("tags null", "---\ntags:\n---\n");
    run(
        "cover gradient",
        "---\ncover: \"linear-gradient(90deg, #fff, #000)\"\n---\n",
    );
    run("cover path", "---\ncover: attachments/pic.png\n---\n");
    run("cover path nested", "---\ncover: a/b/c.jpg\n---\n");
    run("cover url", "---\ncover: https://example.com/a.png\n---\n");
    run("cover dotdot", "---\ncover: ../x.png\n---\n");
    run("cover abs", "---\ncover: /etc/passwd\n---\n");
    run("cover empty", "---\ncover: \"\"\n---\n");
    run("cover number", "---\ncover: 5\n---\n");
    run("cover basa scheme", "---\ncover: basa://files/abc\n---\n");
}
