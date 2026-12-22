//! `basa skill print|install`: the skill that teaches a coding agent the commands and tools. The
//! text and the places it goes are [`crate::guide`]'s.

use super::Executed;
use crate::door::replies::Failure;
use basa_core::ops::RejectCode;
use serde_json::json;

const USAGE: &str =
    "usage: basa skill print | basa skill install [--to claude|codex|agents|<dir>] [--force]";

pub(super) fn run(words: &[String]) -> Result<Executed, Failure> {
    match words.first().map(String::as_str) {
        Some("print") if words.len() == 1 => Ok(Executed::Text(crate::guide::SKILL.to_string())),
        Some("install") => install(&words[1..]),
        _ => Err(Failure::bad_argument("command", USAGE)),
    }
}

fn install(words: &[String]) -> Result<Executed, Failure> {
    let (mut to, mut force) = (None, false);
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--force" => force = true,
            "--to" if to.is_none() => {
                to = Some(
                    words
                        .next()
                        .filter(|value| !value.is_empty() && !value.starts_with("--"))
                        .ok_or_else(|| Failure::bad_argument("to", "--to needs a value"))?,
                );
            }
            _ => return Err(Failure::bad_argument("positional", USAGE)),
        }
    }
    let to = to.map_or("claude", String::as_str);
    let (path, result) = crate::guide::install_skill(to, force)
        .map_err(|error| Failure::new(RejectCode::Io, "skill", error.to_string()))?;
    let mut reply = json!({ "path": path.display().to_string(), "result": result });
    if result == "kept" {
        reply["hint"] =
            json!("This copy was edited, so it was left alone. Pass --force to replace it.");
    }
    Ok(Executed::Reply(reply))
}
