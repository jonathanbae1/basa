use std::process::Command;

#[test]
fn layout_tree_exposes_layout_attributes() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/fixtures/vaults/m4b-layout");
    let output = Command::new(env!("CARGO_BIN_EXE_basa"))
        .args(["page", "read", "Layout.md", "--format", "tree", "--vault"])
        .arg(root)
        .output()
        .expect("run page read");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let blocks = value["doc"]["content"].as_array().unwrap();
    let columns = blocks.iter().find(|n| n["type"] == "columns").unwrap();
    assert_eq!(columns["content"][0]["attrs"]["width"], 2);
    assert_eq!(columns["content"][1]["attrs"]["width"], 1);
    let figure = blocks.iter().find(|n| n["type"] == "figure").unwrap();
    assert_eq!(figure["attrs"]["align"], "left");
    let table = blocks.iter().find(|n| n["type"] == "table").unwrap();
    assert_eq!(table["attrs"]["widths"], serde_json::json!([120, 200, 80]));
    // `editor/src/app/editor/layout.roundtrip.test.ts` loads this tree from the fixture file
    let expected: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../spec/fixtures/m4b-layout-tree/expected.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        value["doc"], expected["tree"],
        "spec/fixtures/m4b-layout-tree/expected.json is out of date"
    );
}
