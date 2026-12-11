use serde::{Deserialize, Serialize};

use super::{js_whitespace, slash, turn::turn_targets};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockFacts {
    pub node_type: String,
    pub level: Option<u8>,
    pub text: String,
    pub tone: Option<String>,
    pub icon: Option<String>,
    pub title: Option<String>,
    pub align: Option<String>,
    pub file_id: Option<String>,
    /// A `taskList` that is a checklist rather than a to-do list.
    #[serde(default)]
    pub checklist: bool,
    pub edited_known: bool,
    pub counts: Counts,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Counts {
    pub words: u32,
    pub characters: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Label {
    pub key: &'static str,
    pub params: Option<LabelParams>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct LabelParams {
    pub colour: Option<&'static str>,
}

const fn label(key: &'static str) -> Label {
    Label { key, params: None }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum MenuNode {
    Action {
        id: String,
        label: Label,
        icon: Option<&'static str>,
        shortcut: Option<&'static str>,
        danger: bool,
        disabled: Option<bool>,
        checked: Option<bool>,
    },
    Submenu {
        id: String,
        label: Label,
        icon: Option<&'static str>,
        submenu: Vec<MenuNode>,
    },
    #[serde(serialize_with = "separator")]
    Separator,
    Heading {
        label: Label,
    },
    Footer {
        edited: bool,
        counts: Counts,
    },
}

fn separator<S: serde::Serializer>(serializer: S) -> Result<S::Ok, S::Error> {
    #[derive(Serialize)]
    struct Separator {
        separator: bool,
    }
    Separator { separator: true }.serialize(serializer)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuSurface {
    pub label: Label,
    pub search: Option<Label>,
    pub no_results: Option<Label>,
    pub placement: &'static str,
}

const BLOCK_SURFACE: MenuSurface = MenuSurface {
    label: label("editor.blockOptions"),
    search: Some(label("editor.searchActions")),
    no_results: Some(label("editor.noResults")),
    placement: "bottom-start",
};

#[derive(Default)]
struct ActionStyle {
    icon: Option<&'static str>,
    shortcut: Option<&'static str>,
    danger: bool,
    disabled: Option<bool>,
    checked: Option<bool>,
}

fn action(id: impl Into<String>, label: Label, style: ActionStyle) -> MenuNode {
    MenuNode::Action {
        id: id.into(),
        label,
        icon: style.icon,
        shortcut: style.shortcut,
        danger: style.danger,
        disabled: style.disabled,
        checked: style.checked,
    }
}

fn simple(id: &'static str, key: &'static str, icon: Option<&'static str>) -> MenuNode {
    action(
        id,
        label(key),
        ActionStyle {
            icon,
            ..ActionStyle::default()
        },
    )
}

fn checked(
    id: impl Into<String>,
    key: &'static str,
    icon: Option<&'static str>,
    is_checked: bool,
) -> MenuNode {
    action(
        id,
        label(key),
        ActionStyle {
            icon,
            checked: Some(is_checked),
            ..ActionStyle::default()
        },
    )
}

fn heading(key: &'static str) -> MenuNode {
    MenuNode::Heading { label: label(key) }
}

fn current_item(facts: &BlockFacts) -> Option<&'static slash::SlashItem> {
    use slash::{
        BULLET, CALLOUT, CHECKLIST, CODE, DIVIDER, FILE, H1, H2, H3, H4, H5, H6, IMAGE, MATH,
        ORDERED, QUOTE, TABLE, TASK, TEXT, TOC, TOGGLE, TOGGLE_H1, TOGGLE_H2, TOGGLE_H3, TOGGLE_H4,
        TOGGLE_H5, TOGGLE_H6,
    };
    let level_index = || {
        facts
            .level
            .and_then(|n| (1..=6).contains(&n).then(|| usize::from(n - 1)))
    };
    match facts.node_type.as_str() {
        "paragraph" => Some(&TEXT),
        "heading" => level_index().map(|i| &[H1, H2, H3, H4, H5, H6][i]),
        "details" if facts.level.is_none() => Some(&TOGGLE),
        "details" => level_index().map(|i| {
            &[
                TOGGLE_H1, TOGGLE_H2, TOGGLE_H3, TOGGLE_H4, TOGGLE_H5, TOGGLE_H6,
            ][i]
        }),
        "bulletList" => Some(&BULLET),
        "orderedList" => Some(&ORDERED),
        "taskList" => Some(if facts.checklist { &CHECKLIST } else { &TASK }),
        "blockquote" => Some(&QUOTE),
        "codeBlock" => Some(&CODE),
        "horizontalRule" => Some(&DIVIDER),
        "callout" => Some(&CALLOUT),
        "image" | "figure" => Some(&IMAGE),
        "table" => Some(&TABLE),
        "blockMath" => Some(&MATH),
        "fileAttachment" => Some(&FILE),
        "tableOfContents" => Some(&TOC),
        _ => None,
    }
}

fn turn_menu(current: Option<&slash::SlashItem>) -> MenuNode {
    MenuNode::Submenu {
        id: "turnInto".into(),
        label: label("editor.turnInto"),
        icon: Some("Repeat"),
        submenu: turn_targets()
            .iter()
            .map(|entry| {
                checked(
                    format!("turnInto:{}", entry.slash_id),
                    entry.title_key,
                    Some(entry.icon),
                    current.is_some_and(|item| item.id == entry.slash_id),
                )
            })
            .collect(),
    }
}

fn colour_menu() -> MenuNode {
    const COLOURS: &[(&str, &str)] = &[
        ("gray", "colors.gray"),
        ("brown", "colors.brown"),
        ("orange", "colors.orange"),
        ("yellow", "colors.yellow"),
        ("green", "colors.green"),
        ("blue", "colors.blue"),
        ("purple", "colors.purple"),
        ("pink", "colors.pink"),
        ("red", "colors.red"),
    ];
    let mut submenu = Vec::with_capacity(5 + COLOURS.len() * 2);
    for (section, heading_key, reset_id, reset_key, key) in [
        (
            "text",
            "editor.textColour",
            "colour:text:default",
            "editor.defaultTextColor",
            "editor.colourText",
        ),
        (
            "highlight",
            "editor.highlight",
            "colour:highlight:none",
            "editor.noHighlight",
            "editor.colourHighlight",
        ),
    ] {
        if !submenu.is_empty() {
            submenu.push(MenuNode::Separator);
        }
        submenu.extend([heading(heading_key), simple(reset_id, reset_key, None)]);
        submenu.extend(COLOURS.iter().map(|(colour, colour_key)| {
            action(
                format!("colour:{section}:{colour}"),
                Label {
                    key,
                    params: Some(LabelParams {
                        colour: Some(colour_key),
                    }),
                },
                ActionStyle::default(),
            )
        }));
    }
    MenuNode::Submenu {
        id: "colour".into(),
        label: label("editor.colour"),
        icon: Some("Palette"),
        submenu,
    }
}

fn image_entries(out: &mut Vec<MenuNode>, facts: &BlockFacts) {
    let image_key = slash::IMAGE.title_key;
    if facts.node_type == "image" && facts.file_id.is_some() {
        out.extend([
            heading(image_key),
            simple("image:copy", "editor.copyImage", Some("Image")),
            simple("image:save", "editor.saveACopy", Some("Download")),
            MenuNode::Separator,
        ]);
    }
    out.push(heading(image_key));
    for (align, id, key) in [
        ("left", "image:align:left", "editor.alignLeft"),
        ("center", "image:align:center", "editor.alignCenter"),
        ("right", "image:align:right", "editor.alignRight"),
    ] {
        out.push(checked(
            id,
            key,
            None,
            facts.node_type == "figure" && facts.align.as_deref() == Some(align),
        ));
    }
    out.extend([
        simple("image:addCaption", "editor.addCaption", None),
        MenuNode::Separator,
    ]);
}

fn callout_entries(out: &mut Vec<MenuNode>, facts: &BlockFacts) {
    out.push(heading(slash::CALLOUT.title_key));
    for (tone, id, key) in [
        ("note", "callout:tone:note", "editor.note"),
        ("tip", "callout:tone:tip", "editor.tip"),
        ("warning", "callout:tone:warning", "editor.warning"),
        ("danger", "callout:tone:danger", "editor.danger"),
    ] {
        out.push(checked(
            id,
            key,
            Some("Info"),
            facts.tone.as_deref() == Some(tone),
        ));
    }
    out.extend([
        MenuNode::Separator,
        simple(
            "callout:changeIcon",
            "editor.changeIcon",
            Some("FaceSlightlySmiling"),
        ),
        if facts.icon.as_deref() == Some("none") {
            simple("callout:showIcon", "editor.showIcon", Some("Eye"))
        } else {
            simple("callout:removeIcon", "editor.removeIcon", Some("EyeOff"))
        },
    ]);
    if facts.title.as_deref().unwrap_or_default().is_empty() {
        out.push(simple("callout:addTitle", "editor.addATitle", Some("Type")));
    }
    out.push(MenuNode::Separator);
}

pub fn block_menu(facts: &BlockFacts) -> (MenuSurface, Vec<MenuNode>) {
    let kind = facts.node_type.as_str();
    let current = current_item(facts);
    let mut entries = Vec::new();
    match kind {
        "image" | "figure" => image_entries(&mut entries, facts),
        "callout" => callout_entries(&mut entries, facts),
        _ => entries.push(heading(
            current.map_or("editor.block", |item| item.title_key),
        )),
    }
    if matches!(
        kind,
        "paragraph" | "heading" | "details" | "blockquote" | "codeBlock" | "listItem" | "taskItem"
    ) {
        entries.push(turn_menu(current));
    }
    let has_text = !facts.text.trim_matches(js_whitespace).is_empty();
    if has_text {
        entries.push(colour_menu());
    }
    entries.push(MenuNode::Separator);
    if has_text && matches!(kind, "paragraph" | "heading") {
        entries.push(action(
            "copyLink",
            label("editor.copyLinkToBlock"),
            ActionStyle {
                icon: Some("Link2"),
                shortcut: Some("Mod+Ctrl+L"),
                ..ActionStyle::default()
            },
        ));
    }
    for (id, key, icon, shortcut, danger) in [
        ("duplicate", "editor.duplicate", "Copy", "Mod+D", false),
        ("moveUp", "editor.moveUp", "ArrowUp", "Alt+Shift+↑", false),
        (
            "moveDown",
            "editor.moveDown",
            "ArrowDown",
            "Alt+Shift+↓",
            false,
        ),
        ("delete", "editor.delete", "Trash", "Delete", true),
    ] {
        entries.push(action(
            id,
            label(key),
            ActionStyle {
                icon: Some(icon),
                shortcut: Some(shortcut),
                danger,
                ..ActionStyle::default()
            },
        ));
    }
    entries.extend([
        MenuNode::Separator,
        MenuNode::Footer {
            edited: facts.edited_known,
            counts: facts.counts,
        },
    ]);
    (BLOCK_SURFACE, entries)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Axis {
    Row,
    Column,
}

pub fn table_grip_menu(
    axis: Axis,
    index: usize,
    rows: usize,
    columns: usize,
    header_column: bool,
) -> (MenuSurface, Vec<MenuNode>) {
    let (surface_key, placement, insert, moves, duplicate, delete, count) = match axis {
        Axis::Row => (
            "editor.rowOptions",
            "right-start",
            [
                ("row:insertAbove", "editor.insertRowAbove", "ArrowUpToLine"),
                (
                    "row:insertBelow",
                    "editor.insertRowBelow",
                    "ArrowDownToLine",
                ),
            ],
            [
                ("row:moveUp", "editor.moveUp", "ArrowUp"),
                ("row:moveDown", "editor.moveDown", "ArrowDown"),
            ],
            "row:duplicate",
            ("row:delete", "editor.deleteRow"),
            rows,
        ),
        Axis::Column => (
            "editor.columnOptions",
            "bottom-start",
            [
                (
                    "column:insertLeft",
                    "editor.insertColumnLeft",
                    "ArrowLeftToLine",
                ),
                (
                    "column:insertRight",
                    "editor.insertColumnRight",
                    "ArrowRightToLine",
                ),
            ],
            [
                ("column:moveLeft", "editor.moveLeft", "ArrowLeft"),
                ("column:moveRight", "editor.moveRight", "ArrowRight"),
            ],
            "column:duplicate",
            ("column:delete", "editor.deleteColumn"),
            columns,
        ),
    };
    let header = axis == Axis::Column && index == 0;
    let mut entries = Vec::with_capacity(if header { 10 } else { 8 });
    entries.extend(
        insert
            .into_iter()
            .map(|(id, key, icon)| simple(id, key, Some(icon))),
    );
    entries.push(MenuNode::Separator);
    for ((id, key, icon), disabled) in moves
        .into_iter()
        .zip([index == 0, index >= count.saturating_sub(1)])
    {
        entries.push(action(
            id,
            label(key),
            ActionStyle {
                icon: Some(icon),
                disabled: Some(disabled),
                ..ActionStyle::default()
            },
        ));
    }
    entries.extend([
        action(
            duplicate,
            label("editor.duplicate"),
            ActionStyle {
                icon: Some("Copy"),
                disabled: Some(false),
                ..ActionStyle::default()
            },
        ),
        MenuNode::Separator,
    ]);
    if header {
        entries.extend([
            checked(
                "column:headerColumn",
                "editor.headerColumn",
                None,
                header_column,
            ),
            MenuNode::Separator,
        ]);
    }
    entries.push(action(
        delete.0,
        label(delete.1),
        ActionStyle {
            icon: Some("Trash"),
            danger: true,
            disabled: Some(count <= 1),
            ..ActionStyle::default()
        },
    ));
    (
        MenuSurface {
            label: label(surface_key),
            search: None,
            no_results: None,
            placement,
        },
        entries,
    )
}

pub fn block_counts(texts: &[&str]) -> Counts {
    let (mut words, mut characters) = (0, 0);
    for text in texts {
        let mut in_word = false;
        for c in text.chars() {
            characters += 1;
            let not_space = !js_whitespace(c);
            words += u32::from(not_space && !in_word);
            in_word = not_space;
        }
    }
    Counts { words, characters }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(untagged)]
pub enum PressedWhen {
    Mark { mark: &'static str },
    Heading { heading: u8 },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum ToolbarItem {
    Button {
        id: &'static str,
        label: Label,
        icon: &'static str,
        shortcut: Option<&'static str>,
        pressed: Option<PressedWhen>,
    },
    Divider {
        divider: bool,
    },
}

const fn tool(
    id: &'static str,
    key: &'static str,
    icon: &'static str,
    shortcut: Option<&'static str>,
    pressed: Option<PressedWhen>,
) -> ToolbarItem {
    ToolbarItem::Button {
        id,
        label: label(key),
        icon,
        shortcut,
        pressed,
    }
}

const fn mark(
    id: &'static str,
    key: &'static str,
    icon: &'static str,
    shortcut: &'static str,
) -> ToolbarItem {
    tool(
        id,
        key,
        icon,
        Some(shortcut),
        Some(PressedWhen::Mark { mark: id }),
    )
}

static INLINE_TOOLBAR: &[ToolbarItem] = &[
    mark("bold", "editor.bold", "bold", "Mod+B"),
    mark("italic", "editor.italic", "italic", "Mod+I"),
    mark("underline", "editor.underline", "underline", "Mod+U"),
    mark(
        "strike",
        "editor.strikethrough",
        "strikethrough",
        "Mod+Shift+S",
    ),
    mark("code", "editor.code", "code", "Mod+E"),
    mark(
        "highlight",
        "editor.highlight",
        "highlighter",
        "Mod+Shift+H",
    ),
    tool("colour", "editor.colour", "palette", None, None),
    tool("uppercase", "editor.uppercase", "case-upper", None, None),
    tool("lowercase", "editor.lowercase", "case-lower", None, None),
    ToolbarItem::Divider { divider: true },
    mark("link", "editor.link", "link-2", "Mod+K"),
    ToolbarItem::Divider { divider: true },
    tool(
        "heading:1",
        slash::H1.title_key,
        "heading-1",
        None,
        Some(PressedWhen::Heading { heading: 1 }),
    ),
    tool(
        "heading:2",
        slash::H2.title_key,
        "heading-2",
        None,
        Some(PressedWhen::Heading { heading: 2 }),
    ),
    tool(
        "heading:3",
        slash::H3.title_key,
        "heading-3",
        None,
        Some(PressedWhen::Heading { heading: 3 }),
    ),
    tool(
        "heading:4",
        slash::H4.title_key,
        "heading-4",
        None,
        Some(PressedWhen::Heading { heading: 4 }),
    ),
    tool(
        "heading:5",
        slash::H5.title_key,
        "heading-5",
        None,
        Some(PressedWhen::Heading { heading: 5 }),
    ),
    tool(
        "heading:6",
        slash::H6.title_key,
        "heading-6",
        None,
        Some(PressedWhen::Heading { heading: 6 }),
    ),
];

pub fn inline_toolbar() -> &'static [ToolbarItem] {
    INLINE_TOOLBAR
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum LinkMenuItem {
    Preview {
        id: &'static str,
    },
    Button {
        id: &'static str,
        label: Label,
        icon: &'static str,
    },
}

const fn link(id: &'static str, key: &'static str, icon: &'static str) -> LinkMenuItem {
    LinkMenuItem::Button {
        id,
        label: label(key),
        icon,
    }
}

static LINK_MENU: &[LinkMenuItem] = &[
    LinkMenuItem::Preview { id: "preview" },
    link("open", "editor.openLink", "external-link"),
    link("copy", "editor.copyLink", "copy"),
    link("edit", "editor.editLink", "pencil"),
    link("remove", "editor.removeLink", "link-2-off"),
];

pub fn link_menu() -> &'static [LinkMenuItem] {
    LINK_MENU
}

#[cfg(test)]
mod tests;
