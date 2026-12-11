use serde::Serialize;

pub use super::EditorError;
use super::js_whitespace;
use super::turn::{TurnKind, TurnTarget};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlashItem {
    pub id: &'static str,
    pub title_key: &'static str,
    pub description_key: &'static str,
    pub keywords_key: &'static str,
    pub icon: &'static str,
    pub hint: Option<&'static str>,
    pub section: SlashSection,
    pub action: SlashAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SlashSection {
    Basic,
    Media,
    Layout,
    PagesAndData,
    MathsAndDiagrams,
}

impl SlashSection {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Basic => "slash.sections.basic",
            Self::Media => "slash.sections.media",
            Self::Layout => "slash.sections.layout",
            Self::PagesAndData => "slash.sections.pagesAndData",
            Self::MathsAndDiagrams => "slash.sections.mathsAndDiagrams",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SlashAction {
    Turn {
        #[serde(serialize_with = "serialize_target")]
        target: TurnTarget,
    },
    InsertBlock {
        node: InsertNode,
        select: InsertSelect,
    },
    PickFiles {
        accept: &'static str,
        multiple: bool,
    },
    SourceDialog {
        title_key: &'static str,
        language: &'static str,
        on_save: SourceSave,
    },
    MathDialog {
        block: bool,
    },
    ToggleMark {
        mark: &'static str,
    },
    CreateChild {
        embed: bool,
    },
    LinkedViewPicker,
    InsertText {
        text: &'static str,
    },
}

// A callout requires initial page attributes; ordinary turn targets have no such payload.
fn serialize_target<S: serde::Serializer>(
    target: &TurnTarget,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    if target.kind == TurnKind::Callout {
        #[derive(Serialize)]
        struct Callout {
            kind: TurnKind,
            tone: &'static str,
        }
        Callout {
            kind: target.kind,
            tone: "note",
        }
        .serialize(serializer)
    } else {
        target.serialize(serializer)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum InsertNode {
    HorizontalRule,
    Button {
        attrs: ButtonAttrs,
    },
    HtmlEmbed {
        attrs: HtmlAttrs,
    },
    Table {
        rows: u8,
        columns: u8,
        header_row: bool,
    },
    Columns {
        columns: u8,
    },
    TableOfContents,
    CodeBlock {
        attrs: CodeAttrs,
        text: &'static str,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ButtonAttrs {
    pub json: &'static str,
    pub valid: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct HtmlAttrs {
    pub html: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CodeAttrs {
    pub language: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum InsertSelect {
    Node,
    After,
    FirstCell,
    FirstColumn,
    EndOfText,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceSave {
    ImageIfYoutubeId,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SlashHit {
    pub id: &'static str,
    pub section: Option<SlashSection>,
}

const fn turn(kind: TurnKind, level: Option<u8>) -> SlashAction {
    SlashAction::Turn {
        target: TurnTarget { kind, level },
    }
}

macro_rules! catalog {
    ($($name:ident: $id:literal, $icon:literal, $hint:expr, $section:ident, $action:expr;)*) => {
        $(pub(super) const $name: SlashItem = SlashItem {
            id: $id,
            title_key: concat!("slash.items.", $id, ".title"),
            description_key: concat!("slash.items.", $id, ".description"),
            keywords_key: concat!("slash.items.", $id, ".keywords"),
            icon: $icon,
            hint: $hint,
            section: SlashSection::$section,
            action: $action,
        };)*
        pub static ITEMS: &[SlashItem] = &[$($name),*];
    }
}

use InsertNode::{Button, CodeBlock, Columns, HorizontalRule, HtmlEmbed, Table, TableOfContents};
use SlashAction::{
    CreateChild, InsertBlock, InsertText, LinkedViewPicker, MathDialog, PickFiles, SourceDialog,
    ToggleMark,
};

catalog! {
    BUTTON: "button", "Workflow", None, PagesAndData, InsertBlock {
        node: Button { attrs: ButtonAttrs { json: r#"{"label":"Button","actions":[]}"#, valid: true } },
        select: InsertSelect::Node,
    };
    TEXT: "text", "Pilcrow", None, Basic, turn(TurnKind::Paragraph, None);
    H1: "h1", "Heading1", Some("#"), Basic, turn(TurnKind::Heading, Some(1));
    H2: "h2", "Heading2", Some("##"), Basic, turn(TurnKind::Heading, Some(2));
    H3: "h3", "Heading3", Some("###"), Basic, turn(TurnKind::Heading, Some(3));
    H4: "h4", "Heading", Some("####"), Basic, turn(TurnKind::Heading, Some(4));
    H5: "h5", "Heading", Some("#####"), Basic, turn(TurnKind::Heading, Some(5));
    H6: "h6", "Heading", Some("######"), Basic, turn(TurnKind::Heading, Some(6));
    BULLET: "bullet", "List", Some("-"), Basic, turn(TurnKind::BulletList, None);
    ORDERED: "ordered", "ListOrdered", Some("1."), Basic, turn(TurnKind::OrderedList, None);
    TASK: "task", "ListChecks", Some("[ ]"), Basic, turn(TurnKind::TaskList, None);
    CHECKLIST: "checklist", "ListTodo", None, Basic, turn(TurnKind::Checklist, None);
    QUOTE: "quote", "Quote", Some("\""), Basic, turn(TurnKind::Blockquote, None);
    CODE: "code", "CodeXml", Some("```"), Basic, turn(TurnKind::CodeBlock, None);
    DIVIDER: "divider", "Minus", Some("---"), Basic, InsertBlock { node: HorizontalRule, select: InsertSelect::After };
    CALLOUT: "callout", "Info", None, Basic, turn(TurnKind::Callout, None);
    TOGGLE: "toggle", "ChevronRight", Some(">"), Basic, turn(TurnKind::Toggle, None);
    TOGGLE_H1: "toggleH1", "ChevronRight", None, Basic, turn(TurnKind::Toggle, Some(1));
    TOGGLE_H2: "toggleH2", "ChevronRight", None, Basic, turn(TurnKind::Toggle, Some(2));
    TOGGLE_H3: "toggleH3", "ChevronRight", None, Basic, turn(TurnKind::Toggle, Some(3));
    TOGGLE_H4: "toggleH4", "ChevronRight", None, Basic, turn(TurnKind::Toggle, Some(4));
    TOGGLE_H5: "toggleH5", "ChevronRight", None, Basic, turn(TurnKind::Toggle, Some(5));
    TOGGLE_H6: "toggleH6", "ChevronRight", None, Basic, turn(TurnKind::Toggle, Some(6));
    IMAGE: "image", "Image", None, Media, PickFiles { accept: "image/*", multiple: true };
    YOUTUBE: "youtube", "Image", None, Media, SourceDialog {
        title_key: "editor.youtubeUrl", language: "markdown", on_save: SourceSave::ImageIfYoutubeId,
    };
    HTML: "htmlEmbed", "CodeXml", None, Media, InsertBlock { node: HtmlEmbed { attrs: HtmlAttrs { html: "" } }, select: InsertSelect::Node };
    FILE: "file", "Paperclip", None, Media, PickFiles { accept: "", multiple: true };
    TABLE: "table", "Table", None, Layout, InsertBlock {
        node: Table { rows: 3, columns: 3, header_row: true }, select: InsertSelect::FirstCell,
    };
    MATH: "math", "Sigma", Some("$$"), MathsAndDiagrams, MathDialog { block: true };
    INLINE_MATH: "inlineMath", "Sigma", Some("$…$"), MathsAndDiagrams, MathDialog { block: false };
    HIGHLIGHT: "highlight", "Highlighter", Some("=="), MathsAndDiagrams, ToggleMark { mark: "highlight" };
    DATABASE: "database", "Table2", None, PagesAndData, CreateChild { embed: false };
    INLINE_DATABASE: "inlineDatabase", "Table2", None, PagesAndData, CreateChild { embed: true };
    LINKED_VIEW: "linkedView", "Table2", None, PagesAndData, LinkedViewPicker;
    COLUMNS_2: "columns2", "Columns2", None, Layout, InsertBlock { node: Columns { columns: 2 }, select: InsertSelect::FirstColumn };
    COLUMNS_3: "columns3", "Columns3", None, Layout, InsertBlock { node: Columns { columns: 3 }, select: InsertSelect::FirstColumn };
    TOC: "toc", "ListTree", None, Layout, InsertBlock { node: TableOfContents, select: InsertSelect::Node };
    DIAGRAM: "diagram", "Workflow", None, MathsAndDiagrams, InsertBlock {
        node: CodeBlock { attrs: CodeAttrs { language: "mermaid" }, text: "flowchart LR\n  Idea --> Draft --> Review\n  Review -->|changes| Draft\n  Review --> Done" },
        select: InsertSelect::EndOfText,
    };
    DATE: "date", "CalendarDays", Some("@"), PagesAndData, InsertText { text: "@" };
    EMBED: "embed", "Link2", Some("![["), PagesAndData, InsertText { text: "![[" };
    LINK: "link", "Link2", Some("[["), PagesAndData, InsertText { text: "[[" };
}

macro_rules! grouped_hits {
    ($($item:ident),* $(,)?) => {
        &[$(SlashHit { id: $item.id, section: Some($item.section) }),*]
    }
}

const BLANK: &[SlashHit] = grouped_hits![
    TEXT,
    H1,
    H2,
    H3,
    H4,
    H5,
    H6,
    BULLET,
    ORDERED,
    TASK,
    CHECKLIST,
    TOGGLE,
    TOGGLE_H1,
    TOGGLE_H2,
    TOGGLE_H3,
    TOGGLE_H4,
    TOGGLE_H5,
    TOGGLE_H6,
    QUOTE,
    CALLOUT,
    DIVIDER,
    CODE,
    IMAGE,
    YOUTUBE,
    HTML,
    FILE,
    COLUMNS_2,
    COLUMNS_3,
    TABLE,
    TOC,
    LINK,
    EMBED,
    DATE,
    DATABASE,
    INLINE_DATABASE,
    LINKED_VIEW,
    BUTTON,
    MATH,
    INLINE_MATH,
    DIAGRAM,
    HIGHLIGHT,
];

pub fn slash_items() -> &'static [SlashItem] {
    ITEMS
}

pub fn slash_search(
    query: &str,
    titles: &[&str],
    keywords: &[&str],
) -> Result<Vec<SlashHit>, EditorError> {
    if titles.len() != ITEMS.len() || keywords.len() != ITEMS.len() {
        return Err(EditorError(format!(
            "slashSearch: titles has {} entries and keywords has {}; expected {}",
            titles.len(),
            keywords.len(),
            ITEMS.len(),
        )));
    }
    let query = crate::search::fold_text(query.trim_matches(js_whitespace));
    if query.is_empty() {
        return Ok(BLANK.to_vec());
    }

    // A token never crosses the separating space, so the two folded fields can be searched separately.
    let tokens: Vec<_> = query
        .split(js_whitespace)
        .filter(|token| !token.is_empty())
        .collect();
    let mut matches = Vec::new();
    for ((item, title), keywords) in ITEMS.iter().zip(titles).zip(keywords) {
        let title = crate::search::fold_text(title);
        let tier = if title.starts_with(&query) {
            0
        } else if title.contains(&query) {
            1
        } else {
            let mut missing = tokens
                .iter()
                .copied()
                .filter(|token| !title.contains(token))
                .peekable();
            if missing.peek().is_some() {
                let keywords = crate::search::fold_text(keywords);
                if !missing.all(|token| keywords.contains(token)) {
                    continue;
                }
            }
            2
        };
        matches.push((
            tier,
            SlashHit {
                id: item.id,
                section: None,
            },
        ));
    }
    matches.sort_by_key(|(tier, _)| *tier);
    Ok(matches.into_iter().map(|(_, hit)| hit).collect())
}

#[cfg(test)]
mod tests;
