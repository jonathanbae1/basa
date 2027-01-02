//! Render the shared tool table as the MCP `tools/list` response.

use serde_json::{Map, Value, json};

use crate::door::table::{ArgSpec, Effect, Kind, TOOLS, ToolSpec};

const REVISION_PATTERN: &str = "^[0-9a-f]{64}$";

pub fn tools_list(include: impl Fn(&str) -> bool) -> Value {
    Value::Array(
        TOOLS
            .iter()
            .filter(|spec| include(spec.signature.name))
            .map(tool)
            .collect(),
    )
}

/// The closed object schema of `args`.
pub(crate) fn object_schema(args: &[ArgSpec]) -> Value {
    let properties: Map<String, Value> = args
        .iter()
        .map(|a| (a.name.to_string(), argument(a)))
        .collect();
    let required: Vec<&str> = args.iter().filter(|a| a.required).map(|a| a.name).collect();
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false
    })
}

fn tool(spec: &ToolSpec) -> Value {
    let annotations = match spec.effect {
        Effect::Read => json!({ "readOnlyHint": true }),
        effect => json!({
            "readOnlyHint": false,
            "destructiveHint": effect == Effect::Destructive,
            "idempotentHint": false,
        }),
    };
    let example = (spec.example)();
    let description = spec.description;
    json!({
        "name": spec.signature.name,
        "title": spec.title,
        "description": format!("{description}\n\nExample arguments: {example}"),
        "inputSchema": object_schema(spec.signature.args),
        "outputSchema": spec.output_schema(),
        "annotations": annotations
    })
}

fn argument(spec: &ArgSpec) -> Value {
    let mut schema = match spec.kind {
        Kind::Page | Kind::Text => json!({ "type": "string" }),
        Kind::FileText { min_length, .. } => {
            let mut schema = json!({ "type": "string" });
            if let Some(min_length) = min_length {
                schema["minLength"] = json!(min_length);
            }
            schema
        }
        Kind::Int { min, max } => {
            let mut s = json!({ "type": "integer", "minimum": min });
            if max < i64::from(i32::MAX) {
                s["maximum"] = json!(max);
            }
            s
        }
        Kind::Bool | Kind::ReplyFlag => json!({ "type": "boolean" }),
        Kind::TextList => json!({ "type": "array", "items": { "type": "string" } }),
        Kind::JsonArray(items) => json!({ "type": "array", "items": items.schema() }),
        Kind::JsonObject { min_properties } => {
            let mut schema = json!({ "type": "object" });
            if let Some(min_properties) = min_properties {
                schema["minProperties"] = json!(min_properties);
            }
            schema
        }
        Kind::Revision => json!({ "type": "string", "pattern": REVISION_PATTERN }),
        Kind::BaseRevision => json!({ "type": ["string", "null"], "pattern": REVISION_PATTERN }),
        Kind::NullablePage => json!({ "type": ["string", "null"] }),
        Kind::Choice(choices) => json!({ "type": "string", "enum": choices }),
    };
    let description = spec.schema_description.unwrap_or(spec.description);
    if !description.is_empty() {
        schema["description"] = json!(description);
    }
    if let Some(default) = spec.default {
        schema["default"] = default.json();
    }
    schema
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::door::args::validate_args;
    use crate::door::table::tool_spec;

    fn tools() -> Vec<Value> {
        match tools_list(|_| true) {
            Value::Array(t) => t,
            _ => panic!("tools_list is an array"),
        }
    }

    const SECTION_7: [&str; 19] = [
        "list_pages",
        "read_page",
        "search_pages",
        "create_page",
        "edit_page",
        "append_to_page",
        "trash_page",
        "todays_note",
        "list_tags",
        "get_graph",
        "list_rows",
        "update_row",
        "update_page_tags",
        "page_history",
        "page_diff",
        "restore_page",
        "sync_hold",
        "sync_release",
        "add_attachment",
    ];

    #[test]
    fn the_tools_in_the_order_of_section_7() {
        let names: Vec<String> = tools()
            .iter()
            .map(|t| t["name"].as_str().unwrap().into())
            .collect();
        assert_eq!(&names[..SECTION_7.len()], SECTION_7);
    }

    #[test]
    fn every_input_schema_is_a_closed_object_whose_required_names_exist() {
        for tool in tools() {
            let name = tool["name"].as_str().unwrap();
            let schema = &tool["inputSchema"];
            assert_eq!(schema["type"], "object", "{name}");
            assert_eq!(schema["additionalProperties"], false, "{name}");
            let properties = schema["properties"].as_object().unwrap();
            for required in schema["required"].as_array().unwrap() {
                assert!(
                    properties.contains_key(required.as_str().unwrap()),
                    "{name}: {required}"
                );
            }
            for (argument, property) in properties {
                assert!(
                    property["type"].is_string() || property["type"].is_array(),
                    "{name}.{argument}"
                );
                assert!(
                    property["description"]
                        .as_str()
                        .is_some_and(|d| !d.is_empty()),
                    "{name}.{argument}"
                );
            }
            assert!(
                tool["description"].as_str().is_some_and(|d| !d.is_empty()),
                "{name}"
            );
        }
    }

    #[test]
    fn every_description_carries_a_worked_example_that_the_door_accepts() {
        for spec in TOOLS {
            let example = (spec.example)();
            validate_args(&spec.signature, &example).unwrap_or_else(|f| {
                panic!("{}: example is invalid: {}", spec.signature.name, f.message)
            });
            let described = tools()
                .into_iter()
                .find(|t| t["name"] == spec.signature.name)
                .unwrap()["description"]
                .as_str()
                .unwrap()
                .to_string();
            assert!(
                described.contains(&format!("Example arguments: {example}")),
                "{}",
                spec.signature.name
            );
        }
    }

    #[test]
    fn op_items_and_addresses_describe_their_fields() {
        let edit = tools()
            .into_iter()
            .find(|t| t["name"] == "edit_page")
            .unwrap();
        let item = &edit["inputSchema"]["properties"]["ops"]["items"]["properties"];
        for field in ["op", "target", "markdown"] {
            assert!(
                item[field]["description"]
                    .as_str()
                    .is_some_and(|d| !d.is_empty()),
                "ops[].{field}"
            );
        }
        let address = &item["target"]["properties"];
        for field in ["block_id", "heading_path", "index", "occurrence"] {
            assert!(
                address[field]["description"]
                    .as_str()
                    .is_some_and(|d| !d.is_empty()),
                "target.{field}"
            );
        }
        assert!(tool_spec("edit_page").is_some());
    }

    #[test]
    fn argument_names_follow_section_4() {
        let by_name = |n: &str| tools().into_iter().find(|t| t["name"] == n).unwrap();
        let keys = |n: &str| -> Vec<String> {
            let mut k: Vec<String> = by_name(n)["inputSchema"]["properties"]
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect();
            k.sort();
            k
        };
        assert_eq!(keys("list_pages"), ["limit", "offset", "parent", "show"]);
        assert_eq!(keys("read_page"), ["compact", "format", "page", "revision"]);
        assert_eq!(
            keys("edit_page"),
            [
                "base_revision",
                "compact",
                "content",
                "idempotency_key",
                "on_conflict",
                "ops",
                "page",
                "resolves"
            ]
        );
        assert_eq!(
            keys("update_row"),
            [
                "base_revision",
                "idempotency_key",
                "on_conflict",
                "properties",
                "resolves",
                "row"
            ]
        );
        assert_eq!(
            keys("update_page_tags"),
            [
                "base_revision",
                "idempotency_key",
                "mode",
                "on_conflict",
                "page",
                "resolves",
                "tags"
            ]
        );
        assert_eq!(
            keys("trash_page"),
            ["base_revision", "idempotency_key", "on_conflict", "page"]
        );
        assert_eq!(keys("apply_batch"), ["calls", "idempotency_key"]);
        assert_eq!(
            keys("move_page"),
            [
                "base_revision",
                "idempotency_key",
                "on_conflict",
                "page",
                "parent",
                "position"
            ]
        );
        assert_eq!(
            keys("rename_page"),
            [
                "base_revision",
                "idempotency_key",
                "on_conflict",
                "page",
                "title"
            ]
        );
        assert_eq!(keys("untrash_page"), ["idempotency_key", "page"]);
        assert_eq!(
            by_name("move_page")["inputSchema"]["properties"]["parent"]["type"],
            json!(["string", "null"])
        );
        assert_eq!(keys("page_history"), ["page"]);
        assert_eq!(keys("page_diff"), ["from", "page", "to"]);
        assert_eq!(
            keys("restore_page"),
            ["idempotency_key", "on_conflict", "page", "revision"]
        );
        assert_eq!(keys("sync_hold"), ["minutes", "reason"]);
        assert_eq!(keys("sync_release"), Vec::<String>::new());
        assert_eq!(
            keys("add_attachment"),
            ["content", "idempotency_key", "name"]
        );
        assert_eq!(keys("list_tags"), Vec::<String>::new());
        assert_eq!(
            by_name("search_pages")["inputSchema"]["properties"]["limit"]["maximum"],
            50
        );
        assert_eq!(
            by_name("list_rows")["inputSchema"]["properties"]["limit"]["maximum"],
            200
        );
        assert_eq!(
            by_name("edit_page")["inputSchema"]["properties"]["base_revision"]["type"],
            json!(["string", "null"])
        );
        assert_eq!(
            by_name("read_page")["inputSchema"]["properties"]["format"]["enum"],
            json!(["markdown", "blocks"])
        );
        let passages = &by_name("find_passages")["inputSchema"];
        assert_eq!(
            passages["properties"]["ranking"]["enum"],
            json!(["relevance"])
        );
        assert_eq!(passages["required"], json!(["query"]));
    }

    #[test]
    fn annotations_follow_section_6() {
        for tool in tools() {
            let name = tool["name"].as_str().unwrap();
            let a = &tool["annotations"];
            match name {
                "list_pages"
                | "read_page"
                | "search_pages"
                | "list_tags"
                | "get_graph"
                | "list_rows"
                | "query_database"
                | "find_passages"
                | "outline_page"
                | "read_parts"
                | "workspace_map"
                | "page_history"
                | "page_diff"
                | "describe_database"
                | "changes_since"
                | "backlinks"
                | "list_tasks"
                | "list_personal_tasks"
                | "list_templates"
                | "list_files"
                | "read_file"
                | "list_agent_changes"
                | "list_conflicts"
                | "sync_status" => {
                    assert_eq!(a["readOnlyHint"], true, "{name}");
                }
                "create_page"
                | "create_database"
                | "create_row"
                | "append_to_page"
                | "todays_note"
                | "sync_hold"
                | "sync_release"
                | "add_attachment"
                | "untrash_page"
                | "add_property"
                | "apply_template"
                | "duplicate_page"
                | "save_template"
                | "create_template"
                | "create_personal_task" => {
                    assert_eq!(a["destructiveHint"], false, "{name}");
                    assert_eq!(a["idempotentHint"], false, "{name}");
                }
                "update_property" | "save_view" => {
                    assert_eq!(a["destructiveHint"], true, "{name}");
                    assert_eq!(a["idempotentHint"], false, "{name}");
                }
                _ => {
                    assert_eq!(a["destructiveHint"], true, "{name}");
                    assert_eq!(a["idempotentHint"], false, "{name}");
                }
            }
        }
    }
}
