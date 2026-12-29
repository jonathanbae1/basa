//! Page-local property edits. The keys returned by the reader are also the only write targets.
use super::{Action, AssistantError, Edit, EditState, Result, Source, text_of};
use crate::{
    journal::unix_ms,
    retrieval::access::ordinary_field,
    session::{PageRef, Vault},
};
use basa_core::commands::{self, Command, PageFile, PageFiles, Planned};
use basa_core::frontmatter::find_key;
use basa_core::model::{DatabaseDef, PropDef, PropType, PropValue};
use basa_core::page_file::{ReadProperty, read_page_text, read_property};
use basa_core::{database, search::fold_text};
use basa_core::{
    envelope,
    frontmatter_patch::patch_frontmatter,
    load::IndexResolver,
    model::{PageId, PageMeta},
    ops::{Change, Revision},
    vault_paths,
};
use serde::Deserialize;
use serde_json::Value;
use serde_json::{Map, json};
use std::collections::BTreeMap;

fn ordinary(value: &Value) -> bool {
    match value {
        Value::Object(_) => false,
        Value::Array(items) => items.iter().all(Value::is_string),
        _ => true,
    }
}

fn exposed(name: &str, value: &Value, schema: Option<&DatabaseDef>) -> bool {
    ordinary_field(name)
        && ordinary(value)
        && !schema.is_some_and(|db| {
            db.properties
                .iter()
                .any(|p| p.name.eq_ignore_ascii_case(name))
        })
}

fn writable(prop: &PropDef) -> bool {
    !prop.is_computed()
        && prop.kind != PropType::Relation
        && ordinary_field(&prop.name)
        && ordinary_field(&prop.id)
}

/// What a row's own file holds in a select column: the value, and the options it names that `prop` does not have. The
/// index takes the name of such an option from the first row that has it, which the caller may not have been given.
fn own_options(prop: &PropDef, fields: Option<&Map<String, Value>>) -> Option<ReadProperty> {
    if !matches!(prop.kind, PropType::Select | PropType::MultiSelect) {
        return None;
    }
    let raw = fields.and_then(|fields| fields.get(find_key(fields, &prop.name)?));
    let mut minted = 0;
    Some(read_property(
        prop,
        raw.unwrap_or(&Value::Null),
        &mut || {
            minted += 1;
            format!("unlisted {minted}")
        },
    ))
}

/// `value` and, for names that are no option of the column, `unlisted`. Those have no id to write them by.
fn tell_options(field: &mut Value, read: ReadProperty) {
    let listed = |id: &String| !read.added.iter().any(|option| option.id == *id);
    let value = match read.value {
        PropValue::Text(id) if !listed(&id) => None,
        PropValue::List(ids) => Some(PropValue::List(ids.into_iter().filter(listed).collect())),
        value => Some(value),
    };
    if let Some(value) = value {
        field["value"] = json!(value);
    }
    if !read.added.is_empty() {
        field["unlisted"] = read.added.into_iter().map(|option| option.name).collect();
    }
}

fn columns(db: &DatabaseDef, row: Option<(&PageMeta, Option<&Map<String, Value>>)>) -> Value {
    db.properties.iter().filter(|p| ordinary_field(&p.name) && ordinary_field(&p.id)).map(|p| {
        let mut field = json!({"key": format!("property:{}", p.id), "name": p.name, "type": p.kind,
            "writable": row.is_some_and(|(r, _)| writable(p) && find_key(&r.extra, &p.name).is_none())});
        if matches!(p.kind, PropType::Select | PropType::MultiSelect) {
            field["options"] = p.options.iter().map(|opt| json!({"id":opt.id,"name":opt.name})).collect();
        }
        if let Some((row, fields)) = row && writable(p) {
            match own_options(p, fields) {
                Some(read) => tell_options(&mut field, read),
                None => field["value"] = json!(row.properties.get(&p.id)),
            }
        }
        field
    }).collect()
}

fn invalid_field() -> AssistantError {
    AssistantError::Refused(
        "Use a writable key from this page and a value of the indicated type.".into(),
    )
}

fn typed(prop: &PropDef, value: &Value) -> Result<PropValue> {
    if !writable(prop) {
        return Err(invalid_field());
    }
    let valid = value.is_null()
        || match prop.kind {
            PropType::Text | PropType::Url | PropType::Select => value.is_string(),
            PropType::Date => value.as_str().is_some_and(basa_core::load::is_valid_date),
            PropType::MultiSelect => value.is_array(),
            PropType::Number => value.is_number(),
            PropType::Checkbox => value.is_boolean(),
            _ => false,
        };
    if !valid {
        return Err(invalid_field());
    }
    let typed = PropValue::deserialize(value).map_err(|_| invalid_field())?;
    let known = |id: &str| prop.options.iter().any(|option| option.id == id);
    match &typed {
        PropValue::Text(id) if prop.kind == PropType::Select && !known(id) => Err(invalid_field()),
        PropValue::List(ids) if ids.iter().any(|id| !known(id)) => Err(invalid_field()),
        _ => Ok(typed),
    }
}

impl Vault {
    /// The frontmatter of a page as its file has it.
    fn own_fields(&self, id: &str) -> Option<&Map<String, Value>> {
        self.index().pages.get(id)?.frontmatter.as_ref()
    }

    fn field_database(&self, page: &PageMeta) -> Option<&PageMeta> {
        self.index()
            .state
            .pages
            .get(page.parent_id.as_ref()?)
            .filter(|p| p.database.is_some())
    }

    /// Do not combine the on-disk revision of a changed database with an older indexed schema.
    fn field_schema_source(&self, page: &PageMeta) -> Result<Option<(String, Revision)>> {
        let Some(db) = self.field_database(page) else {
            return Ok(None);
        };
        let (text, revision) = self.assistant_read(&db.id)?;
        if self.scanned_revision(&db.path) != Some(&revision) {
            return Err(AssistantError::Stale(
                "The database changed. Read the page again.".into(),
            ));
        }
        Ok(Some((text, revision)))
    }

    pub fn assistant_schema_revision(&self, page: &str) -> Result<Option<Revision>> {
        Ok(self
            .field_schema_source(self.editable(page)?)?
            .map(|(_, rev)| rev))
    }

    // The index adds options discovered in sibling rows. They are not part of the schema the
    // person granted us access to, and their generated IDs are not covered by its revision.
    fn field_schema(&self, page: &PageMeta) -> Result<Option<(DatabaseDef, Revision)>> {
        self.field_schema_source(page)?
            .map(|(text, revision)| {
                let db = read_page_text(&text).database.ok_or_else(invalid_field)?;
                Ok((db, revision))
            })
            .transpose()
    }

    /// Search only the accessible rows and visible field values. Use the persisted schema
    /// once, not the index's union of options inferred from other (possibly private) rows.
    pub fn assistant_rows(
        &self,
        id: &str,
        query: &str,
        permits: impl Fn(&str) -> bool,
    ) -> Result<Value> {
        let database = self.editable(id)?;
        let (text, revision) = self.assistant_read(id)?;
        if self.scanned_revision(&database.path) != Some(&revision) {
            return Err(AssistantError::Stale(
                "The database changed. Read it again.".into(),
            ));
        }
        let schema = read_page_text(&text).database.ok_or_else(invalid_field)?;
        let folded = fold_text(query);
        let terms: Vec<_> = folded.split_whitespace().collect();
        let mut rows = Vec::new();
        let mut cut = false;
        let mut unavailable = false;
        for row in database::rows_of(&self.index().state, id) {
            if !permits(&row.id) {
                continue;
            }
            let mut values = Map::new();
            // Dates as their column shows them. They are matched too, and not told: they can lack the year.
            let mut shown = String::new();
            for prop in schema.properties.iter().filter(|p| writable(p)) {
                if row.properties.contains_key(&prop.id) {
                    let display = match own_options(prop, self.own_fields(&row.id)) {
                        Some(read) if !read.added.is_empty() => {
                            let mut prop = prop.clone();
                            prop.options.extend(read.added);
                            database::format_value(Some(&prop), &read.value)
                        }
                        _ => {
                            let value = &row.properties[&prop.id];
                            let text = database::format_value(Some(prop), value);
                            match value {
                                PropValue::Text(day) if prop.kind == PropType::Date => {
                                    shown.push(' ');
                                    shown.push_str(&text);
                                    day.clone()
                                }
                                _ => text,
                            }
                        }
                    };
                    if !display.is_empty() {
                        values.insert(prop.name.clone(), Value::String(display));
                    }
                }
            }
            for (name, value) in &row.extra {
                if exposed(name, value, Some(&schema)) {
                    values.insert(name.clone(), value.clone());
                }
            }
            if !terms.is_empty() {
                let title = fold_text(row.display_title());
                let fields = serde_json::to_string(&values).map_err(|_| invalid_field())?;
                let fields = fold_text(&(fields + &shown));
                if !terms
                    .iter()
                    .all(|term| title.contains(term) || fields.contains(term))
                {
                    continue;
                }
            }
            // Never cite values from a stale or read-only row. Checking after matching
            // avoids reading every Markdown file to find a single indexed record.
            if !self
                .assistant_read(&row.id)
                .is_ok_and(|(_, rev)| self.scanned_revision(&row.path) == Some(&rev))
            {
                unavailable = true;
                continue;
            }
            if rows.len() == 12 {
                cut = true;
                break;
            }
            rows.push(json!({"id":row.id,"title":row.display_title(),"fields":values}));
        }
        Ok(json!({"database":id,"rows":rows,"cut":cut,"unavailable":unavailable}))
    }

    pub fn assistant_fields(&self, page: &str) -> Result<Value> {
        let meta = self.editable(page)?;
        let (text, revision) = self.assistant_read(page)?;
        if self.scanned_revision(&meta.path) != Some(&revision) {
            return Err(AssistantError::Stale(
                "The page changed. Read it again.".into(),
            ));
        }
        let parent = self.field_schema(meta)?;
        let schema = parent.as_ref().map(|(db, _)| db);
        let properties: Value = meta
            .extra
            .iter()
            .filter(|(k, v)| exposed(k, v, schema))
            .map(|(k, v)| json!({"key":format!("extra:{k}"),"name":k,"value":v,"writable":true}))
            .collect();
        let mut result = Value::Object(Map::new());
        result["properties"] = properties;
        if meta.database.is_some() {
            let db = read_page_text(&text).database.ok_or_else(invalid_field)?;
            result["schema"] = columns(&db, None);
        }
        if let Some(db) = schema {
            result["row"] = columns(db, Some((meta, self.own_fields(page))));
        }
        Ok(result)
    }

    pub fn propose_fields(
        &mut self,
        page: &PageId,
        before: &str,
        values: &Value,
        source: Source,
    ) -> Result<Edit> {
        let values = values
            .as_object()
            .filter(|m| !m.is_empty())
            .ok_or_else(invalid_field)?;
        let meta = self.editable(page)?;
        let read = self.read_page(&PageRef::Id(page.clone()))?;
        if read.read_only.is_some() {
            return Err(AssistantError::Refused("This page is read-only.".into()));
        }
        if read.bytes != before.as_bytes()
            || self.scanned_revision(&meta.path) != Some(&read.revision)
        {
            return Err(AssistantError::Stale(
                "The page changed. Read it again.".into(),
            ));
        }
        let (db, schema) = self.field_schema(meta)?.unzip();
        let db = db.as_ref();
        let mut extra = Map::new();
        let mut properties = BTreeMap::new();
        let mut names = BTreeMap::new();
        for (key, value) in values {
            if let Some(name) = key.strip_prefix("extra:") {
                let old = meta.extra.get(name).ok_or_else(invalid_field)?;
                if !exposed(name, old, db) || !ordinary(value) {
                    return Err(invalid_field());
                }
                extra.insert(name.to_owned(), value.clone());
                names.insert(name, (name, Some(value)));
            } else if let Some(id) = key.strip_prefix("property:") {
                let prop = db
                    .and_then(|db| db.properties.iter().find(|p| p.id == id))
                    .ok_or_else(invalid_field)?;
                if find_key(&meta.extra, &prop.name).is_some() {
                    return Err(AssistantError::Refused(
                        "A frontmatter key conflicts with this column.".into(),
                    ));
                }
                properties.insert(id.to_owned(), typed(prop, value)?);
                // Rows are matched case-insensitively at load time. Preserve the file's spelling.
                let name = prop.name.as_str();
                let actual = read
                    .page
                    .frontmatter
                    .as_ref()
                    .and_then(|raw| find_key(raw, name))
                    .unwrap_or(name);
                names.insert(name, (actual, None));
            } else {
                return Err(invalid_field());
            }
        }
        let command = Command::PageSetFields {
            id: page.clone(),
            properties: (!properties.is_empty()).then_some(properties),
            extra: (!extra.is_empty()).then_some(extra),
            now: unix_ms() as f64,
        };
        let file = PageFile {
            path: meta.path.clone(),
            revision: read.revision.clone(),
            bytes: read.bytes,
        };
        let files = PageFiles {
            files: BTreeMap::from([(page.clone(), file)]),
        };
        let mut plan = commands::plan(&self.index().state, &files, &command)
            .map_err(|e| AssistantError::Refused(e.message))?;
        let Some(Planned::Write(write)) = plan.pop() else {
            return Err(invalid_field());
        };
        let Change::FrontmatterPatch { mut set } = write.change else {
            return Err(invalid_field());
        };
        // PageSetFields plans a replacement. Only take the requested entries, never its implicit
        // deletions of other columns or rewrites of unrelated, possibly private frontmatter.
        let mut patch = Map::new();
        for (name, (actual, requested)) in names {
            let value = set.remove(name).ok_or_else(invalid_field)?;
            if requested.is_some_and(|v| v != &value) {
                return Err(invalid_field());
            }
            patch.insert(actual.to_owned(), value);
        }
        if patch.len() != values.len() {
            return Err(invalid_field());
        }
        let after = text_of(patch_frontmatter(before.as_bytes(), &patch).bytes)?;
        if after == before {
            return Err(AssistantError::Refused(
                "The change leaves the page as it is.".into(),
            ));
        }
        let parsed = envelope::parse_page(
            after.as_bytes(),
            &IndexResolver::new(self.index(), vault_paths::dirname(&meta.path)),
            envelope::LIMITS,
        );
        if parsed.read_only.is_some() {
            return Err(AssistantError::Refused(
                "The changed page could no longer be edited.".into(),
            ));
        }
        let mut edit = self.new_edit(page.clone(), meta.display_title().to_owned(), source)?;
        edit.action = Some(Action::Properties { schema });
        edit.old_revision = Some(read.revision);
        before.clone_into(&mut edit.before);
        edit.after = after;
        self.save_proposal(edit)
    }

    pub(super) fn fields_problem(&self, edit: &Edit) -> Result<Option<String>> {
        let Some(Action::Properties { schema }) = &edit.action else {
            return Err(invalid_field());
        };
        let expected = match edit.state {
            EditState::Proposed => &edit.old_revision,
            EditState::Applied => &edit.new_revision,
            EditState::Applying | EditState::Undoing | EditState::Undone => return Ok(None),
        };
        let check = || -> Result<Option<String>> {
            let (_, current) = self.assistant_read(&edit.page_id)?;
            if expected.as_ref() != Some(&current) {
                return Ok(Some(
                    "The page has changed since this edit. Read it again.".into(),
                ));
            }
            if &self.assistant_schema_revision(&edit.page_id)? != schema {
                return Ok(Some(
                    "The database has changed since this edit. Read the page again.".into(),
                ));
            }
            Ok(None)
        };
        match check() {
            Err(AssistantError::Stale(message) | AssistantError::Refused(message)) => {
                Ok(Some(message))
            }
            result => result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::Origin;
    use crate::session::OpenOptions;
    use std::fs;

    const DB: &str = "---\nid: db\nkind: database\ndatabase:\n  properties:\n    - {id: points, name: Points, type: number}\n    - {id: state, name: Status, type: select, options: [{id: todo, name: Todo, color: blue}]}\n    - {id: calc, name: Total, type: formula, formula: privateFormula}\n    - {id: links, name: Related, type: relation}\n    - {id: run, name: Repeat, type: text}\n  views: []\n---\nPrivate database body\n";
    const ROW: &str = "---\nid: row\npoints: 3\nStatus: Todo\nRegion: East\nrepeat-last: 2026-01-01\ncollaborators: [privatePerson]\n---\nBody\n";

    fn fixture() -> (tempfile::TempDir, Vault) {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("vault");
        fs::create_dir_all(dir.join("Work")).unwrap();
        fs::write(dir.join("Work.md"), DB).unwrap();
        fs::write(dir.join("Work/Item.md"), ROW).unwrap();
        fs::write(
            dir.join("Work/Other.md"),
            "---\nid: other\nStatus: privateSibling\n---\n",
        )
        .unwrap();
        let vault = Vault::open(
            &dir,
            OpenOptions {
                state_root: Some(root.path().join("state")),
            },
        )
        .unwrap();
        (root, vault)
    }

    fn source() -> Source {
        Source {
            turn: None,
            origin: Origin::Conversation,
            model: "test".into(),
            summary: "Set fields".into(),
        }
    }

    #[test]
    fn mixed_patch_preserves_spelling_unrequested_columns_and_internal_state() {
        let (_root, mut vault) = fixture();
        let row = "row".to_owned();
        let fields = vault.assistant_fields(&row).unwrap();
        assert_eq!(
            fields["properties"],
            json!([{"key":"extra:Region","name":"Region","value":"East","writable":true}])
        );
        assert_eq!(fields["row"][0]["value"], json!(3.0));
        assert_eq!(fields["row"][1]["value"], "todo");
        assert!(!fields.to_string().contains("private"));
        let database = vault.assistant_fields("db").unwrap();
        assert_eq!(database["schema"][0]["writable"], false);
        assert!(!database.to_string().contains("private"));
        let edit = vault
            .propose_fields(
                &row,
                ROW,
                &json!({"extra:Region":"West","property:points":4}),
                source(),
            )
            .unwrap();
        let parsed = basa_core::frontmatter::split_frontmatter(&edit.after);
        let data = parsed.data.unwrap();
        assert_eq!(data["points"].as_f64(), Some(4.0));
        assert!(!data.contains_key("Points"));
        assert_eq!(data["Region"], "West");
        assert_eq!(data["Status"], "Todo");
        assert_eq!(data["collaborators"], json!(["privatePerson"]));
        assert_eq!(parsed.body, "Body\n");
        assert_eq!(vault.assistant_read(&row).unwrap().0, ROW);
        assert_eq!(vault.fields_problem(&edit).unwrap(), None);
    }

    #[test]
    fn a_name_that_is_no_option_is_told_as_the_row_has_it_and_cannot_be_written() {
        let (root, _) = fixture();
        let dir = root.path().join("vault/Work");
        let db = DB.replace(
            "    - {id: calc,",
            "    - {id: kinds, name: Kinds, type: multiSelect, options: [{id: k1, name: Boat, color: blue}]}\n    - {id: calc,",
        );
        fs::write(root.path().join("vault/Work.md"), db).unwrap();
        // Read before the others, in other letters.
        fs::write(
            dir.join("A.md"),
            "---\nid: a\nStatus: vip\nKinds: [wALK]\n---\n",
        )
        .unwrap();
        fs::write(
            dir.join("V.md"),
            "---\nid: v\nStatus: VIP\nKinds: [Walk, boat]\n---\n",
        )
        .unwrap();
        fs::write(
            dir.join("W.md"),
            "---\nid: w\nStatus: todo\nKinds: [Walk]\n---\n",
        )
        .unwrap();
        let mut vault = Vault::open(
            &root.path().join("vault"),
            OpenOptions {
                state_root: Some(root.path().join("state")),
            },
        )
        .unwrap();
        let field = |vault: &Vault, page: &str, key: &str| {
            let fields = vault.assistant_fields(page).unwrap();
            let row = fields["row"].as_array().unwrap();
            let found = row.iter().find(|field| field["key"] == key).unwrap();
            (found.get("value").cloned(), found.get("unlisted").cloned())
        };
        assert_eq!(
            field(&vault, "v", "property:state"),
            (None, Some(json!(["VIP"])))
        );
        assert_eq!(
            field(&vault, "v", "property:kinds"),
            (Some(json!(["k1"])), Some(json!(["Walk"])))
        );
        assert_eq!(
            field(&vault, "w", "property:state"),
            (Some(json!("todo")), None)
        );
        assert_eq!(
            field(&vault, "w", "property:kinds"),
            (Some(json!([])), Some(json!(["Walk"])))
        );
        assert_eq!(
            field(&vault, "other", "property:kinds"),
            (Some(json!(null)), None)
        );

        let rows = vault
            .assistant_rows("db", "vip", |id| id == "v" || id == "w")
            .unwrap();
        assert_eq!(
            rows["rows"],
            json!([{"id":"v","title":"V","fields":{"Status":"VIP","Kinds":"Walk, Boat"}}])
        );
        let text = fs::read_to_string(dir.join("V.md")).unwrap();
        for values in [
            json!({"property:state":"VIP"}),
            json!({"property:state":"unlisted 1"}),
            json!({"property:kinds":["k1","Walk"]}),
        ] {
            assert!(
                vault
                    .propose_fields(&"v".to_owned(), &text, &values, source())
                    .is_err()
            );
        }
    }

    #[test]
    fn rejects_private_computed_indirect_and_mistyped_fields() {
        let (_root, mut vault) = fixture();
        let row = "row".to_owned();
        for invalid in [
            json!({"extra:id":"another"}),
            json!({"extra:repeat-last":null}),
            json!({"extra:collaborators":["someone"]}),
            json!({"extra:Points":5}),
            json!({"property:calc":null}),
            json!({"property:run":"daily"}),
            json!({"property:links":["db"]}),
            json!({"property:points":"5"}),
            json!({"property:state":"unknown"}),
            json!({"extra:Region":{"key":"nested"}}),
        ] {
            assert!(
                vault.propose_fields(&row, ROW, &invalid, source()).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn schema_must_still_match_even_if_the_row_is_unchanged() {
        let (root, mut vault) = fixture();
        let row = "row".to_owned();
        let edit = vault
            .propose_fields(&row, ROW, &json!({"property:points":null}), source())
            .unwrap();
        fs::write(
            root.path().join("vault/Work.md"),
            DB.replace("Points", "Cost"),
        )
        .unwrap();
        assert!(vault.fields_problem(&edit).unwrap().is_some());
        assert!(
            vault
                .propose_fields(&row, ROW, &json!({"property:points":2}), source())
                .is_err()
        );
    }
}
