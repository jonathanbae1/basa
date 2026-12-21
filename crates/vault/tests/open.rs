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
/// A refresh reuses the bytes of a file it read earlier only while the file is unchanged, and a file rewritten with
/// the same size and the old modification time (a restoring sync tool) still reaches the index.
#[cfg(unix)]
#[test]
fn refresh_sees_an_external_rewrite_after_its_bytes_were_reused() {
    use std::time::Duration;
    let temp = support::Temp::new("");
    let path = temp.root.join("Note.md");
    std::fs::write(&path, "# Alpha\n\nfirst words\n").unwrap();
    let mut vault = temp.open();
    // Reuse starts once the file's times are older than the scan that read it.
    std::thread::sleep(Duration::from_millis(2_300));
    vault.refresh(&[], &[]);
    let (changed, removed) = vault.refresh(&[], &[]);
    assert!(changed.is_empty() && removed.is_empty());
    let before = vault.scanned_revision("Note.md").cloned().unwrap();
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    std::fs::write(&path, "# Alpha\n\nFIRST WORDS\n").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    let (changed, _) = vault.refresh(&[], &[]);
    assert_eq!(changed.len(), 1);
    let after = vault.scanned_revision("Note.md").unwrap();
    assert_ne!(*after, before);
    assert_eq!(
        *after,
        basa_core::ops::revision_of(&std::fs::read(&path).unwrap())
    );
}
