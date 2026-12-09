use basa_core::frontmatter_patch::*;
use serde_json::json;
fn show(l: &str, f: &[u8], set: serde_json::Value) {
    let p = patch_frontmatter(f, set.as_object().unwrap());
    println!("{l}: {:?} => {:?} whole={}", f, p.bytes, p.rewritten_whole);
}
fn main() {
    show(
        "invalid utf8 in body",
        b"---\na: 1\n---\nbody \xFF here\n",
        json!({"a":2}),
    );
    show(
        "invalid utf8 in body, add key",
        b"---\na: 1\n---\nbody \xFF here\n",
        json!({"b":2}),
    );
    show(
        "invalid utf8 in frontmatter",
        b"---\na: \xFF\n---\nbody\n",
        json!({"b":2}),
    );
    show(
        "invalid utf8 no frontmatter",
        b"body \xFF\n",
        json!({"id":"x"}),
    );
    show(
        "invalid utf8 no frontmatter, null set",
        b"body \xFF\n",
        json!({"id":null}),
    );
    show("utf16 bom", b"\xFF\xFE-\x00-\x00-\x00", json!({"id":"x"}));
    show("empty bytes", b"", json!({"id":"x"}));
    show("empty bytes, empty set", b"", json!({}));
    show("only bom bytes", b"\xEF\xBB\xBF", json!({"id":"x"}));
    show("bom then invalid", b"\xEF\xBB\xBF\xFF", json!({"id":"x"}));
    show("nul bytes", b"---\na: 1\n---\n\x00\x00", json!({"a":2}));
    // all-keys-removal with trailing body edge
    show(
        "remove all, body starts with ---",
        b"---\na: 1\n---\n---\nx\n",
        json!({"a":null}),
    );
    // large key counts
    let mut big = String::from("---\n");
    for i in 0..5000 {
        big.push_str(&format!("k{i}: {i}\n"));
    }
    big.push_str("---\nbody");
    let p = patch_frontmatter(
        big.as_bytes(),
        json!({"k2500":"changed","new":1}).as_object().unwrap(),
    );
    println!(
        "5000 keys: whole={} len_before={} len_after={}",
        p.rewritten_whole,
        big.len(),
        p.bytes.len()
    );
    // set with key that exists in different case only
    show(
        "set Title vs title",
        b"---\ntitle: A\n---\n",
        json!({"Title":"B"}),
    );
    // value types in set: float integer-valued
    show(
        "float 1.0 vs int 1 unchanged",
        b"---\nn: 1\n---\n",
        json!({"n":1.0}),
    );
    show(
        "string number 1 vs 1 changed",
        b"---\nn: 1\n---\n",
        json!({"n":"1"}),
    );
    show(
        "same list unchanged",
        b"---\nl: [a,  b]\n---\n",
        json!({"l":["a","b"]}),
    );
    show(
        "same map different order unchanged",
        b"---\nm: {a: 1, b: 2}\n---\n",
        json!({"m":{"b":2,"a":1}}),
    );
    show(
        "null removal of absent key and add",
        b"---\na: 1\n---\n",
        json!({"zz":null,"b":2}),
    );
    show(
        "set empty string over missing",
        b"---\na: 1\n---\n",
        json!({"b":""}),
    );
    show(
        "set empty list over missing",
        b"---\na: 1\n---\n",
        json!({"b":[]}),
    );
    show(
        "set empty string over absent value ('b:')",
        b"---\nb:\n---\n",
        json!({"b":""}),
    );
    show(
        "set null-valued existing key stays?",
        b"---\nb:\n---\n",
        json!({"b":null}),
    );
}
