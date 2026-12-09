include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    cp("cover empty", "---\ncover: \"\"\n---\n");
    cp("cover blank", "---\ncover: \"   \"\n---\n");
    cp("cover trimmed", "---\ncover: \"  a.png  \"\n---\n");
    cp("id valid", "---\nid: abc_12-X\n---\n");
    cp("id numeric", "---\nid: 12345\n---\n");
    cp("id quoted numeric", "---\nid: \"12345\"\n---\n");
    cp("id 64", &format!("---\nid: {}\n---\n", "a".repeat(64)));
    cp("id 65", &format!("---\nid: {}\n---\n", "a".repeat(65)));
    cp("id empty", "---\nid: \"\"\n---\n");
    cp("id null", "---\nid:\n---\n");
    cp("id space", "---\nid: \"a b\"\n---\n");
    cp("id padded", "---\nid: \" ab \"\n---\n");
    cp("id dot", "---\nid: \"a.b\"\n---\n");
    cp("id unicode", "---\nid: \"한글\"\n---\n");
    cp("id list", "---\nid: [a]\n---\n");
    cp("id bool", "---\nid: true\n---\n");
    cp("id float", "---\nid: 1.5\n---\n");
    cp("id uppercase key", "---\nID: abc\n---\n");
    cp("id Id key", "---\nId: abc\n---\n");
    cp("id plain valid-looking null", "---\nid: null\n---\n");
    cp("id with newline", "---\nid: \"a\\n\"\n---\n");
    cp("order valid", "---\norder: i\n---\n");
    cp("order i0 invalid", "---\norder: i0\n---\n");
    cp("order uppercase", "---\norder: I\n---\n");
    cp(
        "order 24",
        &format!("---\norder: {}\n---\n", "a".repeat(24)),
    );
    cp(
        "order 25",
        &format!("---\norder: {}\n---\n", "a".repeat(25)),
    );
    cp("order number", "---\norder: 5\n---\n");
    cp("order quoted number", "---\norder: \"5\"\n---\n");
    cp("order empty", "---\norder: \"\"\n---\n");
    cp("order null", "---\norder:\n---\n");
    cp("order dash", "---\norder: a-b\n---\n");
    cp("order float", "---\norder: 1.5\n---\n");
    cp("order bool", "---\norder: true\n---\n");
    cp("order padded", "---\norder: \" i \"\n---\n");
    cp("favorite valid", "---\nfavorite: j\n---\n");
    cp("favorite true", "---\nfavorite: true\n---\n");
    cp("favorite i0", "---\nfavorite: i0\n---\n");
    cp("favorite null", "---\nfavorite:\n---\n");
    cp("favorite number", "---\nfavorite: 3\n---\n");
    cp("hide true", "---\nhideTasks: true\n---\n");
    cp("hide false", "---\nhideTasks: false\n---\n");
    cp("hide string true", "---\nhideTasks: \"true\"\n---\n");
    cp("hide yes", "---\nhideTasks: yes\n---\n");
    cp("hide 1", "---\nhideTasks: 1\n---\n");
    cp("hide null", "---\nhideTasks:\n---\n");
    cp("hide lowercase key", "---\nhidetasks: true\n---\n");
    cp("hide Cap key", "---\nHideTasks: true\n---\n");
    cp(
        "all invalid",
        "---\nid: 5\norder: I\nfavorite: true\nhideTasks: 1\n---\n",
    );
    cp(
        "invalid id twice duplicate keys",
        "---\nid: 5\nid: abc\n---\n",
    );
}
