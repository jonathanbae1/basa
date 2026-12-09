//! Each of the 8 lossy probe cases, edited inside, keeps its feature in all four byte variants, edited two ways:
//!
//! * (a) **as supplied Markdown**: the block's Markdown from `page read --format blocks`, one
//!   word changed, sent as a `replace` operation (AGENT-API 3.5: written as supplied);
//! * (b) **as a model edit**: the case's source is parsed with the core mapping, one text node
//!   (or, where the text sits in an attribute such as an image's `alt`, that attribute) is
//!   changed, the changed block is serialized, and the result is written back with a `replace`.
//!   A serializer that drops the feature fails here.
//!
//! Gap in spec/AGENT-API.md: `read_page` returns each block's Markdown and no block tree, and
//! `edit_page` accepts Markdown and no tree, so the CLI has no "tree input" option. (b) therefore
//! takes the tree from `basa_core::markdown::{parse, serialize}` (the same mapping the
//! doors use) and writes through the real CLI.

mod support;

use basa_core::markdown::{Limits, NoNamer, NoResolver, parse, serialize};
use basa_core::model::DocNode;
use serde_json::Value;
use support::probes::{self, Case, Probe, REPLACEMENT};

/// What must be in the edited span afterwards, by case name (the `feature` of the index).
fn feature_holds(name: &str, region: &str) -> Result<(), String> {
    let need = |parts: &[&str]| -> Result<(), String> {
        for p in parts {
            if !region.contains(p) {
                return Err(format!("{p:?} is missing"));
            }
        }
        Ok(())
    };
    match name {
        "aligned padded table" => {
            let dashes = |s: &str| !s.is_empty() && s.chars().all(|c| c == '-');
            let aligned = region.lines().any(|line| {
                let cells: Vec<&str> = line
                    .split('|')
                    .map(str::trim)
                    .filter(|c| !c.is_empty())
                    .collect();
                cells
                    .iter()
                    .any(|c| c.strip_prefix(':').is_some_and(dashes))
                    && cells
                        .iter()
                        .any(|c| c.strip_suffix(':').is_some_and(dashes))
            });
            if aligned {
                Ok(())
            } else {
                Err(
                    "the left (:---) and right (---:) alignment markers are not both in the table"
                        .into(),
                )
            }
        }
        "inline html kbd/sub" => need(&["<kbd>Cmd</kbd>", "<sub>2</sub>"]),
        "video tag" => need(&["<video", "src=\"EDITED\"", "controls", "width=\"480\""]),
        "reference link" => need(&["[EDITED][d]", "[d]: https://example.com \"Docs\""]),
        "footnote" => need(&["EDITED[^1]", "[^1]: source"]),
        "custom task status" => need(&["[/] EDITED", "[x] done", "[ ] todo"]),
        "image with title" => need(&["![EDITED](img.png \"caption\")"]),
        "link with title" => need(&["[EDITED](https://x.com \"t\")"]),
        other => Err(format!("no feature check for case {other:?}")),
    }
}

/// First node of `node` (pre-order) whose `text` contains `find`; changes it once.
fn edit_text(node: &mut DocNode, find: &str, replace: &str) -> bool {
    if let Some(text) = node.text.as_mut()
        && text.contains(find)
    {
        *text = text.replacen(find, replace, 1);
        return true;
    }
    node.content
        .iter_mut()
        .flatten()
        .any(|child| edit_text(child, find, replace))
}

/// The same for the first string attribute that contains `find`.
fn edit_attr(node: &mut DocNode, find: &str, replace: &str) -> bool {
    if let Some(attrs) = node.attrs.as_mut() {
        for value in attrs.values_mut() {
            if let Value::String(s) = value
                && s.contains(find)
            {
                *s = s.replacen(find, replace, 1);
                return true;
            }
        }
    }
    node.content
        .iter_mut()
        .flatten()
        .any(|child| edit_attr(child, find, replace))
}

/// The Markdown for the changed block from a model edit of the case's source.
fn model_edit(probe: &Probe, case: &Case) -> Result<String, String> {
    let source = probe.case_text(case);
    let limits = Limits {
        max_input_bytes: 4_000_000,
    };
    let doc = parse(&source, &NoResolver, limits)
        .map_err(|r| format!("parse of the case source failed: {r:?}"))?;
    let mut top: Vec<DocNode> = doc.content.clone().unwrap_or_default();
    let changed = top
        .iter_mut()
        .position(|node| edit_text(node, &case.find, &case.replace))
        .or_else(|| {
            top.iter_mut()
                .position(|node| edit_attr(node, &case.find, &case.replace))
        })
        .ok_or_else(|| {
            format!(
                "no text node or attribute of the parsed tree holds {:?}",
                case.find
            )
        })?;
    let one = DocNode::new("doc").with_content(vec![top[changed].clone()]);
    Ok(serialize(&one, &NoNamer)
        .trim_end_matches(['\n', '\r'])
        .to_string())
}

#[derive(Clone, Copy)]
enum Mode {
    Supplied,
    Model,
}

fn check_case(probe: &Probe, case: &Case, mode: Mode) -> Result<(), String> {
    let what = |msg: String| {
        format!(
            "[{}] case {} ({}): {msg}",
            probe.variant, case.id, case.name
        )
    };
    let tag = match mode {
        Mode::Supplied => "a",
        Mode::Model => "b",
    };
    let (v, cli) = probe.vault(&format!("lossy-{tag}-{}-{}", probe.variant, case.id));
    let (blocks, base) = probes::read_blocks_checked(&cli, &probe.bytes).map_err(&what)?;
    let block = probes::block_for(&blocks, case)?;
    let markdown = match mode {
        Mode::Supplied => block.markdown.replacen(&case.find, &case.replace, 1),
        Mode::Model => model_edit(probe, case).map_err(&what)?,
    };
    let reply = probes::replace_block(&cli, &base, block, &markdown);
    if reply.outcome() != Some("applied") {
        return Err(what(format!(
            "the edit was not applied: {}",
            reply.describe()
        )));
    }
    let old = &probe.bytes;
    let new = v.read_bytes(probes::PAGE);
    let (start, end) = block.range;
    let suffix = old.len() - end;
    if new.len() < start + suffix
        || new[..start] != old[..start]
        || new[new.len() - suffix..] != old[end..]
    {
        return Err(what(format!(
            "bytes outside the block's span [{start}, {end}) changed"
        )));
    }
    let region = String::from_utf8_lossy(&new[start..new.len() - suffix]).replace("\r\n", "\n");
    if !region.contains(REPLACEMENT) {
        return Err(what(format!("the edit is not in the span: {region:?}")));
    }
    feature_holds(&case.name, &region).map_err(|e| {
        what(format!(
            "feature lost ({e}); expected: {}\n    sent: {markdown:?}\n    span now: {region:?}",
            case.feature.as_deref().unwrap_or("")
        ))
    })
}

fn run(variant: &str, mode: Mode) {
    let probe = probes::load(variant);
    let lossy: Vec<&Case> = probe.cases.iter().filter(|c| c.lossy).collect();
    assert_eq!(lossy.len(), 8, "the probe index marks 8 lossy cases");
    let failures: Vec<String> = lossy
        .iter()
        .filter_map(|case| check_case(&probe, case, mode).err())
        .collect();
    assert!(
        failures.is_empty(),
        "{} of 8 lossy cases lost their feature ({variant}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn lossy_features_survive_supplied_markdown_lf() {
    run("lf", Mode::Supplied);
}

#[test]
fn lossy_features_survive_supplied_markdown_crlf() {
    run("crlf", Mode::Supplied);
}

#[test]
fn lossy_features_survive_supplied_markdown_bom() {
    run("bom", Mode::Supplied);
}

#[test]
fn lossy_features_survive_supplied_markdown_no_final_newline() {
    run("noeol", Mode::Supplied);
}

#[test]
fn lossy_features_survive_a_model_edit_lf() {
    run("lf", Mode::Model);
}

#[test]
fn lossy_features_survive_a_model_edit_crlf() {
    run("crlf", Mode::Model);
}

#[test]
fn lossy_features_survive_a_model_edit_bom() {
    run("bom", Mode::Model);
}

#[test]
fn lossy_features_survive_a_model_edit_no_final_newline() {
    run("noeol", Mode::Model);
}
