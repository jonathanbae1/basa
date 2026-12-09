//! `basa import notion` on the zip of `spec/fixtures/vaults/notion-db` and on its unpacked
//! folder, through the real binary: both write the same files, the Korean name included, and an
//! import never writes into a vault that already has files.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/fixtures/vaults/notion-db")
}

fn temp(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("basa-import-zip-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn import(source: &Path, target: &Path, extra: &[&str]) -> (i32, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_basa"))
        .args(["import", "notion"])
        .arg(source)
        .arg("--vault")
        .arg(target)
        .args(extra)
        .output()
        .expect("run the basa binary");
    let reply = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("stdout is not one JSON document ({e}): {:?}", out.stdout));
    (out.status.code().unwrap(), reply)
}

fn files(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn visit(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(root, &path, out);
            } else {
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .replace('\\', "/");
                out.push((rel, std::fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    visit(root, root, &mut out);
    out.sort();
    out
}

/// Page ids and option ids are random; the rest of a file must match.
fn mask_ids(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec())
        .unwrap()
        .lines()
        .map(|line| match line.split_once(": ") {
            Some((key, _)) if key.trim_start_matches([' ', '-']) == "id" => format!("{key}: ID"),
            Some((key, _)) if matches!(key.trim(), "groupBy" | "dateProp") => format!("{key}: ID"),
            _ => line.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn zip_and_folder_import_to_the_same_vault() {
    let base = temp("same");
    let (code, zip) = import(&fixture().join("input.zip"), &base.join("zip"), &[]);
    assert_eq!(code, 0, "{zip}");
    let (code, dir) = import(&fixture().join("input"), &base.join("dir"), &[]);
    assert_eq!(code, 0, "{dir}");
    for reply in [&zip, &dir] {
        assert_eq!(
            (
                reply["pages"].as_u64(),
                reply["databases"].as_u64(),
                reply["rows"].as_u64(),
                reply["attachments"].as_u64()
            ),
            (Some(3), Some(1), Some(5), Some(2)),
            "{reply}"
        );
    }
    let from_zip = files(&base.join("zip"));
    let from_dir = files(&base.join("dir"));
    let names = |f: &[(String, Vec<u8>)]| f.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    assert_eq!(names(&from_zip), names(&from_dir));
    assert!(names(&from_zip).contains(&"Projects/Tracker/Row 1/하위 문서.md".to_string()));
    for ((name, a), (_, b)) in from_zip.iter().zip(&from_dir) {
        if name.ends_with(".md") {
            assert_eq!(mask_ids(a), mask_ids(b), "{name}");
        } else {
            assert_eq!(a, b, "{name}");
        }
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_dry_run_writes_nothing_and_a_used_target_is_refused() {
    let base = temp("refuse");
    let target = base.join("vault");
    let (code, reply) = import(
        &fixture().join("input.zip"),
        &target,
        &["--dry-run", "true"],
    );
    assert_eq!(
        (code, reply["dry_run"].as_bool()),
        (0, Some(true)),
        "{reply}"
    );
    assert!(!target.exists(), "a dry run creates nothing");
    let (code, _) = import(&fixture().join("input.zip"), &target, &[]);
    assert_eq!(code, 0);
    let (code, reply) = import(&fixture().join("input.zip"), &target, &[]);
    assert_eq!(code, 4, "{reply}");
    assert_eq!(reply["detail"]["reason"], "target_not_empty");
    let (code, reply) = import(&fixture().join("README.md"), &base.join("other"), &[]);
    assert_eq!(code, 2, "{reply}");
    assert_eq!(reply["detail"]["reason"], "not_an_export");
    let _ = std::fs::remove_dir_all(&base);
}
