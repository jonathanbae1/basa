//! The Markdown mapping: paste (`markdownToDoc`), copy (`docToMarkdown`), wiki links and callout
//! icons. Page and link lookups read the index mirror unless the caller passed its own callback.

use super::{Args, Failure, Func, Res};
use crate::mirror::{self, Lookups};
use basa_core::envelope::LIMITS;
use basa_core::markdown::parse::rules::parse_wiki_link;
use basa_core::markdown::serialize::callout_icon;
use basa_core::markdown::{parse, serialize};
use basa_core::model::DocNode;
use basa_core::report::Report;
use serde::Deserialize;
use serde_json::{Value, json};

pub const TABLE: &[(&str, Func)] = &[
    ("markdownToDoc", markdown_to_doc),
    ("docToMarkdown", doc_to_markdown),
    ("parseWikiLink", wiki_link),
    ("calloutIcon", callout_icon_of),
];

/// Input over the limit is refused with the core's finding, never cut.
fn refused(report: Report) -> Failure {
    let message = match &report {
        Report::InputTooLarge { limit, actual, .. } => {
            format!("Markdown input of {actual} bytes is over the limit of {limit} bytes")
        }
        other => format!("{other:?}"),
    };
    Failure {
        message,
        report: serde_json::to_value(&report).ok(),
    }
}

/// `[source, {keepUnresolved?, host?: [names of the callbacks the caller passed]}]`.
fn markdown_to_doc(args: &Args) -> Res<Value> {
    let source = args.str(0)?;
    let options = args.get(1);
    let doc = mirror::with(|mirror| parse(source, &Lookups::new(mirror, options), LIMITS))
        .map_err(refused)?;
    serde_json::to_value(&doc).map_err(|e| e.to_string().into())
}

/// `[doc, {host?: [names of the callbacks the caller passed]}]`.
fn doc_to_markdown(args: &Args) -> Res<Value> {
    let doc = DocNode::deserialize(args.get(0)).map_err(|e| format!("invalid document: {e}"))?;
    let options = args.get(1);
    let text = mirror::with(|mirror| serialize(&doc, &Lookups::new(mirror, options)));
    Ok(json!(text))
}

fn wiki_link(args: &Args) -> Res<Value> {
    let embed = args.get(1).as_bool().unwrap_or(false);
    let link = parse_wiki_link(args.str(0)?, embed);
    Ok(json!({
        "target": link.target,
        "anchor": link.anchor,
        "alias": link.alias,
        "embed": link.embed,
    }))
}

fn callout_icon_of(args: &Args) -> Res<Value> {
    Ok(json!(callout_icon(args.str(0)?)))
}
