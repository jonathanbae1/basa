//! `templates.runDue` against the vault: what `commands::execute` does with the plan of
//! `basa_core::template_commands::run_due`. New in Basa.
//!
//! One step per due template, in order: the page is made from the template (`Vault::copy_page`, subpages first and the
//! page that carries the marker last), then `repeat-last` is written on the template. A step that fails is reported and the
//! others still run, so one broken template does not stop the rest. A page made whose `repeat-last` could not be written is
//! found by its marker the next time, which only writes `repeat-last`.

use std::collections::BTreeMap;

use basa_core::ops::Outcome;
use basa_core::template_commands::RunDue;
use basa_vault::duplicate::{CopyParent, CopyTarget};
use basa_vault::session::Vault;
use serde_json::{Value, json};

use crate::tree_ops;

/// What a run did, as the `repeat` member of the command result: `made` (a page was made), `recorded` (a page that
/// carried the marker already was found, so only `repeat-last` was written), `skipped` (a due template nothing could be made
/// for, with the reason), `failed` (a step the vault refused, with its message) and `repeatOrphans`.
pub(crate) struct Report {
    pub(crate) json: Value,
    /// The message of the first failed step, which makes the whole command fail.
    pub(crate) failure: Option<String>,
}

pub(crate) fn run(
    vault: &mut Vault,
    plan: RunDue,
    write_paths: &mut Vec<String>,
    revisions: &mut BTreeMap<String, String>,
    changed: &mut Vec<String>,
) -> Report {
    let (mut made, mut recorded, mut failed) = (
        Vec::<Value>::new(),
        Vec::<Value>::new(),
        Vec::<Value>::new(),
    );
    let mut failure = None;
    for step in plan.steps {
        let page_id = if let Some(existing) = &step.existing {
            existing.clone()
        } else {
            let new_id = vault.next_page_id();
            let target = CopyTarget::Into {
                parent: step
                    .parent_id
                    .clone()
                    .map_or(CopyParent::Top, CopyParent::Page),
                title: step.title.clone(),
                fill: Some(step.values.clone()),
                keys: step.keys.clone(),
            };
            let outcome = vault.copy_page(&step.template_id, &new_id, &target, "app");
            if let Err(error) =
                tree_ops::settle(vault, &new_id, outcome, write_paths, revisions, changed)
            {
                failure.get_or_insert_with(|| error.clone());
                failed.push(json!({"templateId": step.template_id, "error": error}));
                continue;
            }
            new_id
        };
        let outcome = vault.write(step.last);
        if !matches!(outcome.outcome, Outcome::Applied | Outcome::Merged) {
            let error = outcome
                .message
                .unwrap_or_else(|| format!("repeat-last {:?}", outcome.outcome));
            failure.get_or_insert_with(|| error.clone());
            failed.push(json!({"templateId": step.template_id, "pageId": page_id, "error": error}));
            continue;
        }
        if !outcome.noop {
            write_paths.push(outcome.path);
        }
        if let Some(revision) = outcome.revision {
            revisions.insert(step.template_id.clone(), revision);
        }
        changed.push(step.template_id.clone());
        let entry = json!({"templateId": step.template_id, "pageId": page_id, "period": step.period, "title": step.title});
        if step.existing.is_some() {
            recorded.push(entry);
        } else {
            made.push(entry);
        }
    }
    let skipped: Vec<Value> = plan
        .skipped
        .iter()
        .map(|s| json!({"templateId": s.template_id, "reason": s.reason}))
        .collect();
    let orphans: Vec<Value> = plan
        .orphans
        .iter()
        .map(|o| json!({"templateId": o.template_id, "id": o.id, "path": o.path, "title": o.title}))
        .collect();
    Report {
        json: json!({"made": made, "recorded": recorded, "skipped": skipped, "failed": failed, "repeatOrphans": orphans}),
        failure,
    }
}
