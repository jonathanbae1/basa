//! Every tool the assistant has, named once: its arguments, who it is offered to and how a call to it is shown. The
//! native route and the text route are both described from this list, and only what is in it is dispatched.

use basa_vault::retrieval::call;
use serde_json::{Map, Value, json};

use super::provider::ToolSpec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tool {
    ReadPage,
    FindPassages,
    QueryRows,
    QueryDatabase,
    OutlinePage,
    ReadParts,
    WorkspaceMap,
    PageProperties,
    ListTasks,
    CalendarEvents,
    SearchConversations,
    WidgetSchema,
}

/// The JSON type of an argument.
#[derive(Clone, Copy)]
enum Arg {
    Text,
    List,
    Object,
    Number,
}

impl Arg {
    fn name(self) -> &'static str {
        match self {
            Arg::Text => "string",
            Arg::List => "array",
            Arg::Object => "object",
            Arg::Number => "integer",
        }
    }

    fn fits(self, value: &Value) -> bool {
        match self {
            Arg::Text => value.as_str().is_some_and(|text| !text.trim().is_empty()),
            Arg::List => value.is_array(),
            Arg::Object => value.is_object(),
            Arg::Number => value.is_u64(),
        }
    }
}

/// What a request lets the model see and do, which decides what it is told of.
#[derive(Clone, Copy)]
pub(super) struct Offer {
    pub lookups: bool,
    pub workspace: bool,
    /// The person allowed earlier conversations for this question.
    pub history: bool,
    pub edits: bool,
    /// A model with a short context is told of fewer tools.
    pub small: bool,
}

pub(super) struct Spec {
    pub tool: Tool,
    pub name: &'static str,
    /// The arguments as the text route is told them.
    shape: &'static str,
    note: &'static str,
    /// The shorter line a small model is told after the name; `None` when it is not told of the tool.
    small: Option<&'static str>,
    /// Name, type and whether it is required. Retrieval tools judge their own arguments, so none are required here.
    params: &'static [(&'static str, Arg, bool)],
    /// A successful call is evidence about the person's notes.
    pub evidence: bool,
}

impl Spec {
    fn offered(&self, offer: Offer) -> bool {
        offer.lookups
            && (!offer.small || self.small.is_some())
            && match self.tool {
                Tool::CalendarEvents => offer.workspace,
                Tool::SearchConversations => offer.history,
                Tool::WidgetSchema => offer.edits,
                _ => true,
            }
    }

    /// Whether the arguments are of the types the tool takes. Retrieval calls say themselves what is wrong.
    pub fn accepts(&self, arguments: &Map<String, Value>) -> bool {
        if matches!(
            self.tool,
            Tool::FindPassages
                | Tool::QueryDatabase
                | Tool::OutlinePage
                | Tool::ReadParts
                | Tool::WorkspaceMap
        ) {
            return true;
        }
        self.params
            .iter()
            .all(|(name, kind, required)| match arguments.get(*name) {
                Some(value) => kind.fits(value),
                None => !required,
            })
            && arguments
                .keys()
                .all(|key| self.params.iter().any(|(name, ..)| name == key))
    }

    fn line(&self, small: bool) -> String {
        match self.small.filter(|_| small) {
            Some(short) => format!("- {} {short}", self.name),
            None if self.note.is_empty() => format!("- {} {}", self.name, self.shape),
            None => format!("- {} {}: {}", self.name, self.shape, self.note),
        }
    }

    fn schema(&self) -> Value {
        let properties: Map<String, Value> = self
            .params
            .iter()
            .map(|(name, kind, _)| {
                let mut field = json!({"type":kind.name()});
                if matches!(kind, Arg::List) {
                    field["items"] = match *name {
                        "within" | "select" => json!({"type":"string"}),
                        _ => json!({"type":"object"}),
                    };
                }
                ((*name).to_owned(), field)
            })
            .collect();
        let required: Vec<&str> = self
            .params
            .iter()
            .filter(|(_, _, required)| *required)
            .map(|(name, ..)| *name)
            .collect();
        json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
    }
}

pub(super) const TOOLS: &[Spec] = &[
    Spec {
        tool: Tool::FindPassages,
        name: call::FIND_PASSAGES,
        shape: r#"{"query":"words #tag","within":["page id"],"modified_after":"YYYY-MM-DD","modified_before":"YYYY-MM-DD"}"#,
        note: "all words required; use literal keywords, not translations. Modified dates are file timestamps, not record fields",
        small: Some(
            r#"{"query":"words"}: search one or two exact words from the question, untranslated"#,
        ),
        params: &[
            ("query", Arg::Text, true),
            ("within", Arg::List, false),
            ("modified_after", Arg::Text, false),
            ("modified_before", Arg::Text, false),
            ("per_page", Arg::Number, false),
            ("limit", Arg::Number, false),
            ("cursor", Arg::Text, false),
        ],
        evidence: true,
    },
    Spec {
        tool: Tool::ReadPage,
        name: "read_page",
        shape: r#"{"page":"id or exact title"}"#,
        note: "the whole page; needed before changing it",
        small: Some(r#"{"page":"id or title"}: the page, before changing it"#),
        params: &[("page", Arg::Text, true)],
        evidence: true,
    },
    Spec {
        tool: Tool::QueryRows,
        name: "query_rows",
        shape: r#"{"database":"database id","query":"field values"}"#,
        note: r#"records holding all the words, at most 12: "cut" or "unavailable" means more, never count from it. Use a database id, not the page embedding it"#,
        small: Some(r#"{"database":"id","query":"words"}: at most 12; never count from it"#),
        params: &[("database", Arg::Text, true), ("query", Arg::Text, true)],
        evidence: true,
    },
    Spec {
        tool: Tool::QueryDatabase,
        name: call::QUERY_DATABASE,
        shape: r#"{"database":"id or title","filter":F,"classes":[{"name":"x","filter":F}],"group_by":"column","select":["column"],"sort":[{"property":"column","dir":"desc"}],"aggregate":[{"property":"column","fn":"avg"}]}"#,
        note: r#"every count, total and group. F is {"property":"column","op":"is","value":"x"}, {"all":[F]} or {"any":[F]}; op: is, isNot, contains, notContains, empty, notEmpty, gt, lt, gte, lte, checked, unchecked, unreadable; fn: count, count_values, sum, min, max, avg, earliest, latest. Give a total only when counts_complete is true, else say what gaps leaves out. Count confirmed, scheduled and unclear apart. Columns only: for other fields say no total is available"#,
        small: Some(
            r#"{"database":"id","filter":{"property":"column","op":"is","value":"x"}}: count; a total only when counts_complete is true"#,
        ),
        params: &[
            ("database", Arg::Text, true),
            ("filter", Arg::Object, false),
            ("classes", Arg::List, false),
            ("group_by", Arg::Text, false),
            ("select", Arg::List, false),
            ("sort", Arg::List, false),
            ("aggregate", Arg::List, false),
            ("cursor", Arg::Text, false),
        ],
        evidence: true,
    },
    Spec {
        tool: Tool::OutlinePage,
        name: call::OUTLINE_PAGE,
        shape: r#"{"page":"id"}"#,
        note: "",
        small: None,
        params: &[("page", Arg::Text, true), ("cursor", Arg::Text, false)],
        evidence: true,
    },
    Spec {
        tool: Tool::ReadParts,
        name: call::READ_PARTS,
        shape: r#"{"parts":[{"page":"id","spot":{},"revision":"x"}]}"#,
        note: r#"copy spot and source.revision from a result; an item with text_next is cut: repeat with its extent, revision and "from" = text_next. An item can be an error"#,
        small: None,
        params: &[("parts", Arg::List, true)],
        evidence: true,
    },
    Spec {
        tool: Tool::WorkspaceMap,
        name: call::WORKSPACE_MAP,
        shape: r#"{"part":"children, databases, meetings, tasks, recent, links or backlinks","page":"id"}"#,
        note: "where things are, not evidence",
        small: None,
        params: &[("part", Arg::Text, false), ("page", Arg::Text, false)],
        evidence: false,
    },
    Spec {
        tool: Tool::PageProperties,
        name: "page_properties",
        shape: r#"{"page":"id"}"#,
        note: "its fields, before changing them",
        small: Some(r#"{"page":"id"}"#),
        params: &[("page", Arg::Text, true)],
        evidence: true,
    },
    Spec {
        tool: Tool::ListTasks,
        name: "list_tasks",
        shape: "{}",
        note: "",
        small: Some("{}"),
        params: &[],
        evidence: true,
    },
    Spec {
        tool: Tool::CalendarEvents,
        name: "calendar_events",
        shape: "{}",
        note: "only events the person included",
        small: Some("{}: included events"),
        params: &[],
        evidence: true,
    },
    Spec {
        tool: Tool::SearchConversations,
        name: "search_conversations",
        shape: r#"{"query":"words"}"#,
        note: "earlier conversations the person allowed",
        small: Some(r#"{"query":"words"}: earlier conversations"#),
        params: &[("query", Arg::Text, true)],
        evidence: true,
    },
    Spec {
        tool: Tool::WidgetSchema,
        name: "widget_schema",
        shape: "{}",
        note: "the catalog of ```ui blocks, before writing a calculator, form or quiz",
        small: None,
        params: &[],
        evidence: false,
    },
];

/// The two calls that end a turn on the native route.
pub(super) const FINISH: &str = "finish_turn";
pub(super) const PROPOSE: &str = "propose_changes";

pub(super) fn find(name: &str) -> Option<&'static Spec> {
    TOOLS.iter().find(|spec| spec.name == name)
}

/// The tool list of the text route.
pub(super) fn lines(offer: Offer) -> String {
    TOOLS
        .iter()
        .filter(|spec| spec.offered(offer))
        .map(|spec| spec.line(offer.small))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The tools of the native route, ending with the calls that close a turn.
pub(super) fn specs(offer: Offer) -> Vec<ToolSpec> {
    let mut specs: Vec<ToolSpec> = TOOLS
        .iter()
        .filter(|spec| spec.offered(offer))
        .map(|spec| ToolSpec {
            name: spec.name.to_owned(),
            description: spec.line(offer.small),
            schema: spec.schema(),
        })
        .collect();
    if offer.edits {
        specs.push(ToolSpec {
            name: PROPOSE.to_owned(),
            description: "Ends the turn with changes the person asked for. Call it alone.".to_owned(),
            schema: json!({"type":"object","properties":{
                "actions":{"type":"array","minItems":1,"items":{"type":"object","properties":{"kind":{"type":"string"}},"required":["kind"]}},
                "text":{"type":"string"}},"required":["actions"],"additionalProperties":false}),
        });
    }
    specs.push(ToolSpec {
        name: FINISH.to_owned(),
        description: "Ends the turn with the answer. Call it alone.".to_owned(),
        schema: json!({"type":"object","properties":{
            "kind":{"type":"string","enum":["general","found","none","clarification","access","pending"]},
            "items":{"type":"array","items":{"type":"object","properties":{"page":{"type":"string"}},"required":["page"],"additionalProperties":false}},
            "text":{"type":"string"}},"required":["kind","text"],"additionalProperties":false}),
    });
    specs
}
