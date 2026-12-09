use basa_core::model::*;
use serde_json::{Value, json};
fn t<T: serde::de::DeserializeOwned + serde::Serialize>(label: &str, v: Value) {
    println!(
        "{label}: {}",
        match serde_json::from_value::<T>(v) {
            Ok(x) => format!("OK {}", serde_json::to_string(&x).unwrap()),
            Err(e) => format!("ERR {e}"),
        }
    );
}
fn main() {
    t::<FilterRule>("no id", json!({"prop":"p","op":"is"}));
    t::<FilterRule>("no prop", json!({"id":"f","op":"is"}));
    t::<FilterRule>("no op", json!({"id":"f","prop":"p"}));
    t::<SortRule>("no prop", json!({"dir":"asc"}));
    t::<SelectOption>("no id", json!({"name":"A","color":"red"}));
    t::<SelectOption>("no name", json!({"id":"a","color":"red"}));
    t::<RollupDef>("no relation", json!({"property":"p","function":"sum"}));
    t::<RollupDef>("no function", json!({"relation":"r","property":"p"}));
    t::<ChartDef>("no kind", json!({"x":"s","y":{"function":"countAll"}}));
    t::<ChartDef>("no x", json!({"kind":"bar","y":{"function":"countAll"}}));
    t::<ChartDef>("no y", json!({"kind":"bar","x":"s"}));
    t::<ChartDef>(
        "sort empty explicit",
        json!({"kind":"bar","x":"s","y":{"function":"countAll"},"sort":""}),
    );
    t::<ChartY>("no function", json!({"property":"p"}));
    t::<ViewDef>("no id", json!({"name":"V","type":"table"}));
    t::<ViewDef>("no name", json!({"id":"v","type":"table"}));
    t::<PropDef>("no name", json!({"id":"a","type":"text"}));
    t::<DatabaseDef>("props not list", json!({"properties":5,"views":[]}));
    t::<DocMark>("no type", json!({"attrs":{}}));
    t::<PropValue>("negative number", json!(-3));
    t::<PropValue>("huge", json!(1e300));
    t::<PropValue>("u64 max", json!(18_446_744_073_709_551_615_u64));
    println!(
        "{}",
        serde_json::to_string(&PropValue::Number(f64::NAN)).unwrap()
    );
    println!(
        "{}",
        serde_json::to_string(&PropValue::Number(f64::INFINITY)).unwrap()
    );
    println!(
        "{}",
        serde_json::to_string(&PropValue::Number(-0.0)).unwrap()
    );
    println!(
        "{}",
        serde_json::to_string(&ViewDef {
            widths: Some([("a".to_string(), 120.0)].into()),
            ..Default::default()
        })
        .unwrap()
    );
}
