//! `basa link <page> [--markdown]`: the link that opens a page in the Basa app.

use std::path::Path;

use super::Executed;
use super::args::{Globals, RealInput, tool_arguments};
use super::vault_of;
use crate::door::Door;
use crate::door::args::{page_link, validate_args};
use crate::door::replies::Failure;
use crate::door::table::tool_for_command;

pub fn run(words: &[String], globals: &Globals) -> Result<Executed, Failure> {
    let mut page = None;
    let mut markdown = false;
    for word in words {
        match word.as_str() {
            "--markdown" => markdown = true,
            flag if flag.starts_with("--") => {
                return Err(Failure::bad_argument(
                    "flag",
                    format!("unknown flag {flag}"),
                ));
            }
            _ if page.is_none() => page = Some(word.clone()),
            extra => {
                return Err(Failure::bad_argument(
                    "positional",
                    format!("unexpected argument {extra}"),
                ));
            }
        }
    }
    let page =
        page.ok_or_else(|| Failure::bad_argument("page", "usage: basa link <page> [--markdown]"))?;
    let spec = tool_for_command("page", "read").expect("page read is a tool");
    let arguments = tool_arguments(&spec.signature, &[page], &RealInput)?;
    let arguments = validate_args(&spec.signature, &arguments)?;
    let writer = globals.writer.as_deref().unwrap_or("cli");
    let mut door = match Door::open(Path::new(vault_of(globals)?), writer, false) {
        Ok(door) => door,
        Err(reply) => return Ok(Executed::Reply(reply)),
    };
    let reply = door.run(spec, spec.call, arguments);
    let (Some(id), Some(title)) = (reply["id"].as_str(), reply["title"].as_str()) else {
        return Ok(Executed::Reply(reply));
    };
    Ok(Executed::Text(render(id, title, markdown)))
}

fn render(id: &str, title: &str, markdown: bool) -> String {
    let link = page_link(id);
    if markdown {
        let label = title
            .replace('\\', "\\\\")
            .replace('[', "\\[")
            .replace(']', "\\]");
        format!("[{label}]({link})\n")
    } else {
        format!("{link}\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_escapes_the_title() {
        assert_eq!(
            render("k3f9", "A [b]", true),
            "[A \\[b\\]](basa://page/k3f9)\n"
        );
        assert_eq!(render("k3f9", "A", false), "basa://page/k3f9\n");
    }
}
