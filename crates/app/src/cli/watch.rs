//! Stream the same debounced vault change batches used by MCP.

use std::io::{self, Write};
use std::path::Path;
use std::sync::mpsc;

use basa_core::ops::RejectCode;
use basa_vault::base_store::state_dir_for;
use basa_vault::journal::{Classification, Journal};
use basa_vault::paths::{canonical_root, resolve};
use basa_vault::watch::Watcher;
use serde_json::{Value, json};

use crate::door::args::now_ms;
use crate::door::replies::Failure;
use crate::serve::sha256_file;

pub(super) fn run(root: &Path) -> Result<i32, Failure> {
    let root = canonical_root(root).map_err(watch_error)?;
    // Opening the journal does not need an index scan or a write to local state.
    let state = state_dir_for(&root, None).map_err(watch_error)?;
    let journal = Journal::open(&state).map_err(watch_error)?;
    let started = now_ms() as u64;
    let (send, receive) = mpsc::channel();
    let _watcher = Watcher::start(&root, move |batch| {
        let _ = send.send(batch);
    })
    .map_err(watch_error)?;
    eprintln!("basa watch: watching {}", root.display());
    let mut out = io::stdout().lock();
    for batch in receive {
        for report in batch.reports {
            eprintln!("basa watch: watcher: {report:?}");
        }
        let changed: Vec<_> = batch
            .changed
            .iter()
            .map(|path| {
                let revision = resolve(&root, path)
                    .ok()
                    .filter(|absolute| absolute.is_file())
                    .and_then(|absolute| sha256_file(&absolute).ok());
                match revision {
                    Some(revision) => classify(&journal, path, Some(&revision), started),
                    None => json!({"path": path, "class": "unknown"}),
                }
            })
            .collect();
        let removed: Vec<_> = batch
            .removed
            .iter()
            .map(|path| classify(&journal, path, None, started))
            .collect();
        let reply = json!({ "changed": changed, "removed": removed });
        if let Err(error) = writeln!(out, "{reply}").and_then(|()| out.flush()) {
            if error.kind() == io::ErrorKind::BrokenPipe {
                return Ok(0);
            }
            return Err(watch_error(error));
        }
    }
    Err(Failure::new(
        RejectCode::Io,
        "watch",
        "the workspace watcher stopped",
    ))
}

fn classify(journal: &Journal, path: &str, revision: Option<&str>, started: u64) -> Value {
    match journal.classify(path, revision) {
        Ok(Classification::Coordinated(commit)) if commit.t >= started => {
            json!({"path": path, "class": "coordinated", "writer": commit.writer})
        }
        Ok(_) => json!({"path": path, "class": "direct"}),
        Err(error) => {
            eprintln!("basa watch: cannot read the write journal: {error}");
            json!({"path": path, "class": "unknown"})
        }
    }
}

fn watch_error(error: impl std::fmt::Display) -> Failure {
    Failure::new(RejectCode::Io, "watch", format!("watch: {error}"))
}
