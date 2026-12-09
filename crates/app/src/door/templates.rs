//! The vault templates, through the same planner and locked copy operation as the editor.

use basa_core::commands::{Command, PageFiles, Planned, plan};
use basa_core::frontmatter::find_key;
use basa_core::model::PageMeta;
use basa_core::ops::{Outcome, RejectCode};
use basa_core::templates::{find_templates_page, list_templates};
use basa_vault::duplicate::{CopyParent, CopyTarget};
use serde_json::{Map, Value, json};

use super::Door;
use super::args::{arg_int, arg_str, now_ms, random_id};
use super::replies::{Failure, code_str, write_failure};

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
        let steps = plan(state, &PageFiles::default(), &command).map_err(|error| {
            Failure::new(
                error.code,
                error.reason().unwrap_or("invalid"),
                &error.message,
            )
        })?;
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
        if !matches!(result.outcome, Outcome::Applied | Outcome::Merged) {
            let code = result.code.unwrap_or(RejectCode::Internal);
            let error = Failure::new(
                code,
                code_str(code),
                result
                    .message
                    .unwrap_or_else(|| "template copy was refused".into()),
            );
            return Ok(write_failure(&error, &result.path, None, None));
        }
        let mut reply = json!({
            "outcome": if result.outcome == Outcome::Merged { "merged" } else { "applied" },
            "id": new_id,
            "path": result.path,
            "revision": result.revisions.get(&new_id),
            "revisions": result.revisions,
        });
        if !result.warnings.is_empty() {
            reply["warnings"] = json!(result.warnings);
        }
        Ok(reply)
    }
}
