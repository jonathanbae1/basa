//! The vault templates, through the same planner and locked copy operation as the editor.

use basa_core::commands::{Command, PageFiles, Planned, plan};
use basa_core::frontmatter::find_key;
use basa_core::model::PageMeta;
use basa_core::ops::{Outcome, RejectCode};
use basa_core::templates::{find_templates_page, list_templates};
use basa_vault::duplicate::{CopyParent, CopyTarget};
use basa_vault::session::RenameOutcome;
use serde_json::{Map, Value, json};

use super::Door;
use super::args::{arg_int, arg_str, now_ms, random_id};
use super::replies::{Failure, code_str, from_rejection, write_failure};

fn template_key(page: &PageMeta) -> Option<&str> {
    find_key(&page.extra, "templateFor")
}

fn template_for(page: &PageMeta) -> Option<&str> {
    page.extra.get(template_key(page)?).and_then(Value::as_str)
}

impl Door {
    pub(super) fn list_templates(&self) -> Value {
        let templates: Vec<_> = list_templates(&self.vault.index().state)
            .into_iter()
            .map(|page| {
                let mut entry = self.page_fields(page);
                entry.insert("template_for".into(), json!(template_for(page)));
                Value::Object(entry)
            })
            .collect();
        json!({ "templates": templates })
    }

    pub(super) fn apply_template(&mut self, args: &Map<String, Value>) -> Value {
        self.create_from_template(args)
            .unwrap_or_else(|failure| write_failure(&failure, "", None, None))
    }

    fn create_from_template(&mut self, args: &Map<String, Value>) -> Result<Value, Failure> {
        let reference = arg_str(args, "template").unwrap_or_default();
        let source = self.lookup(reference, "template")?;
        let state = &self.vault.index().state;
        if find_templates_page(state).is_none_or(|root| source.parent_id.as_ref() != Some(&root.id))
        {
            return Err(
                Failure::invalid("not_template", "choose a template from list_templates")
                    .with("template", reference),
            );
        }
        let source_key = template_key(source).unwrap_or("templateFor").to_owned();
        let mut parent = arg_str(args, "parent")
            .map(|reference| self.lookup(reference, "parent"))
            .transpose()?;
        if let Some(database) = template_for(source) {
            let bound = self.lookup(database, "parent")?;
            if bound.database.is_none() || parent.is_some_and(|page| page.id != bound.id) {
                return Err(Failure::invalid(
                    "template_database",
                    "this template can only make a row of its own database",
                )
                .with("database", database));
            }
            parent = Some(bound);
        }
        let mut id = random_id(16)?;
        while state.pages.contains_key(&id) {
            id = random_id(16)?;
        }
        let command = Command::PageCreateFromTemplate {
            id,
            template_id: source.id.clone(),
            parent_id: parent.map(|page| page.id.clone()),
            now: now_ms(),
            title: arg_str(args, "title").map(str::to_owned),
            tz_offset_minutes: arg_int(args, "tz_offset_minutes").map(|minutes| minutes as i32),
        };
        let steps = plan(state, &PageFiles::default(), &command).map_err(from_rejection)?;
        let Some(Planned::CreateFromTemplate {
            template_id,
            new_id,
            parent_id,
            title,
            values,
        }) = steps.into_iter().next()
        else {
            return Err(Failure::internal(
                "the template planner did not return a copy",
            ));
        };
        let target = CopyTarget::Into {
            parent: parent_id.map_or(CopyParent::Top, CopyParent::Page),
            title,
            fill: Some(values),
            keys: Map::from_iter([(source_key, Value::Null)]),
        };
        let result = self
            .vault
            .copy_page(&template_id, &new_id, &target, &self.writer);
        Ok(copy_reply(&new_id, result))
    }

    pub(super) fn save_template(&mut self, args: &Map<String, Value>) -> Value {
        self.copy_to_templates(args)
            .unwrap_or_else(|failure| write_failure(&failure, "", None, None))
    }

    fn copy_to_templates(&mut self, args: &Map<String, Value>) -> Result<Value, Failure> {
        let page_id = self
            .lookup(arg_str(args, "page").unwrap_or_default(), "page")?
            .id
            .clone();
        let template_for = arg_str(args, "database")
            .map(|database| {
                self.lookup(database, "database")
                    .map(|page| page.id.clone())
            })
            .transpose()?;
        let command = Command::PageSaveAsTemplate {
            page_id,
            id: self.vault.next_page_id(),
            now: now_ms(),
            template_for,
        };
        let steps = plan(&self.vault.index().state, &PageFiles::default(), &command)
            .map_err(from_rejection)?;
        let Some(Planned::SaveAsTemplate {
            id,
            new_id,
            title,
            template_for,
        }) = steps.into_iter().next()
        else {
            return Err(Failure::internal(
                "the template planner did not return a copy",
            ));
        };
        let target = CopyTarget::Into {
            parent: CopyParent::Templates,
            title,
            fill: None,
            keys: Map::from_iter([(
                "templateFor".to_owned(),
                template_for.map_or(Value::Null, Value::String),
            )]),
        };
        let result = self.vault.copy_page(&id, &new_id, &target, &self.writer);
        Ok(copy_reply(&new_id, result))
    }

    pub(super) fn create_template(&mut self, args: &Map<String, Value>) -> Value {
        self.blank_template(args)
            .unwrap_or_else(|failure| write_failure(&failure, "", None, None))
    }

    fn blank_template(&mut self, args: &Map<String, Value>) -> Result<Value, Failure> {
        let template_for = self
            .lookup(arg_str(args, "database").unwrap_or_default(), "database")?
            .id
            .clone();
        let command = Command::PageCreateTemplate {
            id: self.vault.next_page_id(),
            template_for,
            now: now_ms(),
            title: arg_str(args, "title").map(str::to_owned),
        };
        let steps = plan(&self.vault.index().state, &PageFiles::default(), &command)
            .map_err(from_rejection)?;
        let Some(Planned::CreateTemplate {
            new_id,
            title,
            template_for,
        }) = steps.into_iter().next()
        else {
            return Err(Failure::internal(
                "the template planner did not return a page",
            ));
        };
        let result = self
            .vault
            .create_template(&new_id, &title, &template_for, &self.writer);
        Ok(copy_reply(&new_id, result))
    }
}

/// The reply of a call that made the page `new_id`, alone or with subpages: the revision of every page written.
pub(super) fn copy_reply(new_id: &str, result: RenameOutcome) -> Value {
    if !matches!(result.outcome, Outcome::Applied | Outcome::Merged) {
        let code = result.code.unwrap_or(RejectCode::Internal);
        let error = Failure::new(
            code,
            code_str(code),
            result
                .message
                .unwrap_or_else(|| "the copy was refused".into()),
        );
        return write_failure(&error, &result.path, None, None);
    }
    let mut reply = json!({
        "outcome": if result.outcome == Outcome::Merged { "merged" } else { "applied" },
        "id": new_id,
        "path": result.path,
        "revision": result.revisions.get(new_id),
        "revisions": result.revisions,
    });
    if !result.warnings.is_empty() {
        reply["warnings"] = json!(result.warnings);
    }
    reply
}
