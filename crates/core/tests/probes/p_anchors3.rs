use basa_core::anchors::*;
use basa_core::model::*;
use serde_json::json;
fn heading(t: &str) -> DocNode {
    serde_json::from_value(
        json!({"type":"heading","attrs":{"level":1},"content":[{"type":"text","text":t}]}),
    )
    .unwrap()
}
fn main() {
    let pool = [
        "a", "A", "é", "e", "e\u{301}", "É", "İ", "i", "I", "ı", "ß", "ẞ", "s", "S", "Σ", "σ", "ς",
        " ", "\t", "\u{a0}", "\u{feff}", "\u{2003}", "한", "ᄒ", "ㅎ", "\n", "-", "^", "ǅ", "ǆ",
        "Ǆ", "ﬁ", "fi", "Å", "A\u{30a}", "Å", "K", "k", "\u{200b}", "\u{85}", "\u{1680}",
    ];
    let mut seed: u64 = 12345;
    let mut next = || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize
    };
    let mut disagree = 0;
    let mut agree_true = 0;
    let total = 200_000;
    let mut samples = vec![];
    for _ in 0..total {
        let mk = |n: &mut dyn FnMut() -> usize| {
            let len = n() % 4;
            (0..len).map(|_| pool[n() % pool.len()]).collect::<String>()
        };
        let a = mk(&mut next);
        let b = if next() % 3 == 0 {
            a.clone()
        } else {
            mk(&mut next)
        };
        let got = heading_matches(&heading(&a), &b);
        let want = basa_core::search::fold_text(a.trim()) == basa_core::search::fold_text(b.trim());
        if got {
            agree_true += 1;
        }
        if got != want {
            disagree += 1;
            if samples.len() < 10 {
                samples.push((a, b, got, want));
            }
        }
    }
    println!(
        "pairs={total} matches={agree_true} disagree_with_fold_text(trim)={disagree} samples={samples:?}"
    );
    // alternate: trim after fold
    let mut disagree2 = 0;
    let mut samples2 = vec![];
    let mut seed2: u64 = 777;
    let mut next2 = || {
        seed2 = seed2
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed2 >> 33) as usize
    };
    for _ in 0..total {
        let mk = |n: &mut dyn FnMut() -> usize| {
            let len = n() % 4;
            (0..len).map(|_| pool[n() % pool.len()]).collect::<String>()
        };
        let a = mk(&mut next2);
        let b = if next2() % 3 == 0 {
            a.clone()
        } else {
            mk(&mut next2)
        };
        let got = heading_matches(&heading(&a), &b);
        let want =
            basa_core::search::fold_text(&a).trim() == basa_core::search::fold_text(&b).trim();
        if got != want {
            disagree2 += 1;
            if samples2.len() < 5 {
                samples2.push((a, b, got, want));
            }
        }
    }
    println!("trim-after-fold disagree={disagree2} samples={samples2:?}");
    for (t, a) in [
        ("Café", "cafe"),
        ("Naïve", "NAIVE"),
        ("한글", "한글"),
        ("\u{1112}\u{1161}\u{11ab}", "한"),
        ("한", "\u{1112}\u{1161}\u{11ab}"),
    ] {
        println!("{t:?} vs {a:?}: {}", heading_matches(&heading(t), a));
    }
    // start level float compare
    fn h(text: &str, level: serde_json::Value) -> serde_json::Value {
        json!({"type":"heading","attrs":{"level":level},"content":[{"type":"text","text":text}]})
    }
    let d: DocNode = serde_json::from_value(json!({"type":"doc","content":[h("S", json!(2.5)), h("N", json!(2.7)), h("M", json!(1.5))]})).unwrap();
    let r = anchor_slice(&d, "s").unwrap();
    println!("start 2.5 next 2.7 then 1.5: {} nodes", r.children().len());
    let d: DocNode = serde_json::from_value(
        json!({"type":"doc","content":[h("S", json!(2.0)), h("N", json!(3)), h("M", json!(2))]}),
    )
    .unwrap();
    let r = anchor_slice(&d, "s").unwrap();
    println!("start 2.0 next 3, 2: {} nodes", r.children().len());
    let d: DocNode = serde_json::from_value(
        json!({"type":"doc","content":[h("S", json!(2)), h("N", json!("1")), h("M", json!(2))]}),
    )
    .unwrap();
    let r = anchor_slice(&d, "s").unwrap();
    println!(
        "start 2, next string '1' (=1?), then 2: {} nodes",
        r.children().len()
    );
    let d: DocNode = serde_json::from_value(
        json!({"type":"doc","content":[h("S", json!(1)), h("N", json!(null)), h("M", json!(2))]}),
    )
    .unwrap();
    let r = anchor_slice(&d, "s").unwrap();
    println!("start 1, next null level: {} nodes", r.children().len());
    let d: DocNode = serde_json::from_value(
        json!({"type":"doc","content":[h("S", json!(-1)), h("N", json!(0)), h("M", json!(2))]}),
    )
    .unwrap();
    let r = anchor_slice(&d, "s").unwrap();
    println!("start -1: {} nodes", r.children().len());
}
