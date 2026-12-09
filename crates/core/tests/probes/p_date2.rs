include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    let date: PropDef = serde_json::from_value(json!({"id":"p","name":"P","type":"date"})).unwrap();
    for raw in [
        "2026-01-02 2026-01-05",
        "2026-01-02 / 2026-01-05",
        "2026-01-02,2026-01-05",
        "2026-01-02/ 2026-01-05",
        "2026-01-02/2026-1-5",
        "2026-01-02/2026-01-05junk",
        "2026-01-02//2026-01-05",
        "\t2026-01-02",
        "\u{a0}2026-01-02",
        "\u{feff}2026-01-02",
        "\u{85}2026-01-02",
        "２０２６-01-02",
        "2026-01-02/２０２６-01-05",
        "2026-00-00",
        "2026-01-02\n2026-01-05",
        "2026-01-02/2026-01-05/",
        "0000-00-00",
        "-2026-01-02",
        "2026-01-02/2026-01-02",
        "2026-01-02-2026-01-05",
    ] {
        let mut mk = || "n".to_string();
        let r = read_property(&date, &json!(raw), &mut mk);
        println!("{raw:?} => {}", serde_json::to_string(&r.value).unwrap());
    }
    // day_or_range is pub(crate); reached through the public surface only where a caller exposes it
}
