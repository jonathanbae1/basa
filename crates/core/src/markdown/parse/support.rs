use super::{at, attrs};
use crate::{markdown::js_space, model::DocNode};
use serde_json::json;

pub fn callout_tone(kind: &str) -> &'static str {
    match kind.to_ascii_lowercase().as_str() {
        "tip" | "hint" | "important" | "success" | "check" | "done" => "tip",
        "question" | "help" | "faq" | "warning" | "caution" | "attention" => "warning",
        "failure" | "fail" | "missing" | "danger" | "error" | "bug" => "danger",
        _ => "note",
    }
}

pub(super) fn hard_break(tag: &str) -> bool {
    ["<br>", "<br/>", "<br />"]
        .iter()
        .any(|form| form.eq_ignore_ascii_case(tag))
}

pub(super) fn empty_paragraph() -> DocNode {
    DocNode::new("paragraph").with_content(Vec::new())
}

pub(super) fn nonempty_body(mut nodes: Vec<DocNode>) -> Vec<DocNode> {
    if nodes.is_empty() {
        nodes.push(empty_paragraph());
    }
    nodes
}

pub(super) fn item(mut children: Vec<DocNode>) -> DocNode {
    if children
        .first()
        .is_none_or(|child| child.kind != "paragraph")
    {
        children.insert(0, empty_paragraph());
    }
    DocNode::new("listItem").with_content(children)
}

fn task(item: &mut DocNode) {
    let Some(texts) = item
        .content
        .as_mut()
        .and_then(|c| c.first_mut())
        .filter(|n| n.kind == "paragraph")
        .and_then(|n| n.content.as_mut())
    else {
        return;
    };
    let Some(text) = texts
        .first_mut()
        .filter(|t| t.kind == "text" && t.marks.as_ref().is_none_or(Vec::is_empty))
        .and_then(|n| n.text.as_mut())
    else {
        return;
    };
    let Some((state, tail)) = text.strip_prefix('[').and_then(|s| s.split_once(']')) else {
        return;
    };
    if !tail.is_empty() && !tail.starts_with(js_space) {
        return;
    }
    let (checked, custom) = match state {
        "" | " " | "\u{a0}" => (false, None),
        "x" | "X" => (true, None),
        s => {
            let mut chars = s.chars();
            let Some(state) = chars.next() else {
                return;
            };
            if chars.next().is_some()
                || js_space(state)
                || state.is_numeric()
                || matches!(state, '[' | ']' | '^')
            {
                return;
            }
            (false, Some(state.to_string()))
        }
    };
    let start = text.len() - tail.trim_start_matches(js_space).len();
    text.drain(..start);
    if text.is_empty() {
        texts.remove(0);
    }
    item.kind = "taskItem".into();
    at(item, "checked", json!(checked));
    if let Some(state) = custom {
        at(item, "state", json!(state));
    }
}

/// Splits list items into runs of ordinary and task items. `checklist` marks the task runs of a `+` list (FORMAT
/// TASK-7); ordinary items of that list stay ordinary bullets.
pub(super) fn list_runs(
    items: impl IntoIterator<Item = DocNode>,
    ordered: Option<u64>,
    task_html: bool,
    checklist: bool,
) -> Vec<DocNode> {
    if let Some(start) = ordered {
        return vec![
            attrs("orderedList", json!({"start":start})).with_content(items.into_iter().collect()),
        ];
    }
    let mut result: Vec<DocNode> = Vec::new();
    for mut item in items {
        if item.kind == "listItem" && !task_html {
            task(&mut item);
        }
        let kind = if item.kind == "taskItem" {
            "taskList"
        } else {
            "bulletList"
        };
        if let Some(last) = result.last_mut()
            && last.kind == kind
        {
            last.content.as_mut().unwrap().push(item);
        } else {
            let mut list = DocNode::new(kind).with_content(vec![item]);
            if kind == "taskList" && checklist {
                at(&mut list, "checklist", json!(true));
            }
            result.push(list);
        }
    }
    result
}
