include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    fn ap(label: &str, text: &str, base: &str, pre: impl Fn(&mut PageMeta)) {
        let r = read_page_text(text);
        let mut m = PageMeta::new("pid".into(), Some("parent".into()), "A/B.md".into());
        m.title = "Preset".to_string();
        pre(&mut m);
        r.apply_to(&mut m, base);
        println!(
            "## {label}: base={base:?} title={:?} dailyDate={:?}",
            m.title, m.daily_date
        );
    }
    ap("no title key", "---\nicon: x\n---\n", "Base", |_| {});
    ap("no frontmatter", "body", "Base", |_| {});
    ap("empty title", "---\ntitle: \"\"\n---\n", "Base", |_| {});
    ap("title key", "---\ntitle: T\n---\n", "Base", |_| {});
    ap(
        "daily preset no title",
        "---\nicon: x\n---\n",
        "2026-03-04",
        |m| m.daily_date = Some("2026-03-04".into()),
    );
    ap(
        "blank preset title no key",
        "---\nicon: x\n---\n",
        "Base",
        |m| m.title = String::new(),
    );
    ap("error", "---\n[\n---\n", "Base", |_| {});
}
