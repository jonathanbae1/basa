use basa_core::frontmatter::*;
use serde_json::{Map, Value, json};
fn show(label: &str, v: Value) {
    let r = normalize_extra(&v);
    println!(
        "{label}: {}",
        serde_json::to_string(&Value::Object(r)).unwrap()
    );
}
fn nest(depth: usize) -> Value {
    let mut v = json!("leaf");
    for _ in 0..depth {
        v = json!({"k": v});
    }
    v
}
fn nestl(depth: usize) -> Value {
    let mut v = json!("leaf");
    for _ in 0..depth {
        v = json!([v]);
    }
    v
}
fn main() {
    show("not object: null", json!(null));
    show("not object: list", json!([1]));
    show("not object: string", json!("x"));
    show("empty", json!({}));
    show(
        "scalars",
        json!({"s":"x","n":1,"f":1.5,"b":true,"nul":null,"e":""}),
    );
    show("order kept", json!({"z":1,"a":2,"m":3}));
    println!("-- keys");
    show(
        "managed keys",
        json!({"title":1,"icon":1,"kind":1,"tags":1,"tag":1,"database":1,"cover":1,"id":1,"order":1,"favorite":1,"hideTasks":1,"keep":1}),
    );
    show(
        "managed upper",
        json!({"Title":1,"TAGS":1,"Id":1,"ORDER":1,"Favorite":1,"hidetasks":1,"HideTasks":1,"Cover":1,"DATABASE":1}),
    );
    show(
        "aliases",
        json!({"aliases":["a"],"alias":"x","cssclasses":["c"]}),
    );
    show("empty key", json!({"":1,"a":2}));
    show("blank key", json!({" ":1,"\t":2,"a":3}));
    show("padded key", json!({" a ":1,"b":2}));
    show("padded key collides", json!({" a ":1,"a":2}));
    show("padded managed", json!({" title ":1,"x":1}));
    show("nbsp key", json!({"\u{a0}a\u{a0}":1}));
    show("feff key", json!({"\u{feff}a":1}));
    show("ideographic space key", json!({"\u{3000}a":1}));
    show("proto key", json!({"__proto__":1,"constructor":2}));
    let k200 = "k".repeat(200);
    let k201 = "k".repeat(201);
    show("key 200", json!({k200.clone():1}));
    show("key 201", json!({k201.clone():1}));
    let m200 = "한".repeat(200);
    let m201 = "한".repeat(201);
    show("key 200 hangul", json!({m200.clone():1}));
    show("key 201 hangul", json!({m201.clone():1}));
    let a100 = "𠀀".repeat(100);
    let a101 = "𠀀".repeat(101);
    println!(
        "key 100 astral (200 units): {}",
        normalize_extra(&json!({a100.clone():1})).len()
    );
    println!(
        "key 101 astral (202 units): {}",
        normalize_extra(&json!({a101.clone():1})).len()
    );
    println!(
        "padded 201 (200 + spaces): {}",
        normalize_extra(&json!({format!(" {} ", k200):1})).len()
    );
    println!(
        "padded 202 inner: {}",
        normalize_extra(&json!({format!(" {} ", k201):1})).len()
    );
    // key count limit
    let mut big = Map::new();
    for i in 0..250 {
        big.insert(format!("k{i:03}"), json!(i));
    }
    let r = normalize_extra(&Value::Object(big));
    println!(
        "250 keys -> {} keys, first={:?} last={:?}",
        r.len(),
        r.keys().next(),
        r.keys().last()
    );
    let mut big = Map::new();
    for i in 0..200 {
        big.insert(format!("k{i:03}"), json!(i));
    }
    println!("200 keys -> {}", normalize_extra(&Value::Object(big)).len());
    // count limit with managed keys interleaved (do dropped keys count?)
    let mut big = Map::new();
    for i in 0..150 {
        big.insert(format!("k{i:03}"), json!(i));
        big.insert(format!("title{i}"), json!(i));
    }
    big.insert("title".into(), json!(1));
    let r = normalize_extra(&Value::Object(big));
    println!("150 ok + 150 other + title -> {} keys", r.len());
    // invalid values do not count?
    let mut big = Map::new();
    for i in 0..150 {
        big.insert(format!("a{i:03}"), nest(20));
    }
    for i in 0..150 {
        big.insert(format!("b{i:03}"), json!(i));
    }
    let r = normalize_extra(&Value::Object(big));
    println!(
        "150 dropped-values + 150 ok -> {} keys, first={:?}",
        r.len(),
        r.keys().next()
    );
    let mut big = Map::new();
    for i in 0..150 {
        big.insert(format!(" {i}"), json!(i));
    }
    for i in 0..150 {
        big.insert(format!("{}", i + 1000), json!(i));
    }
    println!(
        "padded duplicates: {}",
        normalize_extra(&Value::Object(big)).len()
    );
    println!("-- values");
    show("nested map depth 3", json!({"a":nest(3)}));
    for d in [1usize, 5, 6, 7, 8, 9, 10] {
        println!(
            "map nest {d}: {}",
            serde_json::to_string(&Value::Object(normalize_extra(&json!({"a": nest(d)})))).unwrap()
        );
    }
    for d in [1usize, 5, 6, 7, 8, 9, 10] {
        println!(
            "list nest {d}: {}",
            serde_json::to_string(&Value::Object(normalize_extra(&json!({"a": nestl(d)}))))
                .unwrap()
        );
    }
    show(
        "list with scalars",
        json!({"a":[1,"x",true,null,[2,null],{"k":null},{}]}),
    );
    show("empty containers", json!({"a":[],"b":{}}));
    show("nulls in map", json!({"a":{"k":null,"j":1}}));
    show("float edge", json!({"a":1e300,"b":-0.0,"c":0.1}));
    let items: Vec<Value> = (0..1000).map(|i| json!(i)).collect();
    let r = normalize_extra(&json!({"a": items}));
    println!(
        "list 1000 items -> {}",
        r.get("a").map_or("dropped".into(), |v| v
            .as_array()
            .map_or("not array".into(), |a| a.len().to_string()))
    );
    let items: Vec<Value> = (0..1001).map(|i| json!(i)).collect();
    let r = normalize_extra(&json!({"a": items}));
    println!(
        "list 1001 items -> {}",
        r.get("a").map_or("dropped".into(), |v| v
            .as_array()
            .map_or("not array".into(), |a| a.len().to_string()))
    );
    let mut m = Map::new();
    for i in 0..1001 {
        m.insert(format!("k{i}"), json!(i));
    }
    let r = normalize_extra(&json!({"a": Value::Object(m)}));
    println!(
        "map 1001 items -> {}",
        r.get("a").map_or("dropped".into(), |v| v
            .as_object()
            .map_or("not object".into(), |a| a.len().to_string()))
    );
    let items: Vec<Value> = (0..600).map(|i| json!([i, i])).collect();
    let r = normalize_extra(&json!({"a": items}));
    println!(
        "list 600 x 2 nested -> {}",
        r.get("a").map_or("dropped".into(), |v| v
            .as_array()
            .map_or("not array".into(), |a| a.len().to_string()))
    );
    let items: Vec<Value> = (0..30)
        .map(|_| json!((0..40).collect::<Vec<_>>()))
        .collect();
    let r = normalize_extra(&json!({"a": items, "b": 1}));
    println!(
        "total items 30*40+30=1230 across nested -> {}",
        r.get("a").map_or("dropped".into(), |v| v
            .as_array()
            .map_or("not array".into(), |a| a.len().to_string()))
    );
    let items: Vec<Value> = (0..30)
        .map(|_| json!((0..40).collect::<Vec<_>>()))
        .collect();
    let r = normalize_extra(&json!({"a": items.clone(), "b": items}));
    println!(
        "two keys each 1230 total items: a={} b={}",
        r.get("a").is_some(),
        r.get("b").is_some()
    );
    let long = "x".repeat(1_000_000);
    let r = normalize_extra(&json!({"a": long}));
    println!(
        "long string value kept: {}",
        r.get("a").map_or(0, |v| v.as_str().unwrap().len())
    );
    // value keys inside maps: managed or long inside nested?
    show("nested managed key", json!({"a":{"title":1,"id":2}}));
    show("nested long key", json!({"a":{ k201.clone(): 1, "ok": 2}}));
    show("nested empty key", json!({"a":{"":1}}));
    show("nested padded key", json!({"a":{" x ":1}}));
}
