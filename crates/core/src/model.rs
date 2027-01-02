//! The data model of a workspace: the block tree of a page, the page metadata, the database
//! definition and its parts, and the limits and tables the rest of the crate reads.
//!
//! Everything here is serialized with `serde` for the web view, the FFI, the CLI and the hub, so
//! the field order and the spelling of the JSON keys are part of the interface.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// UTF-16 units of a page title.
pub const MAX_TITLE_LENGTH: usize = 500;
/// Characters (Unicode scalar values) of an icon.
pub const MAX_ICON_LENGTH: usize = 16;
pub const MAX_DOC_DEPTH: usize = 64;
pub const MAX_DOC_NODES: usize = 200_000;
/// Depth of the page tree, used by the layout and the tree modules.
pub const MAX_TREE_DEPTH: usize = 256;
pub const UNTITLED: &str = "Untitled";

pub type PageId = String;

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_empty_str(value: &str) -> bool {
    value.is_empty()
}

/// One node of a page's block tree. The JSON key of `kind` is `type`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocNode {
    /// The editor schema name; it is not restricted to the built-in node types.
    #[serde(rename = "type")]
    pub kind: String,
    /// Node-specific attributes in editor key order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attrs: Option<Map<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<Vec<DocNode>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marks: Option<Vec<DocMark>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

impl DocNode {
    fn bare(kind: String) -> Self {
        let (attrs, content, marks, text) = (None, None, None, None);
        DocNode {
            kind,
            attrs,
            content,
            marks,
            text,
        }
    }

    pub fn new(kind: impl Into<String>) -> Self {
        Self::bare(kind.into())
    }

    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: Some(text.into()),
            ..Self::bare("text".to_string())
        }
    }

    pub fn with_content(self, content: Vec<DocNode>) -> Self {
        Self {
            content: Some(content),
            ..self
        }
    }

    pub fn with_attrs(self, attrs: Map<String, Value>) -> Self {
        Self {
            attrs: Some(attrs),
            ..self
        }
    }

    pub fn children(&self) -> &[DocNode] {
        self.content.as_deref().unwrap_or_default()
    }

    pub fn attr(&self, key: &str) -> Option<&Value> {
        self.attrs.as_ref()?.get(key)
    }
}

/// Formatting or an annotation attached to inline content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocMark {
    /// Mark name as recognized by the editor, such as `link` or `bold`.
    #[serde(rename = "type")]
    pub kind: String,
    /// Mark-specific metadata, for example a link destination.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attrs: Option<Map<String, Value>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PageKind {
    Page,
    Journal,
    Templates,
    Database,
    Canvas,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PropType {
    #[default]
    Text,
    Number,
    Select,
    MultiSelect,
    Date,
    Checkbox,
    Url,
    Relation,
    Formula,
    Created,
    Edited,
    Rollup,
    Button,
    /// A short identifier Basa assigns to each row, such as `BUG-12`.
    Id,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelationDef {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    /// The corresponding property on the related database, if this is its reverse relation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reverse_of: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct RollupDef {
    /// The relation through which the rollup reads its input rows.
    pub relation: String,
    pub property: String,
    pub function: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ChartY {
    /// The aggregation applied on the vertical axis.
    pub function: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub property: Option<String>,
}

/// How a chart plays when it is drawn: the length of the build in milliseconds (0 to 5000, 600 when
/// absent, 0 turns it off) and whether it has a button that builds the chart point by point.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartAnimate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<u32>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub play: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartDef {
    pub kind: String,
    pub x: String,
    pub y: ChartY,
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub sort: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hide_empty: bool,
    /// A second property to group by: one series per group, the rows of a heatmap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// How the days of a date `x` are grouped: `day`, `week`, `month` (when absent) or `year`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_group: Option<String>,
    /// The number property that sizes the points of a bubble chart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub stacked: bool,
    /// The colour ramp: `green`, `blue`, `purple`, `orange` or `red`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animate: Option<ChartAnimate>,
}

/// A named choice stored in a select or multi-select property definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SelectOption {
    /// Stable identifier; the displayed name can change independently.
    pub id: String,
    pub name: String,
    pub color: String,
}

/// A column definition. Its options are always present in JSON, even when empty.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PropDef {
    pub id: String,
    pub name: String,
    /// Controls how values in this column are read, written, and displayed.
    #[serde(rename = "type")]
    pub kind: PropType,
    /// Choices used by select and multi-select columns.
    #[serde(default)]
    pub options: Vec<SelectOption>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date_format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relation: Option<RelationDef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rollup: Option<RollupDef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number_format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub button: Option<Value>,
    /// What an `id` property writes before the number of each row, if anything.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
}

impl PropDef {
    pub fn is_reverse_relation(&self) -> bool {
        let reverse_of = self
            .relation
            .as_ref()
            .and_then(|relation| relation.reverse_of.as_ref());
        matches!(self.kind, PropType::Relation) && reverse_of.is_some()
    }

    pub fn is_computed(&self) -> bool {
        let derived = [
            PropType::Formula,
            PropType::Created,
            PropType::Edited,
            PropType::Rollup,
            PropType::Button,
        ];
        self.is_reverse_relation() || derived.contains(&self.kind)
    }

    /// Whether no person or agent sets this column's value: it is computed, or Basa assigns it.
    pub fn is_read_only(&self) -> bool {
        self.kind == PropType::Id || self.is_computed()
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FilterRule {
    pub id: String,
    pub prop: String,
    /// Operator applied to the row's value for `prop`.
    pub op: String,
    #[serde(default)]
    pub value: PropValue,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relative: Option<String>,
}

/// One sort key in a database view's comparison order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SortRule {
    /// The property ID the sort compares, independent of its display name.
    pub prop: String,
    pub dir: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewDef {
    pub id: String,
    /// User-visible label, separate from the stable view identifier.
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    /// Predicates evaluated before grouping and sorting the rows.
    #[serde(default)]
    pub filters: Vec<FilterRule>,
    /// Tie breakers, in priority order.
    #[serde(default)]
    pub sorts: Vec<SortRule>,
    pub group_by: Option<String>,
    pub date_prop: Option<String>,
    /// Property IDs hidden from the view.
    #[serde(default)]
    pub hidden: Vec<String>,
    /// Per-column widths, keyed by property ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub widths: Option<BTreeMap<String, f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub properties: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub wrap: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub page_icons: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frozen: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_order: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub group_hidden: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calcs: Option<BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chart: Option<ChartDef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_prop: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sub_items: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sub_group_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseDef {
    pub properties: Vec<PropDef>,
    pub views: Vec<ViewDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_template: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_items: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependencies: Option<String>,
}

/// The value of one property on one page. Untagged: read by trying the variants in this order.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PropValue {
    #[default]
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageMeta {
    pub id: PageId,
    #[serde(rename = "parentId")]
    pub parent_id: Option<PageId>,
    /// The stored title, before applying `display_title()`'s display fallback.
    pub title: String,
    pub icon: Option<String>,
    pub kind: PageKind,
    /// Numeric page order used by clients that do not have an order key.
    pub order: f64,
    #[serde(rename = "createdAt")]
    pub created_at: f64,
    #[serde(rename = "updatedAt")]
    pub updated_at: f64,
    #[serde(rename = "trashedAt")]
    pub trashed_at: Option<f64>,
    #[serde(rename = "archivedAt")]
    pub archived_at: Option<f64>,
    #[serde(rename = "hideTasks")]
    pub hide_tasks: bool,
    pub favorite: bool,
    #[serde(rename = "dailyDate")]
    pub daily_date: Option<String>,
    #[serde(rename = "lastOpenedAt")]
    pub last_opened_at: Option<f64>,
    pub tags: Vec<String>,
    /// Values on a database row, keyed by property ID rather than by column name.
    pub properties: BTreeMap<String, PropValue>,
    /// Unmanaged frontmatter; unlike row properties, it retains its original key order.
    pub extra: Map<String, Value>,
    pub database: Option<DatabaseDef>,
    /// Validated source for a page's cover image.
    pub cover: Option<String>,
    pub encrypted: bool,
    pub path: String,
    #[serde(rename = "orderKey", skip_serializing_if = "Option::is_none")]
    pub order_key: Option<String>,
    #[serde(rename = "favoriteKey", skip_serializing_if = "Option::is_none")]
    pub favorite_key: Option<String>,
    #[serde(rename = "idStored")]
    pub id_stored: bool,
}

impl PageMeta {
    pub fn new(id: PageId, parent_id: Option<PageId>, path: String) -> Self {
        PageMeta {
            path,
            id,
            parent_id,
            kind: PageKind::Page,
            title: String::new(),
            order: 0.0,
            created_at: 0.0,
            updated_at: 0.0,
            hide_tasks: false,
            favorite: false,
            encrypted: false,
            id_stored: false,
            tags: Vec::new(),
            properties: BTreeMap::new(),
            extra: Map::new(),
            icon: None,
            cover: None,
            database: None,
            daily_date: None,
            trashed_at: None,
            archived_at: None,
            last_opened_at: None,
            order_key: None,
            favorite_key: None,
        }
    }

    /// The title with surrounding white space removed, or [`UNTITLED`] when nothing is left.
    pub fn display_title(&self) -> &str {
        match self.title.trim() {
            "" => UNTITLED,
            trimmed => trimmed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct WorkspaceState {
    pub pages: BTreeMap<PageId, PageMeta>,
    pub docs: BTreeMap<PageId, DocNode>,
}

pub const KNOWN_NODE_TYPES: &[&str] = &[
    "doc",
    "paragraph",
    "text",
    "heading",
    // Text blocks and their enclosing lists.
    "bulletList",
    "orderedList",
    "listItem",
    "taskList",
    "taskItem",
    "blockquote",
    // Standalone text and line boundaries.
    "codeBlock",
    "horizontalRule",
    "hardBreak",
    // Tables and their structural children.
    "table",
    "tableRow",
    "tableHeader",
    "tableCell",
    // References and attachments.
    "pageLink",
    "image",
    "fileAttachment",
    // Containers and the fixed children of a details block.
    "callout",
    "details",
    "detailsSummary",
    "detailsContent",
    // Math, raw blocks, and column layout.
    "inlineMath",
    "blockMath",
    "rawBlock",
    "columns",
    "column",
    // Generated navigation and inline references.
    "tableOfContents",
    "dateMention",
    "htmlInline",
    "footnoteRef",
    // Figure and other embedded content.
    "figure",
    "figcaption",
    "htmlEmbed",
    "button",
];

pub const KNOWN_MARK_TYPES: &[&str] = &[
    "bold",
    "italic",
    "underline",
    "strike",
    "code",
    "link",
    "highlight",
    "textColor",
];

/// The nine palette names; `database.rs` and `tags.rs` index this table.
pub const COLORS: &[&str] = &[
    "gray", "brown", "orange", "yellow", "green", "blue", "purple", "pink", "red",
];
