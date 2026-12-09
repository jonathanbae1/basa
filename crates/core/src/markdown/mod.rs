//! Maps Markdown bodies to the shared document model and applies edits to their source bytes.

pub mod parse;
pub mod serialize;
pub mod writeback;

use crate::{
    model::{DocNode, PageId},
    report::Report,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRef {
    pub file_id: String,
    pub name: String,
    pub image: bool,
}

pub trait Resolver {
    fn resolve_page(&self, _target: &str) -> Option<PageId> {
        None
    }
    fn resolve_link(&self, _href: &str) -> Option<PageId> {
        None
    }
    fn resolve_file(&self, _href: &str) -> Option<FileRef> {
        None
    }
    fn keep_unresolved(&self) -> bool {
        true
    }
}

pub struct NoResolver;
impl Resolver for NoResolver {}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_input_bytes: usize,
}

pub trait Namer {
    fn title_of(&self, _id: &str) -> Option<String> {
        None
    }
    fn link_target(&self, _id: &str) -> Option<String> {
        None
    }
    fn file_path(&self, _file_id: &str) -> Option<String> {
        None
    }
}

pub struct NoNamer;
impl Namer for NoNamer {}

pub fn parse(source: &str, resolver: &dyn Resolver, limits: Limits) -> Result<DocNode, Report> {
    parse::markdown_to_doc(source, resolver, limits)
}

pub fn serialize(doc: &DocNode, namer: &dyn Namer) -> String {
    serialize::doc_to_markdown(doc, namer)
}

fn js_space(c: char) -> bool {
    matches!(c, '\t'..='\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn trailing_id(kind: &str) -> bool {
    matches!(kind, "paragraph" | "heading" | "image" | "fileAttachment")
}

const PALETTE: [(&str, &str, &str); 9] = [
    ("gray", "787774", "f1f1ef"),
    ("brown", "9f6b53", "f4eeee"),
    ("orange", "d9730d", "fbecdd"),
    ("yellow", "cb912f", "fbf3db"),
    ("green", "448361", "edf3ec"),
    ("blue", "337ea9", "e7f3f8"),
    ("purple", "9065b0", "f6f3f9"),
    ("pink", "c14c8a", "faf1f5"),
    ("red", "d44c47", "fdebec"),
];
