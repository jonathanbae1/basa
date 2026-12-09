use basa_core::model::*;
fn main() {
    println!("PropType {:?}", PropType::default());
    println!("PropValue {:?}", PropValue::default());
    println!("RelationDef {:?}", RelationDef::default());
    println!("RollupDef {:?}", RollupDef::default());
    println!("ChartY {:?}", ChartY::default());
    println!("ChartDef {:?}", ChartDef::default());
    println!("PropDef {:?}", PropDef::default());
    println!("FilterRule {:?}", FilterRule::default());
    println!("ViewDef {:?}", ViewDef::default());
    println!("DatabaseDef {:?}", DatabaseDef::default());
    println!(
        "PageSource {:?}",
        basa_core::page_file::PageSource::default()
    );
    println!(
        "json ViewDef {}",
        serde_json::to_string(&ViewDef::default()).unwrap()
    );
    println!(
        "json PropDef {}",
        serde_json::to_string(&PropDef::default()).unwrap()
    );
    println!(
        "json DatabaseDef {}",
        serde_json::to_string(&DatabaseDef::default()).unwrap()
    );
    println!(
        "json FilterRule {}",
        serde_json::to_string(&FilterRule::default()).unwrap()
    );
    println!(
        "json ChartDef {}",
        serde_json::to_string(&ChartDef::default()).unwrap()
    );
}
