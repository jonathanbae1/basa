//! The `hint` of a reply: one sentence that names the next step for the caller, so an agent that
//! meets an error or a conflict does not have to guess (`spec/AGENT-API.md` section 3.7). A hint is
//! advice only; `code`, `detail.reason` and `outcome` stay the machine-readable answer.

use basa_core::ops::{Outcome, WriteOutcome};
use serde_json::Value;

const FIND_PAGE: &str = "Name a page by its id or by its workspace-relative path ending in .md \
(titles are not accepted). Find the id or path with search_pages (basa search \"<words>\").";

const OPS_SHAPE: &str = "ops is a JSON array of objects, for example \
[{\"op\":\"replace\",\"target\":{\"block_id\":\"a1b2\"},\"markdown\":\"New text\"}]. op is one of replace, \
insert_before, insert_after, delete, append, assign_id; target is a block address copied from read_page \
with format \"blocks\"; markdown is required except for delete and assign_id.";

const REVISION: &str = "A revision is the 64-character lowercase hex SHA-256 that read_page and every \
write reply return as revision (page_history lists older ones). Copy it exactly; do not shorten or invent one. \
A value that starts with part- only names evidence for read_parts: read the page with read_page to edit it.";

fn argument_hint(argument: &str) -> &'static str {
    match argument {
        "page" | "row" | "database" | "parent" | "focus" => FIND_PAGE,
        "base_revision" => {
            "Read the page first (read_page; basa page read <page>) and pass the reply's revision as \
base_revision (--base-revision); after your own successful write, pass the revision of that reply."
        }
        "ops" => OPS_SHAPE,
        a if a.starts_with("ops[") => OPS_SHAPE,
        "format" => {
            "format is markdown (the text) or blocks (each block with its address and block_id; use it \
before editing a block). The command line also accepts tree."
        }
        "content" => {
            "content is Markdown text: --content \"<text>\", --content-file <path>, or --content-file - \
for standard input."
        }
        "properties" => {
            "properties is a JSON object of property name to value, for example \
{\"Status\":\"Applied\",\"Due\":\"2026-12-01\"}; null clears a value."
        }
        "filter" => {
            "filter is a JSON array like [{\"property\":\"Status\",\"op\":\"is\",\"value\":\"Applied\"}]; \
op is contains, notContains, is, isNot, empty, notEmpty, gt, lt, checked or unchecked."
        }
        "sort" => "sort is a JSON array like [{\"property\":\"Date Found\",\"dir\":\"desc\"}].",
        "from" | "to" | "revision" => REVISION,
        "date" => "date is a real calendar date written YYYY-MM-DD, for example 2026-12-01.",
        "vault" => {
            "Pass --workspace <dir>, the folder that holds the Markdown files, for example \
`basa page list --workspace ~/Notes`. If you do not know the folder, ask the person; Basa never guesses it."
        }
        "command" => {
            "basa --help lists the commands; basa help <group> <command> shows the arguments and an \
example of one."
        }
        _ => {
            "basa help <group> <command> lists the arguments of a command with an example (over MCP: \
the tool's inputSchema)."
        }
    }
}

/// The hint of an error reply (`detail` carries `reason` and, for a bad argument, `argument`).
pub fn for_error(code: &str, detail: &Value) -> Option<String> {
    let reason = detail
        .get("reason")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let argument = detail
        .get("argument")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let text: &str = match (code, reason) {
        ("invalid", "bad_argument") => argument_hint(argument),
        ("invalid", "bad_revision") => REVISION,
        ("invalid", "bad_json") => {
            "The value is not valid JSON. Put JSON in single quotes in a shell, or write it to a file \
and pass @path."
        }
        ("invalid", "bad_utf8") => "The file is not UTF-8 text; Basa pages are UTF-8 Markdown.",
        ("invalid", "content_and_ops") => {
            "Send ops for block edits or content to replace the whole body, not both."
        }
        ("invalid", "empty_markdown") => {
            "markdown must not be empty; to remove a block use the delete op."
        }
        ("invalid", "cursor_expired") => {
            "List again without a cursor to start at the oldest retained change."
        }
        ("invalid", "bad_date") => {
            "Use a real calendar date written YYYY-MM-DD, for example 2026-12-01."
        }
        ("invalid", "bad_writer") => {
            "A writer name is 1 to 32 characters of letters, digits, _ and -. It is how the page \
history and the app's Inbox name you."
        }
        ("invalid", "overlapping_ops") => {
            "At most one of replace, delete and assign_id may name a block; merge them into one \
replace, or address different blocks."
        }
        ("invalid", "block_boundary") => {
            "The Markdown would fuse with a neighbouring block (for example a list placed straight \
after another list). Replace the neighbour instead, or put a block of another kind between them."
        }
        ("invalid", "block_id_mismatch") => {
            "A replace keeps the block's own ^id; leave any ^id out of markdown, or give the same one."
        }
        ("invalid", "duplicate_block_id") => {
            "Two blocks would carry the same ^id. Leave ^ids out of new Markdown; assign_id makes \
a unique one."
        }
        ("invalid", "folder_only_page") => {
            "This page is a folder with no file. Trash its subpages one at a time."
        }
        ("invalid", "managed_key") => "id and order are managed by Basa; leave them out.",
        ("invalid", "not_a_database") => {
            "list_rows needs a page whose kind is database; read_page or list_pages shows kind."
        }
        ("invalid", "not_a_row") => {
            "update_row needs a page that is a direct child of a database (a row)."
        }
        ("invalid", "unknown_property") => {
            "Use a property name exactly as list_rows shows it (properties[].name). A row call never adds \
a property; add_property does, for a writer the person granted it."
        }
        ("invalid", "duplicate_property") => {
            "Give each property once: two names in different letter case named the same property."
        }
        ("invalid", "unknown_option") => {
            "Choose one of detail.options. A row call never adds an option; update_property does, for a writer the \
person granted schema changes."
        }
        ("invalid", "ambiguous_match") => {
            "More than one row matches. detail.candidates lists them: pick one, read it with read_page and \
change it with update_row, or match on a property that tells the rows apart."
        }
        ("invalid", "match_conflict") => {
            "An upsert cannot change the value it matches on: a repeat would match nothing and create another \
row. Leave that property (or title) out of the call, or change it with update_row on the row."
        }
        ("invalid", "content_on_update") => {
            "upsert_row writes a body only when it creates the row. Leave content out, or change the body \
with edit_page on the row."
        }
        ("invalid", "bad_value") => {
            "Value by property type: text and url a string; number a number; checkbox true or false; \
date YYYY-MM-DD; select one option name; multiSelect an array of option names; relation an array of \
[[links]]; null clears."
        }
        ("invalid", "computed_property") => return Some(computed_property(detail)),
        ("invalid", "sub_item_cycle") => {
            "A row cannot be its own parent or the parent of one of its parents. Choose a row that is not \
the row or one of its sub-items, or clear the property with null."
        }
        ("invalid", "schema_not_granted") => {
            "Changing a database's schema is the person's to grant, per writer: nothing was written. Ask the \
person to give this writer \"schema\": true in writers.json in Basa's state directory (or to give the hub token the \
schema flag). Values of rows are changed with update_row."
        }
        ("invalid", "convert_value_required") => {
            "Pass convert_value: true to convert every row's value to the new type, or false to change only the \
type and leave the rows' values as they are."
        }
        ("invalid", "property_exists") => {
            "A property of that name is already in the database (letter case ignored). Choose another name, or \
change the existing property with update_property."
        }
        ("invalid", "row_key_exists") => {
            "detail.rows lists rows that already have a frontmatter key of the new name; renaming would \
overwrite it. Choose another name."
        }
        ("not_found", "page") => FIND_PAGE,
        ("not_found", "file") => {
            "list_files (basa file list) shows the paths of the workspace's files."
        }
        ("not_found", "revision") => {
            "That version is not stored (a revision is kept for 30 days after it was handed out). page_history lists \
the versions you can read; read_page with no revision gives the current one."
        }
        ("not_found", "base") => {
            "The page is gone and your base_revision is not stored. Search for the page again, or \
create it."
        }
        ("not_found", "vault") => "--workspace must be an existing folder.",
        ("exists", "name_taken") => {
            "Another page or folder in that folder already has this name. Rename to another title; nothing was changed."
        }
        ("invalid", "not_in_trash") => {
            "The page is not in the trash, so there is nothing to put back."
        }
        ("invalid", "trashed_with_parent") => {
            "This page went to the trash with its parent page. Untrash the parent and this page comes back with it."
        }
        ("invalid", "refused") => {
            "message says why the page cannot be moved or renamed that way (a daily note, the journal, a database \
row, a move into a database, or into the page itself or its own subpages). Nothing was changed."
        }
        ("exists", _) => {
            "A file is already there and create_page never overwrites: read it and edit_page it, or \
choose another title."
        }
        ("address", "block_not_found") => {
            "The address matches no block of your base revision. Read the page again with format \
\"blocks\" and copy a block's address; use that read's revision as base_revision."
        }
        ("address", "ambiguous") => {
            "More than one block matches. Add occurrence (see detail.candidates), or give the block an \
id with assign_id and address it by block_id."
        }
        ("over_limit", "file_too_large") => {
            "Open the file on the device instead; list_files shows each file's size."
        }
        ("over_limit", _) => {
            "Markdown is limited to 4,000,000 bytes per argument and per page file; split the content \
over more pages or blocks."
        }
        ("read_only", _) => {
            "Basa cannot safely edit this page (detail.reason says why). Tell the person; do not \
work around it."
        }
        ("invalid" | "conflict", "revert_conflict") => {
            "Nothing was written: a later edit is in the same place. Compare the versions with page_diff and make the \
change you want with edit_page."
        }
        ("invalid", "revert_of_creation") => {
            "The change created the page, so there is nothing to go back to. trash_page removes the page."
        }
        ("conflict", _) => {
            "Nothing was written and no conflict copy was made (on_conflict reject): the page changed since your \
read and your change overlaps it. Read the page again, decide again from what it says now, and write with the new \
revision. Do not resend the same request."
        }
        ("lock_timeout", "held") => {
            "Sync on this device is held for a job (detail.hold). If the hold is another writer's, do not \
release it: wait until it is gone, or tell the person. When detail.hold.expired is true, only the person \
can release it."
        }
        ("lock_timeout", "cycle_running") => {
            "A sync cycle was running for the whole wait. Nothing was changed; take the hold again."
        }
        ("invalid", "not_supported") => {
            "The hub has no sync hold and no sync of its own. Use the basa process on the device where your job \
writes."
        }
        ("lock_timeout", _) => {
            "Another writer holds the workspace's lock. Nothing was changed; retry in a moment."
        }
        _ => return None,
    };
    Some(text.to_string())
}

/// The hint of a refused write to a property the database computes: the other side of a relation
/// says which property to set, a button says it has no value.
fn computed_property(detail: &Value) -> String {
    let text = |key: &str| detail.get(key).and_then(Value::as_str);
    let name = text("name").unwrap_or("The property");
    if let (Some(property), Some(database)) = (text("forward_property"), text("forward_database")) {
        return format!(
            "{name} is the other side of a relation and is computed from the links; set {property} on rows of {database} instead."
        );
    }
    match text("type") {
        Some("button") => format!(
            "{name} is a button and holds no value; it runs only when someone clicks it in the app."
        ),
        Some("rollup") => format!(
            "{name} is a rollup, computed from the rows its relation leads to; change those rows instead."
        ),
        Some("relation") => format!(
            "{name} is the other side of a relation and is computed from the links; set the relation property that links to this database on the other rows instead."
        ),
        _ => format!("{name} is computed (a formula, created or edited time); leave it out."),
    }
}

/// The hint of a write outcome: what to do after a conflict, a merge or a rejection.
pub fn for_outcome(out: &WriteOutcome) -> Option<String> {
    match out.outcome {
        Outcome::Applied => None,
        Outcome::Merged => Some(
            "The page had changed since your read, and Basa merged your change with the newer one. \
Read the page to see the result; revision is your next base_revision."
                .to_string(),
        ),
        Outcome::Rejected => for_error(
            super::replies::code_str(out.code.unwrap_or(basa_core::ops::RejectCode::Internal)),
            out.detail.as_ref().unwrap_or(&Value::Null),
        ),
        Outcome::Conflict => Some(conflict(out)),
    }
}

fn conflict(out: &WriteOutcome) -> String {
    let Some(info) = &out.conflict else {
        return "Nothing was written: the page is not as the request expected. Read it again."
            .to_string();
    };
    let Some(file) = &info.file else {
        let (done, again) = match out
            .detail
            .as_ref()
            .and_then(|d| d.get("reason"))
            .and_then(Value::as_str)
        {
            Some("stale_move") => ("moved", "move"),
            Some("stale_rename") => ("renamed", "rename"),
            _ => ("trashed", "trash"),
        };
        return format!(
            "The page changed since you read it, so it was not {done}. Read it again and {again} \
it with the new revision if you still want to."
        );
    };
    let folder = out.path.rsplit_once('/').map_or("", |(dir, _)| dir);
    let copy = if folder.is_empty() {
        file.clone()
    } else {
        format!("{folder}/{file}")
    };
    let reason = out
        .detail
        .as_ref()
        .and_then(|d| d.get("reason"))
        .and_then(Value::as_str);
    let cause = if info.base_missing {
        "Your base_revision is no longer stored (or the page was deleted), so the request was kept \
whole."
    } else if reason == Some("ambiguous_alignment") {
        "Repeated identical blocks made the merge unsafe; next time give the block an id with \
assign_id and address it by block_id."
    } else {
        "Someone changed the same block first."
    };
    format!(
        "{cause} Nothing was written; your version is saved in {copy}. Read the page again (page \
read; its revision is the new base), redo your edit against it, and pass resolves [\"{file}\"] to delete \
the copy. Do not retry with the same base_revision."
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::door::args::parse_page_ref;
    use crate::door::replies::Failure;
    use basa_core::ops::{ConflictInfo, RejectCode};
    use serde_json::json;

    fn hint_of(reply: &Value) -> &str {
        reply["hint"]
            .as_str()
            .unwrap_or_else(|| panic!("no hint in {reply}"))
    }

    #[test]
    fn a_title_in_place_of_a_page_says_how_to_find_the_page() {
        let failure = parse_page_ref("Weekly review", "page").unwrap_err();
        let hint = failure.read_reply();
        assert!(hint_of(&hint).contains("basa search"), "{hint}");
        let missing = Failure::new(RejectCode::NotFound, "page", "no page named Plan")
            .with("argument", "page")
            .read_reply();
        assert!(hint_of(&missing).contains("search_pages"));
    }

    #[test]
    fn missing_base_revision_says_where_it_comes_from() {
        let reply = Failure::bad_argument("base_revision", "append_to_page requires base_revision")
            .read_reply();
        let hint = hint_of(&reply);
        assert!(
            hint.contains("read_page") && hint.contains("revision"),
            "{hint}"
        );
    }

    #[test]
    fn bad_ops_show_the_shape_of_an_op() {
        for argument in ["ops", "ops[0]", "ops[2].target"] {
            let reply = Failure::bad_argument(argument, "x").read_reply();
            assert!(hint_of(&reply).contains("\"op\":\"replace\""), "{argument}");
        }
    }

    #[test]
    fn a_conflict_names_the_copy_and_the_next_steps() {
        let mut out = WriteOutcome::rejected("Projects/Plan.md", RejectCode::Internal, "");
        out.outcome = Outcome::Conflict;
        out.code = None;
        out.conflict = Some(ConflictInfo {
            file: Some("Plan (conflict cli 2026-11-12 093015).md".into()),
            base_missing: false,
            regions: vec![],
        });
        let hint = for_outcome(&out).unwrap();
        for needle in [
            "Projects/Plan (conflict cli 2026-11-12 093015).md",
            "Read the page again",
            "resolves",
            "Do not retry with the same base_revision",
        ] {
            assert!(hint.contains(needle), "{needle} missing from {hint}");
        }
        out.conflict.as_mut().unwrap().base_missing = true;
        assert!(for_outcome(&out).unwrap().contains("no longer stored"));
        out.conflict.as_mut().unwrap().file = None;
        assert!(for_outcome(&out).unwrap().contains("not trashed"));
    }

    #[test]
    fn a_merge_is_explained_and_an_applied_write_needs_no_hint() {
        let mut out = WriteOutcome::rejected("a.md", RejectCode::Internal, "");
        out.outcome = Outcome::Merged;
        assert!(for_outcome(&out).unwrap().contains("merged"));
        out.outcome = Outcome::Applied;
        assert!(for_outcome(&out).is_none());
    }

    #[test]
    fn rejections_by_core_rules_name_the_fix() {
        for (code, detail, needle) in [
            (
                "address",
                json!({"reason":"block_not_found"}),
                "format \"blocks\"",
            ),
            ("address", json!({"reason":"ambiguous"}), "occurrence"),
            ("read_only", json!({"reason":"over_limit"}), "person"),
            ("lock_timeout", json!({}), "retry"),
            (
                "invalid",
                json!({"reason":"unknown_option"}),
                "detail.options",
            ),
        ] {
            let hint = for_error(code, &detail).unwrap_or_else(|| panic!("{code} {detail}"));
            assert!(hint.contains(needle), "{needle} missing from {hint}");
        }
        assert!(for_error("internal", &json!({"reason":"internal"})).is_none());
    }
}
