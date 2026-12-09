use serde_json::{Map, Value};

use crate::report::Report;

use super::report::finding;

#[derive(Debug, Default)]
pub struct NotionMeta {
    pub databases: Vec<MetaDatabase>,
    pub page_order: Vec<String>,
}

#[derive(Debug)]
pub struct MetaDatabase {
    pub file: String,
    pub block: Value,
    pub collection: Value,
    pub views: Vec<Value>,
    pub rows: Vec<MetaRow>,
    pub templates: Vec<MetaTemplate>,
    pub default_template: Option<String>,
}

#[derive(Debug)]
pub struct MetaRow {
    pub hex: String,
    pub properties: Map<String, Value>,
    pub created: Option<f64>,
    pub edited: Option<f64>,
    pub icon: Option<String>,
}

#[derive(Debug)]
pub struct MetaTemplate {
    pub hex: String,
    pub block: Value,
    pub blocks: Map<String, Value>,
}

pub(super) fn hex_id(input: &str) -> Option<String> {
    let output: String = input
        .chars()
        .filter(|&c| c != '-')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    (output.len() == 32 && output.bytes().all(|b| b.is_ascii_hexdigit())).then_some(output)
}

pub(super) fn id(value: &Value) -> Option<String> {
    hex_id(value.as_str()?)
}

pub(super) fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

pub(super) fn text(value: &Value) -> String {
    if let Some(s) = value.as_str() {
        return s.into();
    }
    array(value)
        .iter()
        .filter_map(|part| part[0].as_str())
        .collect()
}

impl NotionMeta {
    pub fn from_files(files: &[(String, Vec<u8>)]) -> (Self, Vec<Report>) {
        let mut parsed = Self::default();
        let mut findings = Vec::new();
        for (file, bytes) in files {
            match MetaDatabase::read(file, bytes) {
                Ok(db) => parsed.databases.push(db),
                Err(cause) => findings.push(finding(
                    "meta_file_skipped",
                    format!("metadata file {file} was not read: {cause}"),
                )),
            }
        }
        (parsed, findings)
    }

    pub fn position(&self, hex: &str) -> Option<usize> {
        self.page_order.iter().position(|id| id == hex)
    }
}

impl MetaDatabase {
    fn read(file: &str, bytes: &[u8]) -> Result<Self, String> {
        let mut raw: Value = serde_json::from_slice(bytes).map_err(|e| format!("not JSON: {e}"))?;
        if raw["format"] != "basa-notion-capture/1" {
            return Err("not a capture file (format is not basa-notion-capture/1)".into());
        }
        if !raw["block"].is_object() {
            return Err("no block".into());
        }
        if !raw["collection"].is_object() {
            return Err("no collection".into());
        }
        if id(&raw["block"]["id"]).is_none() || id(&raw["collection"]["id"]).is_none() {
            return Err("the block or the collection has no id".into());
        }
        let Value::Array(views) = raw["views"].take() else {
            return Err("no views".into());
        };
        let Value::Array(rows) = raw["rows"].take() else {
            return Err("no rows".into());
        };
        let rows = rows
            .into_iter()
            .map(|mut row| {
                let hex = id(&row["id"]).ok_or("a row has no id")?;
                let created = row["created_time"].as_f64();
                let edited = row["last_edited_time"].as_f64();
                let icon = row["icon"].as_str().map(str::to_owned);
                let properties = match row["properties"].take() {
                    Value::Object(data) => data,
                    _ => Map::new(),
                };
                Ok::<_, &str>(MetaRow {
                    hex,
                    properties,
                    created,
                    edited,
                    icon,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let templates = match raw["templates"].take() {
            Value::Null => Vec::new(),
            Value::Array(items) => items
                .into_iter()
                .map(|mut item| {
                    let hex = id(&item["id"])
                        .filter(|_| item["block"].is_object())
                        .ok_or("a template has no id or no block")?;
                    let block = item["block"].take();
                    let blocks = match item["blocks"].take() {
                        Value::Object(blocks) => blocks,
                        _ => Map::new(),
                    };
                    Ok::<_, &str>(MetaTemplate { hex, block, blocks })
                })
                .collect::<Result<Vec<_>, _>>()?,
            _ => return Err("templates is not a list".into()),
        };
        Ok(Self {
            file: file.into(),
            block: raw["block"].take(),
            collection: raw["collection"].take(),
            views,
            rows,
            templates,
            default_template: id(&raw["defaultTemplate"]),
        })
    }

    pub fn name(&self) -> String {
        text(&self.collection["name"])
    }
    pub fn description(&self) -> String {
        text(&self.collection["description"])
    }
    pub fn is_inline(&self) -> bool {
        self.block["type"] == "collection_view"
    }
    pub fn block_hex(&self) -> String {
        id(&self.block["id"]).unwrap_or_default()
    }
    pub fn collection_hex(&self) -> String {
        id(&self.collection["id"]).unwrap_or_default()
    }
    pub fn row_order(&self, view: Option<&Value>) -> Vec<String> {
        let mut order = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        if let Some(view) = view {
            for hex in array(&view["page_sort"]).iter().filter_map(id) {
                if self.rows.iter().any(|r| r.hex == hex) && seen.insert(hex.clone()) {
                    order.push(hex);
                }
            }
        }
        order.extend(
            self.rows
                .iter()
                .filter(|r| seen.insert(r.hex.clone()))
                .map(|r| r.hex.clone()),
        );
        order
    }
    pub fn listed_template_hexes(&self) -> Vec<String> {
        array(&self.collection["template_pages"])
            .iter()
            .filter_map(id)
            .collect()
    }
}
