use basa_core::page_file::*;
use serde_json::json;
fn main() {
    println!("## reserved_property_name");
    for n in [
        "title",
        "Title",
        "TITLE",
        "icon",
        "kind",
        "tags",
        "tag",
        "Tag",
        "database",
        "cover",
        "id",
        "Id",
        "ID",
        "order",
        "Order",
        "favorite",
        "Favorite",
        "hideTasks",
        "hidetasks",
        "HideTasks",
        "aliases",
        "Aliases",
        "alias",
        "name",
        "Name",
        "cssclasses",
        "status",
        "",
        "  title",
        "title ",
        "kind2",
        "Tags ",
        "FAVORITE",
        "ORDER",
        "repeat",
        "templateFor",
        "repeat-into",
    ] {
        println!("{n:?} -> {}", reserved_property_name(n));
    }
    println!("## is_valid_id");
    for n in [
        "a",
        "A",
        "0",
        "-",
        "_",
        "a-b_c",
        "a b",
        "",
        "a.b",
        "é",
        "한",
        "a/b",
        &"a".repeat(64),
        &"a".repeat(65),
        "a\n",
        "\na",
        "a\u{0}",
    ] {
        println!(
            "{:?} -> {}",
            if n.len() > 20 {
                format!("{}…[{}]", &n[..5], n.len())
            } else {
                n.to_string()
            },
            is_valid_id(n)
        );
    }
    println!("## implied_title with daily");
    for (b, d) in [
        ("2026-03-04", Some("2026-03-04")),
        ("x", Some("2026-01-01")),
        ("x", Some("2026-12-31")),
        ("x", Some("2024-02-29")),
        ("x", Some("0001-01-01")),
        ("x", Some("9999-12-31")),
        ("x", Some("2026-02-31")),
        ("x", Some("2026-13-01")),
        ("x", Some("2026-1-1")),
        ("x", Some("")),
        ("x", Some("2026-03-04T10:00")),
    ] {
        println!("({b:?}, {d:?}) -> {:?}", implied_title(b, d));
    }
    println!("## ReadProperty / Options misc");
}
