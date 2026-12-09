include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    for n in [1usize, 499, 500, 501, 502, 1000] {
        cp(
            &format!("title {n} ascii"),
            &format!("---\ntitle: {}\n---\n", "x".repeat(n)),
        );
    }
    for n in [250usize, 251, 300, 500, 501] {
        cp(
            &format!("title {n} astral (2 utf16 each)"),
            &format!("---\ntitle: {}\n---\n", "𠀀".repeat(n)),
        );
    }
    for n in [500usize, 501] {
        cp(
            &format!("title {n} hangul"),
            &format!("---\ntitle: {}\n---\n", "한".repeat(n)),
        );
    }
    cp(
        "title 499 + trailing spaces quoted",
        &format!("---\ntitle: \"{}   \"\n---\n", "x".repeat(499)),
    );
    cp("title spaces only", "---\ntitle: \"   \"\n---\n");
    cp("title tab", "---\ntitle: \"\\t\"\n---\n");
    cp(
        "title leading/trailing newline",
        "---\ntitle: \"\\nabc\\n\"\n---\n",
    );
    cp("title crlf inside", "---\ntitle: \"a\\r\\nb\"\n---\n");
    cp("title lone cr", "---\ntitle: \"a\\rb\"\n---\n");
    cp("title two newlines", "---\ntitle: \"a\\n\\nb\"\n---\n");
    cp("title ls ps", "---\ntitle: \"a\\u2028b\\u2029c\"\n---\n");
    cp(
        "title nbsp edges",
        "---\ntitle: \"\\u00a0abc\\u00a0\"\n---\n",
    );
    cp("title control char", "---\ntitle: \"a\\u0001b\"\n---\n");
    cp("title slash", "---\ntitle: \"a/b\"\n---\n");
    cp("title hash", "---\ntitle: \"# x\"\n---\n");
    cp("title only newline", "---\ntitle: \"\\n\"\n---\n");
    cp(
        "title ends nl then text",
        "---\ntitle: |\n  line1\n  line2\n---\n",
    );
    cp(
        "title padded 502 after clean",
        &format!(
            "---\ntitle: \"{}\\n{}\"\n---\n",
            "x".repeat(300),
            "y".repeat(300)
        ),
    );
    for n in [14usize, 15, 16, 17, 20] {
        cp(
            &format!("icon {n} chars"),
            &format!("---\nicon: {}\n---\n", "é".repeat(n)),
        );
    }
    for n in [8usize, 9, 16, 17] {
        cp(
            &format!("icon {n} astral"),
            &format!("---\nicon: {}\n---\n", "𠀀".repeat(n)),
        );
    }
    cp(
        "icon 16 combining",
        &format!("---\nicon: \"{}\"\n---\n", "e\u{301}".repeat(8)),
    );
    cp(
        "icon 17 combining",
        &format!("---\nicon: \"{}\"\n---\n", "e\u{301}".repeat(9)),
    );
    cp("icon newline", "---\nicon: \"a\\nb\"\n---\n");
    cp(
        "title Title key and title",
        "---\nTITLE: X\ntitle: Y\n---\n",
    );
    cp("title key case only", "---\nTITLE: X\n---\n");
    cp("Icon cap", "---\nIcon: X\n---\n");
    cp("Kind cap", "---\nKind: journal\n---\n");
    cp("KIND upper key", "---\nKIND: journal\n---\n");
    cp("Cover cap", "---\nCover: attachments/a.png\n---\n");
    cp("title key padded", "---\n\" title\": X\n---\n");
}
