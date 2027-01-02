//! JSON Schemas for the agent replies (AGENT-API sections 3 and 4).
//! Full replies are open to additive fields. Compact replies match only their exact fields.

use serde_json::{Value, json};

type Field = (&'static str, Value);

fn object(fields: impl IntoIterator<Item = Field>) -> Value {
    required(
        json!({ "type": "object", "additionalProperties": true, "properties": {}, "required": [] }),
        fields,
    )
}

fn required(mut shape: Value, fields: impl IntoIterator<Item = Field>) -> Value {
    for (key, value) in fields {
        shape["required"].as_array_mut().unwrap().push(json!(key));
        shape["properties"][key] = value;
    }
    shape
}

fn optional(mut shape: Value, fields: impl IntoIterator<Item = Field>) -> Value {
    for (key, value) in fields {
        shape["properties"][key] = value;
    }
    shape
}

fn alternatives<const N: usize>(mut shape: Value, branches: [Value; N]) -> Value {
    shape["anyOf"] = Value::Array(Vec::from(branches));
    shape
}

fn text() -> Value {
    json!({ "type": "string" })
}
fn boolean() -> Value {
    json!({ "type": "boolean" })
}
fn index() -> Value {
    json!({ "type": "integer", "minimum": 0 })
}
fn type_or_null(kind: &str) -> Value {
    json!({ "type": [kind, "null"] })
}
fn nullable(shape: Value) -> Value {
    alternatives(json!({}), [shape, json!({ "type": "null" })])
}
fn choice(values: &[&str]) -> Value {
    json!({ "enum": values })
}
fn array(items: Value) -> Value {
    json!({ "type": "array", "items": items })
}
fn texts() -> Value {
    array(text())
}
fn range() -> Value {
    json!({ "type": "array", "items": index(), "minItems": 2, "maxItems": 2 })
}
fn tag_list() -> Field {
    ("tags", texts())
}

fn identity() -> [Field; 3] {
    [
        ("id", text()),
        ("id_persisted", boolean()),
        ("title", text()),
    ]
}

fn page_ref() -> [Field; 3] {
    let [id, _, title] = identity();
    [id, ("path", type_or_null("string")), title]
}

fn page_fields() -> Value {
    required(
        object(identity()),
        [("path", type_or_null("string")), ("kind", text())],
    )
}

fn block_address() -> Value {
    optional(
        object([("heading_path", texts())]),
        [("index", index()), ("occurrence", index())],
    )
}

fn located(shape: Value) -> Value {
    optional(
        required(shape, [("address", block_address())]),
        [("block_id", text())],
    )
}

fn hold() -> Value {
    object([
        ("holder", text()),
        ("reason", text()),
        ("taken_ms", index()),
        ("expires_ms", index()),
    ])
}

fn hold_status() -> Value {
    required(hold(), [("expired", boolean())])
}

fn error_detail() -> Value {
    // Further fields depend on the refusal reason (section 3.7).
    optional(
        object([("reason", text())]),
        [
            ("argument", text()),
            ("why", text()),
            ("hold", hold_status()),
        ],
    )
}

fn error_message() -> Value {
    object([("code", text()), ("message", text())])
}

fn refusal() -> Value {
    optional(
        required(error_message(), [("detail", error_detail())]),
        [("hint", text())],
    )
}

pub(super) fn with_refusal(reply: Value) -> Value {
    // Argument/lookup errors can have no outcome, even for write tools. Do not let this
    // branch match a malformed write rejection by ignoring its write-specific fields.
    alternatives(
        object([]),
        [
            reply,
            optional(refusal(), [("outcome", Value::Bool(false))]),
        ],
    )
}

fn conflict() -> Value {
    let region = optional(
        object([
            ("unit", text()),
            ("base", range()),
            ("ours", range()),
            ("theirs", range()),
        ]),
        [("key", text())],
    );
    object([
        ("file", type_or_null("string")),
        ("base_missing", boolean()),
        ("regions", array(region)),
    ])
}

fn write_outcome(landed: Value) -> Value {
    let reply = optional(
        object([
            ("path", text()),
            ("revision", type_or_null("string")),
            ("base", type_or_null("string")),
            ("noop", boolean()),
            ("cleared", texts()),
        ]),
        [
            ("against", text()),
            ("against_class", text()),
            ("detail", error_detail()),
            ("hint", text()),
            ("replayed", boolean()),
        ],
    );
    let reply = optional(reply, identity());
    let landed = optional(
        required(
            required(landed, identity()),
            [("outcome", choice(&["applied", "merged"]))],
        ),
        [("warnings", texts()), ("replayed", boolean())],
    );
    let conflicted = object([("outcome", choice(&["conflict"])), ("conflict", conflict())]);
    let rejected = required(error_message(), [("outcome", choice(&["rejected"]))]);
    alternatives(reply, [landed, conflicted, rejected])
}

fn operation_results() -> Field {
    (
        "results",
        array(object([("block_id", type_or_null("string"))])),
    )
}

pub(super) fn block_write() -> Value {
    write_outcome(object([operation_results()]))
}

fn with_compact(full: Value, mut compact: Value) -> Value {
    // An open compact branch would also accept malformed full replies.
    compact["additionalProperties"] = Value::Bool(false);
    alternatives(object([]), [full, compact])
}

pub(super) fn edit_page() -> Value {
    with_compact(
        block_write(),
        object([
            ("outcome", choice(&["applied"])),
            ("revision", text()),
            ("noop", boolean()),
        ]),
    )
}

pub(super) fn trash_page() -> Value {
    write_outcome(object([("trashed_from", text())]))
}

pub(super) fn restore_page() -> Value {
    write_outcome(object([]))
}

pub(super) fn update_page_tags() -> Value {
    write_outcome(optional(object([]), [tag_list()]))
}

pub(super) fn list_pages() -> Value {
    let entry = required(
        page_fields(),
        [
            ("modified_at", type_or_null("number")),
            tag_list(),
            ("subpage_count", index()),
            ("daily_date", type_or_null("string")),
            ("read_only", type_or_null("string")),
        ],
    );
    // Only what an entry has: folder and favorite when true, and what `show` adds.
    let entry = optional(
        entry,
        [
            ("folder", boolean()),
            ("favorite", boolean()),
            ("trashed_at", type_or_null("number")),
            ("started", text()),
            ("length", type_or_null("string")),
            ("actions", index()),
            ("open_actions", index()),
        ],
    );
    object([("total", index()), ("pages", array(entry))])
}

fn page_read() -> Value {
    optional(
        required(
            page_fields(),
            [
                ("revision", text()),
                ("current", boolean()),
                ("parent", nullable(page_fields())),
                ("read_only", type_or_null("string")),
                tag_list(),
                ("properties", row_values()),
                ("extra", object([])),
                ("daily_date", type_or_null("string")),
                ("conflict_copies", texts()),
            ],
        ),
        [("class", text()), ("conflict_of", text())],
    )
}

pub(super) fn read_page() -> Value {
    let block = optional(
        object([
            ("index", index()),
            ("type", text()),
            ("block_id", type_or_null("string")),
            ("address", block_address()),
            ("markdown", text()),
            ("range", range()),
            ("grouped", boolean()),
        ]),
        [("summary", text())],
    );
    let full = alternatives(
        page_read(),
        [
            object([("content", text())]),
            object([("blocks", nullable(array(block)))]),
        ],
    );
    with_compact(full, object([("content", text()), ("revision", text())]))
}

pub(super) fn todays_note() -> Value {
    required(page_read(), [("content", text()), ("created", boolean())])
}

pub(super) fn search_pages() -> Value {
    let snippet = object([("before", text()), ("match", text()), ("after", text())]);
    let hit = required(
        object(page_ref()),
        [
            ("modified_at", type_or_null("number")),
            ("score", type_or_null("number")),
            ("title_match", boolean()),
            ("snippets", array(snippet)),
            (
                "best_block",
                nullable(located(object([("snippet", text())]))),
            ),
        ],
    );
    object([("results", array(hit))])
}

pub(super) fn list_tags() -> Value {
    object([("tags", array(object([("tag", text()), ("count", index())])))])
}

pub(super) fn get_graph() -> Value {
    let node = object([
        ("id", text()),
        ("label", text()),
        ("kind", text()),
        ("page_id", type_or_null("string")),
        ("degree", index()),
        ("group", text()),
    ]);
    let link = object([("source", text()), ("target", text()), ("kind", text())]);
    object([("nodes", array(node)), ("links", array(link))])
}

fn property_value() -> Value {
    json!({ "type": ["null", "boolean", "number", "string", "array"], "items": text() })
}

fn dynamic_map(values: Value) -> Value {
    json!({ "type": "object", "additionalProperties": true, "patternProperties": { "^": values } })
}

fn row_values() -> Value {
    // Column names and their exact types are per database. Computed cells can also be errors.
    let cell = alternatives(json!({}), [property_value(), object([("error", text())])]);
    dynamic_map(cell)
}

fn property_definitions() -> Value {
    array(property_definition())
}

fn property_definition() -> Value {
    let option = object([("id", text()), ("name", text()), ("color", text())]);
    let relation = optional(
        object([]),
        [
            ("database_id", text()),
            ("database", text()),
            ("partner_id", text()),
            ("partner", text()),
            ("reverse_of", text()),
            ("limit", index()),
        ],
    );
    let rollup = object([
        ("relation", text()),
        ("property", text()),
        ("function", text()),
    ]);
    optional(
        object([
            ("id", text()),
            ("name", text()),
            ("type", text()),
            ("options", texts()),
            ("option_details", array(option)),
            ("computed", boolean()),
        ]),
        [
            ("formula", text()),
            ("result", text()),
            ("number_format", text()),
            ("currency", text()),
            ("decimals", index()),
            ("date_format", text()),
            ("description", text()),
            ("relation", relation),
            ("rollup", rollup),
            ("button", json!({})), // The stored button definition is an opaque JSON value here.
        ],
    )
}

fn database() -> Value {
    object([
        ("database", page_fields()),
        ("properties", property_definitions()),
    ])
}

pub(super) fn list_rows() -> Value {
    let aggregates = || {
        array(object([
            ("property", text()),
            ("fn", text()),
            ("value", property_value()),
        ]))
    };
    let group = object([
        ("key", type_or_null("string")),
        ("label", text()),
        ("count", index()),
        ("color", text()),
        ("hidden", boolean()),
        ("rows", texts()),
        ("aggregates", aggregates()),
    ]);
    let row = required(page_fields(), [("values", row_values())]);
    optional(
        required(database(), [("total", index()), ("rows", array(row))]),
        [("aggregates", aggregates()), ("groups", array(group))],
    )
}

fn view_definition() -> Value {
    let filter = optional(
        object([
            ("id", text()),
            ("prop", text()),
            ("op", text()),
            ("value", property_value()),
        ]),
        [("relative", text())],
    );
    let sort = object([("prop", text()), ("dir", text())]);
    let chart_y = optional(object([("function", text())]), [("property", text())]);
    let chart = optional(
        object([("kind", text()), ("x", text()), ("y", chart_y)]),
        [
            ("sort", text()),
            ("hideEmpty", boolean()),
            ("by", text()),
            ("xGroup", text()),
            ("size", text()),
            ("stacked", boolean()),
            ("scheme", text()),
            (
                "animate",
                optional(object([]), [("duration", index()), ("play", boolean())]),
            ),
        ],
    );
    optional(
        object([
            ("id", text()),
            ("name", text()),
            ("type", text()),
            ("filters", array(filter)),
            ("sorts", array(sort)),
            ("groupBy", type_or_null("string")),
            ("dateProp", type_or_null("string")),
            ("hidden", texts()),
        ]),
        [
            ("widths", dynamic_map(type_or_null("number"))),
            ("calcs", dynamic_map(text())),
            ("filterMode", text()),
            ("properties", texts()),
            ("wrap", boolean()),
            ("pageIcons", boolean()),
            ("frozen", index()),
            ("groupOrder", texts()),
            ("groupHidden", texts()),
            ("chart", chart),
            ("endProp", text()),
            ("zoom", text()),
            ("subItems", text()),
            ("subGroupBy", text()),
        ],
    )
}

pub(super) fn describe_database() -> Value {
    required(database(), [("views", array(view_definition()))])
}

/// One short shape for every retrieval tool. The replies say the rest themselves, and each schema costs every client.
pub(super) fn retrieval() -> Value {
    optional(
        object([]),
        [
            ("items", array(object([]))),
            ("complete", boolean()),
            ("next_cursor", text()),
        ],
    )
}

fn row_write(landed: Value) -> Value {
    write_outcome(optional(landed, [("properties", row_values())]))
}

pub(super) fn update_row() -> Value {
    row_write(object([]))
}

pub(super) fn add_property() -> Value {
    write_outcome(optional(
        object([("property", property_definition())]),
        [
            ("reverse", property_definition()),
            reverse_failed(),
            ("rows_rewritten", index()),
            rows_failed(),
        ],
    ))
}

pub(super) fn create_database() -> Value {
    write_outcome(optional(
        object([operation_results()]),
        [
            ("properties", property_definitions()),
            ("views", array(view_definition())),
            reverse_failed(),
        ],
    ))
}

fn reverse_failed() -> Field {
    (
        "reverse_failed",
        array(object([("database", text()), ("error", text())])),
    )
}

fn rows_failed() -> Field {
    (
        "rows_failed",
        array(optional(
            object([("id", text()), ("error", text())]),
            [("path", text())],
        )),
    )
}

pub(super) fn update_property() -> Value {
    write_outcome(optional(
        object([
            ("property", property_definition()),
            ("rows_rewritten", index()),
        ]),
        [rows_failed()],
    ))
}

pub(super) fn save_view() -> Value {
    write_outcome(object([
        ("view", view_definition()),
        ("created", boolean()),
    ]))
}

pub(super) fn create_row() -> Value {
    row_write(object([operation_results()]))
}

pub(super) fn upsert_row() -> Value {
    // The create arm also returns results; the update/no-op arm does not.
    row_write(optional(
        object([("created", boolean())]),
        [operation_results()],
    ))
}

pub(super) fn page_history() -> Value {
    let version = object([
        ("revision", text()),
        ("t_ms", index()),
        ("time", text()),
        ("writer", text()),
        ("source", text()),
        ("kind", text()),
    ]);
    required(page_fields(), [("versions", array(version))])
}

pub(super) fn page_diff() -> Value {
    // Frontmatter keys can hold arbitrary JSON.
    let frontmatter = object([("key", text()), ("old", json!({})), ("new", json!({}))]);
    let line = object([
        ("kind", text()),
        ("text", text()),
        ("changed", array(range())),
    ]);
    let hunk = object([
        ("old_start", index()),
        ("new_start", index()),
        ("lines", array(line)),
    ]);
    required(
        page_fields(),
        [
            ("from", text()),
            ("to", text()),
            ("identical", boolean()),
            ("frontmatter", array(frontmatter)),
            ("hunks", array(hunk)),
        ],
    )
}

pub(super) fn apply_batch() -> Value {
    // One reply per call, in order: each is the reply of that tool (section 3.8).
    optional(
        object([
            ("outcome", choice(&["applied"])),
            ("batch", text()),
            ("noop", boolean()),
            ("results", array(object([]))),
        ]),
        [("replayed", boolean())],
    )
}

pub(super) fn sync_hold() -> Value {
    object([("hold", hold_status())])
}

pub(super) fn sync_release() -> Value {
    object([("released", nullable(hold()))])
}

pub(super) fn add_attachment() -> Value {
    object([
        ("path", text()),
        ("name", text()),
        ("size", index()),
        ("revision", text()),
    ])
}

pub(super) fn changes_since() -> Value {
    let change = object([
        ("path", text()),
        ("page_id", type_or_null("string")),
        ("writer", text()),
        ("outcome", text()),
        ("revision", type_or_null("string")),
        ("time_ms", index()),
    ]);
    let changes = object([("changes", array(change)), ("next_cursor", text())]);
    // An expired cursor uses the error fields plus a rejected outcome, not a page write outcome.
    alternatives(
        object([]),
        [
            changes,
            required(refusal(), [("outcome", choice(&["rejected"]))]),
        ],
    )
}

pub(super) fn backlinks() -> Value {
    let entry = located(required(object(page_ref()), [("snippet", text())]));
    object([("backlinks", array(entry))])
}

pub(super) fn list_tasks() -> Value {
    let entry = located(optional(
        object([
            ("page_id", text()),
            ("path", text()),
            ("title", text()),
            ("index", index()),
            ("revision", text()),
            ("item_index", index()),
            ("item_path", array(index())),
            ("text", text()),
            ("done", boolean()),
            tag_list(),
        ]),
        [("due", text()), ("remind_at", text())],
    ));
    object([("total", index()), ("tasks", array(entry))])
}

pub(super) fn list_personal_tasks() -> Value {
    let task = object([
        ("id", text()),
        ("title", text()),
        ("done", boolean()),
        ("due", type_or_null("string")),
        ("time", type_or_null("string")),
        ("revision", text()),
    ]);
    object([
        ("total", index()),
        ("tasks", array(task_settings(task))),
        ("lists", texts()),
    ])
}

/// What a personal task carries only when it is set.
fn task_settings(task: Value) -> Value {
    optional(
        task,
        [
            ("list", text()),
            ("priority", choice(&["low", "medium", "high"])),
            tag_list(),
            ("remind", text()),
            ("repeat", choice(&["daily", "weekly", "monthly", "yearly"])),
        ],
    )
}

pub(super) fn reschedule_personal_task() -> Value {
    let success = object([
        ("outcome", choice(&["applied"])),
        ("id", text()),
        ("revision", text()),
        ("base", text()),
        ("noop", boolean()),
    ]);
    let rejected = required(refusal(), [("outcome", choice(&["rejected"]))]);
    alternatives(object([]), [success, rejected])
}

fn personal_task_write() -> Value {
    task_settings(object([
        ("outcome", choice(&["applied"])),
        ("id", text()),
        ("title", text()),
        ("done", boolean()),
        ("due", type_or_null("string")),
        ("time", type_or_null("string")),
        ("revision", text()),
        ("noop", boolean()),
    ]))
}

pub(super) fn create_personal_task() -> Value {
    let rejected = required(refusal(), [("outcome", choice(&["rejected"]))]);
    alternatives(object([]), [personal_task_write(), rejected])
}

pub(super) fn update_personal_task() -> Value {
    let rejected = required(refusal(), [("outcome", choice(&["rejected"]))]);
    alternatives(
        object([]),
        [
            required(personal_task_write(), [("base", text())]),
            rejected,
        ],
    )
}

pub(super) fn list_files() -> Value {
    let file = object([
        ("path", text()),
        ("size", index()),
        ("modified_ms", json!({ "type": "integer" })),
        ("linked_from", array(object(page_ref()))),
    ]);
    object([("total", index()), ("files", array(file))])
}

pub(super) fn read_file() -> Value {
    object([
        ("path", text()),
        ("name", text()),
        ("size", index()),
        ("revision", text()),
        ("binary", boolean()),
        ("content", type_or_null("string")),
    ])
}

pub(super) fn list_agent_changes() -> Value {
    let change = object([
        ("page_id", text()),
        ("path", text()),
        ("title", type_or_null("string")),
        ("t_ms", index()),
        ("time", text()),
        ("writer", text()),
        ("kind", text()),
        ("from", type_or_null("string")),
        ("to", type_or_null("string")),
    ]);
    object([("total", index()), ("changes", array(change))])
}

pub(super) fn list_conflicts() -> Value {
    let conflict = object([
        ("path", text()),
        ("of", type_or_null("string")),
        ("page_id", type_or_null("string")),
        ("title", type_or_null("string")),
    ]);
    object([("conflicts", array(conflict))])
}

pub(super) fn sync_status() -> Value {
    object([
        ("hold", nullable(hold_status())),
        ("configured", boolean()),
        ("device", type_or_null("string")),
        ("synced", boolean()),
        ("seq", index()),
        ("pending", index()),
    ])
}

fn not_written() -> Value {
    object([
        ("path", text()),
        ("code", type_or_null("string")),
        ("message", type_or_null("string")),
    ])
}

pub(super) fn update_page_settings() -> Value {
    write_outcome(optional(
        object([]),
        [
            ("reordered", array(written_page())),
            ("not_reordered", array(not_written())),
        ],
    ))
}

fn written_page() -> Value {
    object([("id", text()), ("path", text()), ("revision", text())])
}

/// The reply of `move_page` and `rename_page`: `previous` is `moved_from` or `renamed_from`.
fn restructure(previous: &'static str) -> Value {
    write_outcome(optional(
        object([(previous, text()), ("retargeted", array(written_page()))]),
        [
            ("reordered", array(written_page())),
            ("not_retargeted", array(not_written())),
        ],
    ))
}

pub(super) fn move_page() -> Value {
    restructure("moved_from")
}

pub(super) fn rename_page() -> Value {
    restructure("renamed_from")
}

pub(super) fn untrash_page() -> Value {
    let subpage = object([("id", text()), ("path", text())]);
    write_outcome(object([
        ("restored_from", text()),
        ("subpages", array(subpage)),
    ]))
}

pub(super) fn list_templates() -> Value {
    let entry = required(page_fields(), [("template_for", type_or_null("string"))]);
    object([("templates", array(entry))])
}

pub(super) fn apply_template() -> Value {
    // Section 4.29: an applied reply names the root and the revisions written, and carries none of
    // the base, noop, cleared and identity fields of the other writes. A copy cannot conflict.
    let applied = optional(
        object([
            ("outcome", choice(&["applied", "merged"])),
            ("id", text()),
            ("path", text()),
            ("revision", text()),
            ("revisions", dynamic_map(text())),
        ]),
        [("warnings", texts())],
    );
    let rejected = required(error_message(), [("outcome", choice(&["rejected"]))]);
    alternatives(object([]), [applied, rejected])
}
