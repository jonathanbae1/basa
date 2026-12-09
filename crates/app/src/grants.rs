//! The person's per-writer grants for the doors that run on this device: the command line and `basa mcp`.
//! They live in `<state root>/writers.json`, outside every vault, beside the state directories (ST-1):
//!
//! ```json
//! { "writers": { "claude": { "schema": true } } }
//! ```
//!
//! No command writes the file and no call can name a grant, so a writer cannot grant itself one by the way it calls
//! Basa: the person edits the file. A missing file grants nothing. A file that cannot be read or parsed is an error
//! naming the file, never a silent "no grant". The hub's door takes its grants from the token instead
//! (`serve/tokens.rs`, `schema`).

use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const FILE: &str = "writers.json";

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct WritersFile {
    #[serde(default)]
    writers: BTreeMap<String, WriterGrants>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct WriterGrants {
    #[serde(default)]
    schema: bool,
}

/// `<state root>/writers.json` for this process (`BASA_STATE_DIR` moves the state root).
pub fn path() -> Result<PathBuf, String> {
    basa_vault::base_store::state_root(None)
        .map(|root| root.join(FILE))
        .map_err(|e| format!("cannot find the Basa state directory for {FILE}: {e}"))
}

/// Whether the person granted `writer` schema changes on this device.
pub fn schema_granted(writer: &str) -> Result<bool, String> {
    schema_granted_in(&path()?, writer)
}

fn schema_granted_in(file: &Path, writer: &str) -> Result<bool, String> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("cannot read {}: {e}", file.display())),
    };
    let parsed: WritersFile =
        serde_json::from_str(&text).map_err(|e| format!("{} is not valid: {e}", file.display()))?;
    Ok(parsed.writers.get(writer).is_some_and(|g| g.schema))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `writers.json` holding `text` in a fresh folder under the system's temp directory.
    fn file_with(label: &str, text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("basa-grants-{label}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join(FILE);
        fs::write(&file, text).unwrap();
        file
    }

    #[test]
    fn only_a_writer_the_file_names_with_schema_true_is_granted() {
        let file = file_with(
            "named",
            r#"{"writers":{"claude":{"schema":true},"agent":{"schema":false},"codex":{}}}"#,
        );
        assert_eq!(schema_granted_in(&file, "claude"), Ok(true));
        assert_eq!(schema_granted_in(&file, "agent"), Ok(false));
        assert_eq!(schema_granted_in(&file, "codex"), Ok(false));
        assert_eq!(schema_granted_in(&file, "cli"), Ok(false));
        assert_eq!(
            schema_granted_in(&file, "Claude"),
            Ok(false),
            "names are exact"
        );
    }

    #[test]
    fn a_missing_file_grants_nothing() {
        let dir = std::env::temp_dir().join(format!("basa-grants-none-{}", std::process::id()));
        assert_eq!(schema_granted_in(&dir.join(FILE), "claude"), Ok(false));
    }

    #[test]
    fn a_broken_or_misspelt_file_is_an_error_not_a_silent_refusal() {
        for (i, text) in [
            "{",
            r#"{"writers":{"claude":{"schemas":true}}}"#,
            r#"{"writer":{}}"#,
            r#"{"writers":{"claude":{"schema":"yes"}}}"#,
        ]
        .into_iter()
        .enumerate()
        {
            let file = file_with(&format!("broken{i}"), text);
            let err = schema_granted_in(&file, "claude").unwrap_err();
            assert!(err.contains(FILE), "{text}: {err}");
        }
    }
}
