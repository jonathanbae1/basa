use serde::Serialize;

use super::slash::{self, SlashAction, SlashItem};

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TurnKind {
    Paragraph,
    Heading,
    BulletList,
    OrderedList,
    /// A to-do list: its items are tracked in Tasks and can have a due date.
    TaskList,
    /// A checklist: boxes to tick that Tasks never lists.
    Checklist,
    Blockquote,
    CodeBlock,
    Toggle,
    Callout,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TurnTarget {
    pub kind: TurnKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnEntry {
    pub slash_id: &'static str,
    pub title_key: &'static str,
    pub target: TurnTarget,
    pub icon: &'static str,
}

const fn entry(item: &SlashItem, icon: Option<&'static str>) -> TurnEntry {
    let SlashAction::Turn { target } = item.action else {
        panic!("turn entry needs a slash turn action");
    };
    TurnEntry {
        slash_id: item.id,
        title_key: item.title_key,
        target,
        icon: match icon {
            Some(icon) => icon,
            None => item.icon,
        },
    }
}

static TARGETS: &[TurnEntry] = &[
    entry(&slash::TEXT, None),
    entry(&slash::H1, None),
    entry(&slash::H2, None),
    entry(&slash::H3, None),
    entry(&slash::H4, Some("Heading4")),
    entry(&slash::H5, Some("Heading5")),
    entry(&slash::H6, Some("Heading6")),
    entry(&slash::BULLET, None),
    entry(&slash::ORDERED, None),
    entry(&slash::TASK, None),
    entry(&slash::CHECKLIST, None),
    entry(&slash::TOGGLE, None),
    entry(&slash::TOGGLE_H1, None),
    entry(&slash::TOGGLE_H2, None),
    entry(&slash::TOGGLE_H3, None),
    entry(&slash::TOGGLE_H4, None),
    entry(&slash::TOGGLE_H5, None),
    entry(&slash::TOGGLE_H6, None),
    entry(&slash::QUOTE, None),
    entry(&slash::CODE, None),
];

pub fn turn_targets() -> &'static [TurnEntry] {
    TARGETS
}

pub fn is_turn_target(kind: &str, level: Option<i64>) -> Option<TurnTarget> {
    let kind = match kind {
        "paragraph" => TurnKind::Paragraph,
        "heading" => TurnKind::Heading,
        "bulletList" => TurnKind::BulletList,
        "orderedList" => TurnKind::OrderedList,
        "taskList" => TurnKind::TaskList,
        "checklist" => TurnKind::Checklist,
        "blockquote" => TurnKind::Blockquote,
        "codeBlock" => TurnKind::CodeBlock,
        "toggle" => TurnKind::Toggle,
        _ => return None,
    };
    let level = if kind == TurnKind::Heading {
        Some(level.filter(|level| (1..=6).contains(level))? as u8)
    } else {
        None
    };
    Some(TurnTarget { kind, level })
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BlockKind {
    pub kind: String,
    pub level: Option<u8>,
}

/// What the block at `node_type` is, for the format bar and the "Turn into" check mark. `parent_list_type` is the
/// node name of the list an item sits in, or `checklist` for a `taskList` that is a checklist.
pub fn block_kind(
    node_type: &str,
    parent_list_type: Option<&str>,
    level: Option<i64>,
) -> BlockKind {
    let (kind, level) = match node_type {
        "heading" => (node_type, level),
        "details" => ("toggle", level),
        "listItem" | "taskItem" => (parent_list_type.unwrap_or(node_type), None),
        _ => (node_type, None),
    };
    BlockKind {
        kind: kind.to_owned(),
        level: level.and_then(|level| u8::try_from(level).ok()),
    }
}

#[cfg(test)]
mod tests;
