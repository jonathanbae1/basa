use basa_core::model::*;
use serde_json::{Value, json};
fn main() {
    let full = json!({"id":"p","parentId":"q","title":"T","icon":"x","kind":"database","order":2,"createdAt":1,"updatedAt":2,"trashedAt":3,"archivedAt":4,"hideTasks":true,"favorite":true,"dailyDate":"2026-01-01","lastOpenedAt":5,"tags":["a"],"properties":{"x":"y"},"extra":{"k":1},"database":{"properties":[],"views":[]},"cover":"c","encrypted":true,"path":"T.md","orderKey":"i","favoriteKey":"j","idStored":true});
    for key in full.as_object().unwrap().keys() {
        let mut v = full.clone();
        v.as_object_mut().unwrap().remove(key);
        match serde_json::from_value::<PageMeta>(v) {
            Ok(m) => println!(
                "PageMeta without {key}: OK -> {}",
                serde_json::to_string(&m).unwrap().len()
            ),
            Err(e) => println!("PageMeta without {key}: ERR {e}"),
        }
    }
    // null for each
    for key in full.as_object().unwrap().keys() {
        let mut v = full.clone();
        v.as_object_mut().unwrap().insert(key.clone(), Value::Null);
        match serde_json::from_value::<PageMeta>(v) {
            Ok(_) => println!("PageMeta {key}=null: OK"),
            Err(e) => println!("PageMeta {key}=null: ERR {e}"),
        }
    }
    // serialization skip rules
    let mut m: PageMeta = serde_json::from_value(full.clone()).unwrap();
    m.order_key = None;
    m.favorite_key = None;
    println!("{}", serde_json::to_string(&m).unwrap());
    // view full-key table
    let view = json!({"id":"v","name":"V","type":"table"});
    let full_view = json!({"id":"v","name":"V","type":"table","filters":[],"sorts":[],"groupBy":null,"dateProp":null,"hidden":[],"widths":{},"filterMode":"and","properties":[],"wrap":true,"pageIcons":true,"frozen":0,"groupOrder":[],"groupHidden":[],"calcs":{},"endProp":"e","zoom":"week","subItems":"flat","subGroupBy":"g"});
    let v: ViewDef = serde_json::from_value(full_view.clone()).unwrap();
    println!("viewdef empties: {}", serde_json::to_string(&v).unwrap());
    let _ = view;
    // required for view
    for key in [
        "id", "name", "type", "filters", "sorts", "groupBy", "dateProp", "hidden",
    ] {
        let mut x = full_view.clone();
        x.as_object_mut().unwrap().remove(key);
        println!(
            "ViewDef without {key}: {}",
            match serde_json::from_value::<ViewDef>(x) {
                Ok(_) => "OK".to_string(),
                Err(e) => e.to_string(),
            }
        );
    }
    // typed wrong
    for (l, x) in [
        (
            "hidden=null",
            json!({"id":"v","name":"V","type":"table","hidden":null}),
        ),
        (
            "filters=null",
            json!({"id":"v","name":"V","type":"table","filters":null}),
        ),
        (
            "widths str",
            json!({"id":"v","name":"V","type":"table","widths":{"a":"x"}}),
        ),
        (
            "frozen neg",
            json!({"id":"v","name":"V","type":"table","frozen":-1}),
        ),
        (
            "frozen float",
            json!({"id":"v","name":"V","type":"table","frozen":1.5}),
        ),
        (
            "wrap null",
            json!({"id":"v","name":"V","type":"table","wrap":null}),
        ),
    ] {
        println!(
            "ViewDef {l}: {}",
            match serde_json::from_value::<ViewDef>(x) {
                Ok(v) => format!("OK {}", serde_json::to_string(&v).unwrap()),
                Err(e) => e.to_string(),
            }
        );
    }
    for (l, x) in [
        (
            "decimals 300",
            json!({"id":"a","name":"A","type":"number","decimals":300}),
        ),
        (
            "decimals neg",
            json!({"id":"a","name":"A","type":"number","decimals":-1}),
        ),
        (
            "max str",
            json!({"id":"a","name":"A","type":"number","max":"x"}),
        ),
        (
            "options null",
            json!({"id":"a","name":"A","type":"select","options":null}),
        ),
        (
            "display foo",
            json!({"id":"a","name":"A","type":"number","display":"ring"}),
        ),
        (
            "result foo",
            json!({"id":"a","name":"A","type":"formula","result":"zzz"}),
        ),
        (
            "button arr",
            json!({"id":"a","name":"A","type":"button","button":[1]}),
        ),
        (
            "button null",
            json!({"id":"a","name":"A","type":"button","button":null}),
        ),
        (
            "description empty",
            json!({"id":"a","name":"A","type":"text","description":""}),
        ),
    ] {
        println!(
            "PropDef {l}: {}",
            match serde_json::from_value::<PropDef>(x) {
                Ok(v) => format!("OK {}", serde_json::to_string(&v).unwrap()),
                Err(e) => e.to_string(),
            }
        );
    }
    // limit values
    for (l, x) in [
        ("limit 0", json!({"limit":0})),
        ("limit neg", json!({"limit":-1})),
        ("limit big", json!({"limit":5_000_000_000_u64})),
        ("limit float", json!({"limit":1.5})),
    ] {
        println!(
            "RelationDef {l}: {}",
            match serde_json::from_value::<RelationDef>(x) {
                Ok(v) => format!("OK {}", serde_json::to_string(&v).unwrap()),
                Err(e) => e.to_string(),
            }
        );
    }
}
