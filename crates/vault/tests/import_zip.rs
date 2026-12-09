//! Reading an export from a zip: names are decoded as `decode_zip_name` says, and the files are
//! the files of the unpacked folder (`spec/fixtures/vaults/notion-db`).

use basa_vault::import_apply::{ExportError, entries_from_dir, entries_from_zip};
use std::path::Path;

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// A stored zip archive of `(raw name, flags, data)`; a name ending in `/` is a folder entry.
fn zip_of(files: &[(&[u8], u16, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, flags, data) in files {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        let header = |out: &mut Vec<u8>, signature: u32, central: bool| {
            out.extend(signature.to_le_bytes());
            if central {
                out.extend(20u16.to_le_bytes()); // made by
            }
            out.extend(20u16.to_le_bytes()); // needed
            out.extend(flags.to_le_bytes());
            out.extend(0u16.to_le_bytes()); // stored
            out.extend(0u16.to_le_bytes()); // time
            out.extend(0x21u16.to_le_bytes()); // date
            out.extend(crc.to_le_bytes());
            out.extend(size.to_le_bytes());
            out.extend(size.to_le_bytes());
            out.extend((name.len() as u16).to_le_bytes());
            out.extend(0u16.to_le_bytes()); // extra
        };
        header(&mut out, 0x0403_4b50, false);
        out.extend(*name);
        out.extend(*data);
        header(&mut central, 0x0201_4b50, true);
        central.extend(0u16.to_le_bytes()); // comment
        central.extend(0u16.to_le_bytes()); // disk
        central.extend(0u16.to_le_bytes()); // internal attributes
        central.extend(0u32.to_le_bytes()); // external attributes
        central.extend(offset.to_le_bytes());
        central.extend(*name);
    }
    let start = out.len() as u32;
    out.extend(&central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((central.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

#[test]
fn names_are_utf8_when_valid_with_or_without_the_flag_and_cp437_otherwise() {
    let zip = zip_of(&[
        ("하위 문서.md".as_bytes(), 0, b"unflagged"),
        ("플래그.md".as_bytes(), 0x800, b"flagged"),
        (b"caf\x82.md", 0, b"cp437"),
        (b"Folder/", 0, b""),
        (b"Folder/plain.md", 0, b"plain"),
    ]);
    let export = entries_from_zip(&zip).unwrap();
    let got: Vec<(&str, &[u8])> = export
        .entries
        .iter()
        .map(|e| (e.path.as_str(), e.data.as_slice()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("하위 문서.md", &b"unflagged"[..]),
            ("플래그.md", &b"flagged"[..]),
            ("café.md", &b"cp437"[..]),
            ("Folder/plain.md", &b"plain"[..]),
        ]
    );
    assert!(export.skipped.is_empty(), "{:?}", export.skipped);
}

#[test]
fn bytes_that_are_not_a_zip_are_an_error() {
    assert!(matches!(
        entries_from_zip(b"not a zip at all"),
        Err(ExportError::NotAZip(_))
    ));
}

#[test]
fn the_fixture_zip_holds_the_files_of_the_fixture_folder() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/fixtures/vaults/notion-db");
    let mut from_zip =
        entries_from_zip(&std::fs::read(fixture.join("input.zip")).unwrap()).unwrap();
    let mut from_dir = entries_from_dir(&fixture.join("input")).unwrap();
    from_zip.entries.sort_by(|a, b| a.path.cmp(&b.path));
    from_dir.entries.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(from_zip.entries, from_dir.entries);
    assert!(
        from_zip
            .entries
            .iter()
            .any(|e| e.path.contains("하위 문서"))
    );
    assert!(from_zip.skipped.is_empty() && from_dir.skipped.is_empty());
}

#[test]
fn a_file_is_not_a_folder() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    assert!(matches!(
        entries_from_dir(&file),
        Err(ExportError::NotADirectory(_))
    ));
}
