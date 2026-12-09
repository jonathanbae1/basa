mod support;
use basa_vault::session::{OpenOptions, Vault, VaultError};
use serde_json::json;
#[test]
fn open_fixture_page_trees() {
    for name in ["obsidian-small", "older-layout"] {
        let temp = support::Temp::new(name);
        let vault = temp.open();
        let state = &vault.index().state;
        let expected = support::expected(name, "pages.json");
        let mut actual: Vec<_> = state
            .pages
            .values()
            .map(|p| {
                let parent = p
                    .parent_id
                    .as_deref()
                    .map(|id| support::path_for(state, id));
                let mut value = json!({"path":p.path,"title":p.title,"parent":parent});
                if name == "older-layout" {
                    value["id"] = json!(p.id);
                } else {
                    value["kind"] = serde_json::to_value(p.kind).unwrap();
                }
                value
            })
            .collect();
        actual.sort_by_key(|v| v["path"].as_str().unwrap().to_owned());
        assert_eq!(json!(actual), expected, "{name} page tree differs");
    }
}
#[test]
fn open_file_path_is_not_directory() {
    let temp = support::Temp::new("older-layout");
    let p = temp.root.join("Alpha.md");
    assert!(
        matches!(
            Vault::open(
                &p,
                OpenOptions {
                    state_root: Some(temp.base.join("state"))
                }
            ),
            Err(VaultError::NotADirectory(_))
        ),
        "file path must return NotADirectory"
    );
}
