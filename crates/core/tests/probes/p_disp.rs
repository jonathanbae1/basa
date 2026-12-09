use basa_core::model::*;
fn main() {
    for t in [
        "",
        " ",
        "\u{a0}",
        "\u{feff}",
        "\u{85}",
        "\u{200b}",
        "\u{3000}",
        " x ",
        "\u{feff}x",
        "\u{85}x\u{85}",
        "a\nb",
        "\u{b}",
        "\u{1680}",
        "\u{180e}",
    ] {
        let mut m = PageMeta::new("p".into(), None, String::new());
        m.title = t.into();
        println!("{:?} -> {:?}", t, m.display_title());
    }
}
