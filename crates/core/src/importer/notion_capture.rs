use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::{
    report::Report,
    vault_paths::{basename, join_path, safe_file_name, strip_extension},
};

use super::{
    blocks::{self, Draft},
    notion_md::has_icon,
    notion_meta::{MetaDatabase, NotionMeta, array, hex_id, id},
    plan::Entry,
    report::finding,
};

#[derive(Debug)]
pub struct CapturedFile {
    pub block: String,
    pub url: String,
    pub path: Option<String>,
}

#[derive(Debug)]
pub struct PagesCapture {
    pub blocks: Map<String, Value>,
    pub roots: Vec<String>,
    pub files: Vec<CapturedFile>,
    pub unreadable: Vec<String>,
}

pub fn read_pages(bytes: &[u8]) -> Result<PagesCapture, String> {
    let mut value: Value = serde_json::from_slice(bytes).map_err(|e| format!("not JSON: {e}"))?;
    if value["format"] != "basa-notion-pages/1" {
        return Err("not a workspace capture (format is not basa-notion-pages/1)".into());
    }
    let Value::Object(blocks) = value["blocks"].take() else {
        return Err("no blocks".into());
    };
    let roots = value["roots"]
        .as_array()
        .ok_or("no roots")?
        .iter()
        .filter_map(id)
        .collect();
    let blocks = blocks
        .into_iter()
        .map(|(key, b)| (hex_id(&key).unwrap_or_default(), b))
        .collect();
    let unreadable = array(&value["unreadable"]).iter().filter_map(id).collect();
    let files = array(&value["files"])
        .iter()
        .map(|file| CapturedFile {
            block: id(&file["block"]).unwrap_or_default(),
            url: file["url"].as_str().unwrap_or_default().into(),
            path: file["path"].as_str().map(str::to_owned),
        })
        .collect();
    Ok(PagesCapture {
        blocks,
        roots,
        files,
        unreadable,
    })
}

struct Outline<'a> {
    blocks: &'a Map<String, Value>,
    db: BTreeMap<String, &'a MetaDatabase>,
    pages: BTreeMap<String, (String, String)>,
    order: Vec<String>,
    visited: BTreeSet<String>,
    uncaptured_db: usize,
}

impl Outline<'_> {
    fn visit(&mut self, key: &str, dest: &str) {
        let Some(b) = self.blocks.get(key) else {
            return;
        };
        if b["alive"] == false || !self.visited.insert(key.into()) {
            return;
        }
        let kind = b["type"].as_str().unwrap_or_default();
        if matches!(kind, "collection_view" | "collection_view_page") {
            let Some(db) = self.db.get(key) else {
                self.uncaptured_db += 1;
                return;
            };
            let label = db.name();
            let folder = join_path(&[dest, &format!("{} {key}", safe_file_name(&label, 120))]);
            self.pages
                .insert(key.into(), (format!("{folder}.csv"), label));
            self.order.push(key.into());
            for row in &db.rows {
                self.visit(&row.hex, &folder);
            }
        } else if kind == "page" {
            let label = blocks::title(b);
            let folder = join_path(&[dest, &format!("{} {key}", safe_file_name(&label, 120))]);
            self.pages
                .insert(key.into(), (format!("{folder}.md"), label));
            self.order.push(key.into());
            for child in blocks::children(b) {
                self.visit(&child, &folder);
            }
        } else {
            for child in blocks::children(b) {
                self.visit(&child, dest);
            }
        }
    }

    fn owner(&self, child: &str) -> Option<&str> {
        let mut active = BTreeSet::new();
        let mut block = self.blocks.get(child)?;
        loop {
            if block["parent_table"] != "block" {
                return None;
            }
            let parent = id(&block["parent_id"])?;
            if let Some((dest, _)) = self.pages.get(&parent) {
                return Some(dest);
            }
            block = self.blocks.get(&parent)?;
            if !active.insert(parent) {
                return None;
            }
        }
    }
}

pub fn entries_from_capture(
    pages: &PagesCapture,
    meta: &NotionMeta,
    file: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> (Vec<Entry>, Vec<Report>) {
    let mut outline = Outline {
        blocks: &pages.blocks,
        db: meta
            .databases
            .iter()
            .map(|db| (db.block_hex(), db))
            .collect(),
        pages: BTreeMap::new(),
        order: Vec::new(),
        visited: BTreeSet::new(),
        uncaptured_db: 0,
    };
    for root in &pages.roots {
        outline.visit(root, "");
    }
    let mut reports = Vec::new();
    let missing = outline.uncaptured_db;
    if missing != 0 {
        reports.push(finding(
            "database_not_captured",
            format!("{missing} database(s) of the workspace have no capture file: not imported"),
        ));
    }
    let unreached = pages
        .blocks
        .iter()
        .filter(|(id, b)| {
            b["type"] == "page" && b["alive"] != false && !outline.visited.contains(*id)
        })
        .count();
    if unreached != 0 {
        reports.push(finding("page_not_reached", format!("{unreached} page(s) of the capture are not below a sidebar page (for example in a database without a capture): not imported")));
    }
    if !pages.unreadable.is_empty() {
        reports.push(finding("not_captured", format!("{} page(s) or block(s) Notion would not return to the capture are not imported: {}", pages.unreadable.len(), pages.unreadable.join(", "))));
    }
    let mut entries = Vec::new();
    let mut attachments = BTreeMap::new();
    let mut missing_files = 0;
    for captured in &pages.files {
        if let Some(path) = &captured.path
            && let Some(owner) = outline.owner(&captured.block)
            && let Some(data) = file(path)
        {
            let dest = join_path(&[strip_extension(owner), basename(path)]);
            attachments.insert(captured.block.clone(), dest.clone());
            entries.push(Entry { path: dest, data });
        } else {
            missing_files += 1;
        }
    }
    if missing_files != 0 {
        reports.push(finding("file_not_fetched", format!("{missing_files} stored file(s) were not fetched by the capture: their blocks keep Notion's address")));
    }
    let mut unsupported = BTreeMap::new();
    for key in &outline.order {
        let (path, label) = &outline.pages[key];
        let data = if path.ends_with(".csv") {
            b"Name\n".to_vec()
        } else {
            let block = &pages.blocks[key];
            let mut draft = Draft::new(&pages.blocks, &outline.pages, &attachments, path);
            let body = draft.body(block);
            for (kind, count) in draft.unsupported {
                *unsupported.entry(kind).or_insert(0) += count;
            }
            let icon = block["format"]["page_icon"]
                .as_str()
                .or_else(|| block["icon"].as_str())
                .filter(|s| has_icon(s));
            let prefix = icon.map_or_else(String::new, |icon| {
                format!("---\nicon: {}\n---\n", Value::String(icon.into()))
            });
            format!(
                "{prefix}# {}\n\n{body}\n",
                crate::markdown::serialize::escape_text(label)
            )
            .into_bytes()
        };
        entries.push(Entry {
            path: path.clone(),
            data,
        });
    }
    for (kind, count) in unsupported {
        reports.push(finding(
            "block_not_converted",
            format!("{count} block(s) of type {kind} have no Basa form: their text is kept"),
        ));
    }
    (entries, reports)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn captured_asset_is_owned_by_ancestry_and_rewritten_relative_to_page() {
        let root = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let photo = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let make = |parent| {
            json!({"format":"basa-notion-pages/1","roots":[root],"blocks":{
            (root):{"type":"page","properties":{"title":[["Home"]]},"content":[photo]},
            (photo):{"type":"image","parent_table":"block","parent_id":parent,"properties":{"source":[["https://where.test/p.png"]]}}
         },"files":[{"block":photo,"path":"Pic é.png","url":"https://where.test/p.png"}]}).to_string()
        };
        let meta = NotionMeta::default();
        let pages = read_pages(make(root).as_bytes()).unwrap();
        let (entries, reports) = entries_from_capture(&pages, &meta, &|p| {
            (p == "Pic é.png").then(|| b"asset".to_vec())
        });
        assert!(reports.is_empty());
        assert_eq!(entries[0].data, b"asset");
        assert!(String::from_utf8_lossy(&entries[1].data).contains("/Pic%20%C3%A9.png)"));
        let pages = read_pages(make("").as_bytes()).unwrap();
        let (entries, reports) = entries_from_capture(&pages, &meta, &|_| panic!("no owner"));
        assert!(String::from_utf8_lossy(&entries[0].data).contains("https://where.test/p.png"));
        assert!(matches!(&reports[..], [Report::Other { code, .. }] if code == "file_not_fetched"));
    }
}
