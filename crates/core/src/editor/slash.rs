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
    Visual,
}

impl SlashSection {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Basic => "slash.sections.basic",
            Self::Media => "slash.sections.media",
            Self::Layout => "slash.sections.layout",
            Self::PagesAndData => "slash.sections.pagesAndData",
            Self::MathsAndDiagrams => "slash.sections.mathsAndDiagrams",
            Self::Visual => "slash.sections.visual",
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
    Callout {
        attrs: CalloutAttrs,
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
pub struct CalloutAttrs {
    pub kind: &'static str,
    pub meta: &'static str,
    pub title: &'static str,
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
    Bookmark,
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

use InsertNode::{
    Button, Callout, CodeBlock, Columns, HorizontalRule, HtmlEmbed, Table, TableOfContents,
};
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
    CHART: "chart", "ChartColumn", None, Visual, InsertBlock {
        node: CodeBlock { attrs: CodeAttrs { language: "chart" }, text: "title: Hours this week\ntype: bar\nunit: h\ndata:\n  - {label: Mon, value: 3}\n  - {label: Tue, value: 5}\n  - {label: Wed, value: 4}\n  - {label: Thu, value: 6}\n  - {label: Fri, value: 2}" },
        select: InsertSelect::After,
    };
    STATS: "stats", "Activity", None, Visual, InsertBlock {
        node: CodeBlock { attrs: CodeAttrs { language: "stats" }, text: "title: This week\nitems:\n  - {label: Tasks done, value: 18, delta: 4, good: up}\n  - {label: Focus time, value: 12.5, unit: h, delta: -1.5, good: up}\n  - {label: Open bugs, value: 3, delta: -2, good: down}" },
        select: InsertSelect::After,
    };
    TIMELINE: "timeline", "ListOrdered", None, Visual, InsertBlock {
        node: CodeBlock { attrs: CodeAttrs { language: "timeline" }, text: "title: Launch\nitems:\n  - {date: 2026-12-01, label: Draft, state: done}\n  - {date: 2026-12-10, label: Review, state: at risk}\n  - {date: 2026-12-20, label: Ship, state: planned}" },
        select: InsertSelect::After,
    };
    COMPARE: "compare", "Scale", None, Visual, InsertBlock {
        node: CodeBlock { attrs: CodeAttrs { language: "compare" }, text: "title: Chart library\noptions:\n  - name: ECharts\n    summary: Every kind but the cloud\n    pros: [Complete, Maintained]\n    cons: [Large bundle]\n    facts: {Licence: Apache-2.0, Size: 330 KiB}\n  - name: Hand-drawn SVG\n    summary: No dependency\n    pros: [Small]\n    cons: [Every kind written by hand]\n    facts: {Licence: MIT, Size: 12 KiB}\npick: ECharts\nwhy: Every chart type with SVG output" },
        select: InsertSelect::After,
    };
    STATUS: "status", "CircleDot", None, Visual, InsertBlock {
        node: Callout {
            attrs: CalloutAttrs { kind: "status", meta: "state:on track|owner:Me|due:2026-12-31", title: "Project" },
            text: "Next step: Write the brief",
        },
        select: InsertSelect::After,
    };
    BOOKMARK: "bookmark", "Bookmark", None, Visual, SourceDialog {
        title_key: "editor.bookmarkUrl", language: "markdown", on_save: SourceSave::Bookmark,
    };
    CHART_COLUMN: "chartColumn", "ChartColumn", None, Visual, InsertBlock {
        node: CodeBlock { attrs: CodeAttrs { language: "chart" }, text: "title: Tickets by team\ntype: column\ndata:\n  - {label: Support, value: 34}\n  - {label: Sales, value: 21}\n  - {label: Ops, value: 12}" },
        select: InsertSelect::After,
    };
    CHART_LINE: "chartLine", "ChartLine", None, Visual, InsertBlock {
        node: CodeBlock { attrs: CodeAttrs { language: "chart" }, text: "title: Weekly active users\ntype: line\ndata:\n  - {label: W1, value: 120}\n  - {label: W2, value: 138}\n  - {label: W3, value: 151}\n  - {label: W4, value: 164}" },
        select: InsertSelect::After,
    };
    CHART_AREA: "chartArea", "ChartArea", None, Visual, InsertBlock {
        node: CodeBlock { attrs: CodeAttrs { language: "chart" }, text: "title: Storage used\ntype: area\nunit: GB\ndata:\n  - {label: Jul, value: 12}\n  - {label: Aug, value: 18}\n  - {label: Sep, value: 23}" },
        select: InsertSelect::After,
    };
    CHART_PIE: "chartPie", "ChartPie", None, Visual, InsertBlock {
        node: CodeBlock { attrs: CodeAttrs { language: "chart" }, text: "title: Time spent\ntype: pie\ndata:\n  - {label: Design, value: 12}\n  - {label: Build, value: 20}\n  - {label: Review, value: 8}" },
        select: InsertSelect::After,
    };
    CHART_DONUT: "chartDonut", "ChartPie", None, Visual, InsertBlock {
        node: CodeBlock { attrs: CodeAttrs { language: "chart" }, text: "title: Budget by area\ntype: donut\nunit: k\ndata:\n  - {label: Product, value: 40}\n  - {label: Design, value: 25}\n  - {label: Ops, value: 35}" },
        select: InsertSelect::After,
    };
    CHART_RADAR: "chartRadar", "ChartRadar", None, Visual, InsertBlock {
        node: CodeBlock { attrs: CodeAttrs { language: "chart" }, text: "title: Team skills\ntype: radar\ndata:\n  - {label: Design, value: 4}\n  - {label: Build, value: 5}\n  - {label: Test, value: 3}\n  - {label: Docs, value: 4}\n  - {label: Ops, value: 2}" },
        select: InsertSelect::After,
    };
    CHART_POLAR: "chartPolar", "Radar", None, Visual, InsertBlock {
        node: CodeBlock { attrs: CodeAttrs { language: "chart" }, text: "title: Commits by day\ntype: polar\ndata:\n  - {label: Mon, value: 7}\n  - {label: Tue, value: 4}\n  - {label: Wed, value: 9}\n  - {label: Thu, value: 6}\n  - {label: Fri, value: 3}" },
        select: InsertSelect::After,
    };
    CHART_SCATTER: "chartScatter", "ChartScatter", None, Visual, InsertBlock {
        node: CodeBlock { attrs: CodeAttrs { language: "chart" }, text: "title: Sleep and focus\ntype: scatter\ndata:\n  - {x: 6, y: 62, label: Mon}\n  - {x: 7, y: 71, label: Tue}\n  - {x: 8, y: 78, label: Wed}\n  - {x: 7.5, y: 74, label: Thu}" },
        select: InsertSelect::After,
    };
    CHART_BUBBLE: "chartBubble", "ChartNetwork", None, Visual, InsertBlock {
        node: CodeBlock { attrs: CodeAttrs { language: "chart" }, text: "title: Projects by size\ntype: bubble\ndata:\n  - {x: 12, y: 4, size: 30, label: Notes}\n  - {x: 8, y: 7, size: 18, label: Charts}\n  - {x: 5, y: 3, size: 9, label: Search}" },
        select: InsertSelect::After,
    };
    CHART_HEATMAP: "chartHeatmap", "Grid3x3", None, Visual, InsertBlock {
        node: CodeBlock { attrs: CodeAttrs { language: "chart" }, text: "title: Focus by slot\ntype: heatmap\ndata:\n  - {x: Mon, y: Morning, value: 3}\n  - {x: Mon, y: Afternoon, value: 2}\n  - {x: Tue, y: Morning, value: 4}\n  - {x: Tue, y: Afternoon, value: 1}\n  - {x: Wed, y: Morning, value: 2}\n  - {x: Wed, y: Afternoon, value: 3}" },
        select: InsertSelect::After,
    };
    CHART_CALENDAR: "chartCalendar", "CalendarRange", None, Visual, InsertBlock {
        node: CodeBlock { attrs: CodeAttrs { language: "chart" }, text: "title: Writing streak\ntype: calendar\nscheme: green\ndata:\n  - {date: 2026-12-07, value: 2}\n  - {date: 2026-12-08, value: 1}\n  - {date: 2026-12-09, value: 3}\n  - {date: 2026-12-10, value: 1}\n  - {date: 2026-12-11, value: 2}\n  - {date: 2026-12-12, value: 1}\n  - {date: 2026-12-13, value: 0}\n  - {date: 2026-12-14, value: 3}\n  - {date: 2026-12-15, value: 1}\n  - {date: 2026-12-16, value: 2}" },
        select: InsertSelect::After,
    };
    CHART_CLOUD: "chartCloud", "Cloud", None, Visual, InsertBlock {
        node: CodeBlock { attrs: CodeAttrs { language: "chart" }, text: "title: Topics\ntype: cloud\ndata:\n  - {label: Notes, value: 14}\n  - {label: Charts, value: 11}\n  - {label: Slash, value: 9}\n  - {label: Markdown, value: 8}\n  - {label: Editor, value: 7}\n  - {label: Tables, value: 6}\n  - {label: Search, value: 5}\n  - {label: Sync, value: 4}" },
        select: InsertSelect::After,
    };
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
    CHART,
    STATS,
    TIMELINE,
    COMPARE,
    STATUS,
    BOOKMARK,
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
