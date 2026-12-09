include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    cp(
        "title ws around newline",
        "---\ntitle: \"a  \\n  b\"\n---\n",
    );
    cp("title ws lines", "---\ntitle: \"a\\n \\nb\"\n---\n");
    cp("title tab newline", "---\ntitle: \"a\\t\\nb\"\n---\n");
    cp("title newline only edges", "---\ntitle: \"\\n\\nx\"\n---\n");
    cp("icon ws only", "---\nicon: \"   \"\n---\n");
    cp("icon tab", "---\nicon: \"\\t\"\n---\n");
    cp(
        "cover gradient1",
        "---\ncover: \"linear-gradient(red, blue)\"\n---\n",
    );
    cp(
        "cover radial",
        "---\ncover: \"radial-gradient(red, blue)\"\n---\n",
    );
    cp(
        "cover conic",
        "---\ncover: \"conic-gradient(red, blue)\"\n---\n",
    );
    cp(
        "cover Linear caps",
        "---\ncover: \"LINEAR-GRADIENT(red, blue)\"\n---\n",
    );
    cp(
        "cover gradient with url",
        "---\ncover: \"linear-gradient(red, url(x))\"\n---\n",
    );
    cp(
        "cover gradient with semicolon",
        "---\ncover: \"linear-gradient(red, blue); background: x\"\n---\n",
    );
    cp(
        "cover gradient long",
        &format!(
            "---\ncover: \"linear-gradient({})\"\n---\n",
            "r".repeat(300)
        ),
    );
    cp(
        "cover gradient newline",
        "---\ncover: \"linear-gradient(red,\\nblue)\"\n---\n",
    );
    cp(
        "cover gradient leading space",
        "---\ncover: \" linear-gradient(red, blue)\"\n---\n",
    );
    cp("cover path simple", "---\ncover: attachments/a.png\n---\n");
    cp("cover path no folder", "---\ncover: a.png\n---\n");
    cp(
        "cover path spaces",
        "---\ncover: \"attachments/my pic.png\"\n---\n",
    );
    cp("cover path .md", "---\ncover: notes/a.md\n---\n");
    cp(
        "cover path non-image",
        "---\ncover: attachments/a.pdf\n---\n",
    );
    cp(
        "cover path upper ext",
        "---\ncover: attachments/a.PNG\n---\n",
    );
    cp("cover path svg", "---\ncover: attachments/a.svg\n---\n");
    cp("cover path jpg", "---\ncover: attachments/a.jpg\n---\n");
    cp(
        "cover path webp gif avif",
        "---\ncover: attachments/a.webp\n---\n",
    );
    cp("cover path no ext", "---\ncover: attachments/a\n---\n");
    cp("cover path .hidden", "---\ncover: .hidden/x.png\n---\n");
    cp("cover trash", "---\ncover: .trash/x.png\n---\n");
    cp("cover dotdot", "---\ncover: attachments/../x.png\n---\n");
    cp(
        "cover backslash",
        "---\ncover: \"attachments\\\\x.png\"\n---\n",
    );
    cp("cover http", "---\ncover: \"http://x/y.png\"\n---\n");
    cp("cover https", "---\ncover: \"https://x/y.png\"\n---\n");
    cp(
        "cover data uri",
        "---\ncover: \"data:image/png;base64,AAAA\"\n---\n",
    );
    cp("cover file scheme", "---\ncover: \"file:///x.png\"\n---\n");
    cp("cover basa", "---\ncover: \"basa://files/x.png\"\n---\n");
    cp("cover leading slash", "---\ncover: \"/x.png\"\n---\n");
    cp(
        "cover trailing slash",
        "---\ncover: \"attachments/\"\n---\n",
    );
    cp(
        "cover with query",
        "---\ncover: \"attachments/x.png?v=1\"\n---\n",
    );
    cp(
        "cover long path",
        &format!("---\ncover: \"{}.png\"\n---\n", "a".repeat(3000)),
    );
    cp("cover null byte", "---\ncover: \"a\\u0000.png\"\n---\n");
    cp(
        "cover hangul",
        "---\ncover: \"attachments/표지.png\"\n---\n",
    );
    cp("cover list", "---\ncover: [a]\n---\n");
    cp("cover bool", "---\ncover: true\n---\n");
}
