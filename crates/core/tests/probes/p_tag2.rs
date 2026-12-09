use basa_core::frontmatter::*;
fn main() {
    let mut last_ok = 0;
    for n in 1..=300 {
        if normalize_tag(&"a".repeat(n)).is_some() {
            last_ok = n;
        }
    }
    println!("ascii max ok = {last_ok}");
    let mut last_ok = 0;
    for n in 1..=300 {
        if normalize_tag(&"한".repeat(n)).is_some() {
            last_ok = n;
        }
    }
    println!("hangul(BMP, 3 bytes) max ok = {last_ok}");
    let mut last_ok = 0;
    for n in 1..=300 {
        if normalize_tag(&"𠀀".repeat(n)).is_some() {
            last_ok = n;
        }
    }
    println!("astral (4 bytes, 2 UTF-16 units) max ok = {last_ok}");
    let mut last_ok = 0;
    for n in 1..=300 {
        if normalize_tag(&format!("{}/", "a".repeat(n))).is_some() {
            last_ok = n + 1;
        }
    }
    println!("with slash total max ok = {last_ok}");
    let mut last_ok = 0;
    for n in 1..=300 {
        if normalize_tag(&format!("#{}", "a".repeat(n))).is_some() {
            last_ok = n;
        }
    }
    println!("with # prefix, body chars max ok = {last_ok}");
    let mut last_ok = 0;
    for n in 1..=300 {
        if normalize_tag(&format!("  {}  ", "a".repeat(n))).is_some() {
            last_ok = n;
        }
    }
    println!("with spaces, body chars max ok = {last_ok}");
    let mut last_ok = 0;
    for n in 1..=300 {
        if normalize_tag(&format!("{}1", "1".repeat(n))).is_some() {
            last_ok = n;
        }
    }
    println!("digits-only never ok: {last_ok}");
    let mut last_ok = 0;
    for n in 1..=300 {
        if normalize_tag(&format!("{}1", "-".repeat(n))).is_some() {
            last_ok = n + 1;
        }
    }
    println!("dashes+1 total max ok = {last_ok}");
}
