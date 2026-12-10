#![allow(dead_code)]
use basa_vault::session::{OpenOptions, Vault};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT: AtomicU64 = AtomicU64::new(0);
pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/fixtures/vaults")
        .join(name)
}
pub fn expected(name: &str, file: &str) -> Value {
    serde_json::from_slice(&fs::read(fixture(name).join("expected").join(file)).unwrap()).unwrap()
}
pub fn copy(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let dest = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &dest);
        } else {
            fs::copy(entry.path(), dest).unwrap();
        }
    }
}
pub struct Temp {
    pub base: PathBuf,
    pub root: PathBuf,
}
impl Temp {
    pub fn new(name: &str) -> Self {
        let base = std::env::temp_dir().join(format!(
            "basa-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let root = base.join("vault");
        fs::create_dir_all(&root).unwrap();
        if !name.is_empty() {
            copy(&fixture(name).join("input"), &root);
        }
        Self { base, root }
    }
    pub fn open(&self) -> Vault {
        Vault::open(
            &self.root,
            OpenOptions {
                state_root: Some(self.base.join("state")),
            },
        )
        .expect("opening fixture vault")
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}
pub fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn visit(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                visit(root, &p, out);
            } else {
                out.insert(
                    basa_vault::paths::to_relative(root, &p).unwrap(),
                    fs::read(&p).unwrap(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    visit(root, root, &mut out);
    out
}
pub fn hashes(root: &Path) -> Value {
    use sha2::{Digest, Sha256};
    let map: BTreeMap<_, _> = files(root)
        .into_iter()
        .map(|(p, b)| (p, basa_core::ops::hex(&Sha256::digest(b))))
        .collect();
    serde_json::to_value(map).unwrap()
}
pub fn path_for<'a>(state: &'a basa_core::model::WorkspaceState, id: &str) -> &'a str {
    &state.pages.get(id).expect("page id exists").path
}
