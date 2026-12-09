use basa_core::frontmatter::*;
use serde_json::json;
fn main() {
    // length boundary
    for n in [
        1usize, 50, 63, 64, 65, 100, 127, 128, 129, 199, 200, 201, 250, 255, 256, 257, 300,
    ] {
        let s = "a".repeat(n);
        println!("len {n} ascii: {:?}", normalize_tag(&s).map(|t| t.len()));
    }
    for n in [40usize, 60, 63, 64, 65, 85, 86, 100, 200] {
        let s = "한".repeat(n);
        println!(
            "len {n} hangul(3 bytes each): {:?}",
            normalize_tag(&s).map(|t| t.chars().count())
        );
    }
    // with hash prefix: does the length count the '#'
    for n in [199usize, 200, 201] {
        let s = format!("#{}", "a".repeat(n));
        println!("#+{n}: {:?}", normalize_tag(&s).map(|t| t.len()));
    }
    // char classes
    let ch: Vec<(&str, String)> = vec![
        ("combining mark after a", "a\u{301}".into()),
        ("NFD é", "e\u{301}".into()),
        ("lone combining", "\u{301}".into()),
        ("hangul jamo", "\u{1112}\u{1161}\u{11ab}".into()),
        ("cjk", "漢字".into()),
        ("hiragana", "ひらがな".into()),
        ("katakana", "カタカナ".into()),
        ("arabic", "عربى".into()),
        ("arabic-indic digits only", "٣٣".into()),
        ("arabic digits + letter", "٣a".into()),
        ("fullwidth digits", "１２".into()),
        ("fullwidth letter", "Ａ".into()),
        ("superscript 2", "²".into()),
        ("a²", "a²".into()),
        ("roman numeral Ⅳ", "Ⅳ".into()),
        ("ordinal ª", "ª".into()),
        ("vulgar fraction ½", "½".into()),
        ("underscore only", "_".into()),
        ("dash only", "-".into()),
        ("slash only", "/".into()),
        ("digits and slash", "1/2".into()),
        ("digits and dash", "1-2".into()),
        ("digits and underscore", "1_2".into()),
        ("ascii digits", "123".into()),
        ("digit letter", "1a".into()),
        ("letter digit", "a1".into()),
        ("zero", "0".into()),
        ("math alnum", "𝐀".into()),
        ("emoji ZWJ", "👨\u{200d}👩".into()),
        ("variation selector", "a\u{fe0f}".into()),
        ("tag char", "\u{e0041}".into()),
        ("apostrophe", "a'b".into()),
        ("plus", "a+b".into()),
        ("at", "@a".into()),
        ("colon", "a:b".into()),
        ("percent", "a%".into()),
        ("ampersand", "a&b".into()),
        ("tilde", "~a".into()),
        ("question", "a?".into()),
        ("equals", "a=b".into()),
        ("middle dot", "a·b".into()),
        ("hyphen U+2010", "a\u{2010}b".into()),
        ("en dash", "a–b".into()),
        ("full-width underscore", "a＿b".into()),
        ("sharp", "＃a".into()),
        ("ideographic space inside", "a\u{3000}b".into()),
        ("trailing ideographic space", "a\u{3000}".into()),
        ("leading BOM", "\u{feff}a".into()),
        ("trailing LS", "a\u{2028}".into()),
        ("hash then space then a", "# a".into()),
        ("hash after trim", " #a ".into()),
        ("hash hash space", "## ".into()),
        ("private use", "\u{e000}".into()),
        ("surrogate pair letter 𠀀", "𠀀".into()),
        ("Å (A + ring)", "A\u{30a}".into()),
    ];
    for (l, s) in &ch {
        println!("{l}: {:?} -> {:?}", s, normalize_tag(s));
    }
    println!("## read_tags string splitting");
    for s in [
        "a,b",
        "a, b",
        "a ,b",
        "a;b",
        "a\u{a0}b",
        "a\u{3000}b",
        "a\u{2028}b",
        "a\r\nb",
        "#a,#b",
        "a,,b",
        ",a,",
        ", ,",
        "# a",
        "a #b",
        "a#b c",
        "a/b c/d",
        "a,1,b",
        "  ",
        "\u{feff}a b",
    ] {
        println!("{s:?} -> {:?}", read_tags(&json!(s)));
    }
    println!("## list item whitespace / normalization");
    println!(
        "{:?}",
        read_tags(&json!(["\u{a0}a\u{a0}", "#b", "# c", " #d ", "e f"]))
    );
    println!(
        "dedupe order: {:?}",
        read_tags(&json!(["b", "a", "b", "c", "a"]))
    );
    println!(
        "dedupe after normalize: {:?}",
        read_tags(&json!(["#a", "a", " a "]))
    );
    println!("string dupe: {:?}", read_tags(&json!("a a b a")));
}
