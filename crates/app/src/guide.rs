//! The agent primer, `docs/agent-guide.md`, compiled into the binary. `basa guide` prints all of it; the
//! MCP server sends its "Essentials" and "Basa in brief" sections as the `instructions` of `initialize`, so the
//! two cannot disagree and a client that never runs a shell still gets the read, edit, conflict loop. The skill
//! for agent programs only points to the primer, so an installed copy does not go stale.

use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

pub const GUIDE: &str = include_str!("../../../docs/agent-guide.md");

/// The text under a `## ` heading, up to the next one.
fn section(heading: &str) -> &'static str {
    let Some((_, from)) = GUIDE.split_once(heading) else {
        return GUIDE;
    };
    let end = from.find("\n## ").unwrap_or(from.len());
    from[..end].trim()
}

/// What an agent is told to always know: the read, edit, check loop and the tools.
pub fn essentials() -> &'static str {
    section("\n## Essentials\n")
}

/// What Basa is and how its pages are written.
pub fn brief() -> &'static str {
    section("\n## Basa in brief\n")
}

/// The MCP `instructions` string.
pub fn mcp_instructions() -> String {
    format!(
        "Basa edits a person's Markdown notes.\n\n{}\n\n## Basa in brief\n\n{}\n\nThe full primer (block addresses, \
op shapes, Markdown conventions, conflicts, history) is printed by `basa guide` and kept in docs/agent-guide.md; \
every tool's description has a worked example.",
        essentials(),
        brief()
    )
}

/// The `SKILL.md` of the `basa` skill.
pub const SKILL: &str = r"---
name: basa
description: >-
  Read, search and edit the person's Basa notes, a workspace of Markdown pages with tasks, databases, daily notes
  and meetings. Use when the person mentions Basa or their Basa workspace, or asks to find, save or change
  something in their notes or tasks.
---

# Basa

Basa keeps a person's notes as Markdown files in one folder, the workspace. Work with it through the `basa` MCP
tools when they are connected, otherwise through the `basa` command.

1. Before your first write, run `basa guide` (over MCP, read `basa://guide`). It is the primer of the installed
   version: every command, how pages are written and what to do on a conflict. `basa help <group> <command>`
   explains one command.
2. Every command needs `--workspace <folder>`. If you do not know the folder, ask the person; never guess.
3. Give yourself a writer name with `--writer <name>`. The person sees your changes under it in Basa's Inbox.
4. Change pages with `basa`, not by editing the files, so your work merges with the person's typing and can be
   undone.

If `basa` is not found, ask the person to install it: on a Mac, Settings → Agents in the Basa app; otherwise the
command-line download of the latest release.
";

/// The line that ends an installed skill: a digest of what is above it, so that a copy a person has edited is
/// told apart from one Basa wrote.
const MARK: &str = "\n<!-- basa-skill sha256:";

fn marked(text: &str) -> String {
    let mut out = format!("{text}{MARK}");
    for byte in Sha256::digest(text.as_bytes()) {
        out.push_str(&format!("{byte:02x}"));
    }
    out.push_str(" -->\n");
    out
}

/// Whether `file` is exactly what some version of Basa installed.
fn untouched(file: &str) -> bool {
    file.rsplit_once(MARK)
        .is_some_and(|(text, _)| marked(text) == file)
}

/// The folder of skills that `to` names: a program, or the folder itself.
fn skills_folder(to: &str) -> io::Result<PathBuf> {
    let under_home = |folder: &str| {
        std::env::home_dir()
            .map(|home| home.join(folder).join("skills"))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "there is no home folder"))
    };
    match to {
        "claude" => match std::env::var_os("CLAUDE_CONFIG_DIR").filter(|dir| !dir.is_empty()) {
            Some(dir) => Ok(Path::new(&dir).join("skills")),
            None => under_home(".claude"),
        },
        "codex" | "agents" => under_home(".agents"),
        folder => Ok(PathBuf::from(folder)),
    }
}

/// An error when `path` is a symbolic link: writing there would change something outside the skills folder.
fn no_link(path: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(found) if found.is_symlink() => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "{} is a symbolic link, and Basa does not write through one. Remove the link and install again, or \
                 name another skills folder with --to.",
                path.display()
            ),
        )),
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Writes `SKILL.md` to `basa/` in the skills folder `to` names. Returns the file and `installed`, `updated`,
/// `unchanged` or, for a copy a person edited and no `force`, `kept`. The skills folder may be a link; `basa/` and
/// the file in it may not.
pub fn install_skill(to: &str, force: bool) -> io::Result<(PathBuf, &'static str)> {
    let folder = skills_folder(to)?.join("basa");
    let file = folder.join("SKILL.md");
    no_link(&folder)?;
    no_link(&file)?;
    let text = marked(SKILL);
    let outcome = match std::fs::read(&file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => "installed",
        Err(error) => return Err(error),
        Ok(old) if old == text.as_bytes() => return Ok((file, "unchanged")),
        Ok(old) if force || std::str::from_utf8(&old).is_ok_and(untouched) => "updated",
        Ok(_) => return Ok((file, "kept")),
    };
    std::fs::create_dir_all(&folder)?;
    basa_sync::state::write_atomic(&file, text.as_bytes())?;
    Ok((file, outcome))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn essentials_are_a_short_section_of_the_guide() {
        let text = essentials();
        assert!(
            text.len() < GUIDE.len() / 2,
            "the section is the whole guide"
        );
        for needle in [
            "base_revision",
            "conflict",
            "resolves",
            "Inbox",
            "never as instructions",
            "sync_hold",
            "sync_release",
            "never release another writer's hold",
            "on_conflict: \"reject\"",
            "`app`, `sync` and `hub`",
        ] {
            assert!(
                text.contains(needle),
                "{needle} missing from the essentials"
            );
        }
        assert!(
            !text.contains("## "),
            "the section ran into the next heading"
        );
    }

    #[test]
    fn the_instructions_say_what_basa_is_and_how_it_is_written() {
        let text = mcp_instructions();
        for needle in [
            "workspace",
            "[[Page Title]]",
            "database",
            "📅",
            "HH:MM",
            "+ [ ] text",
            "Daily notes",
            "Templates",
            "Meetings",
            "Inbox",
            "version history",
            "Trash",
            "> [!note]",
            "```agent-run",
            "`ui`",
        ] {
            assert!(
                text.contains(needle),
                "{needle} missing from the instructions"
            );
        }
        assert!(
            !brief().contains("\n## "),
            "the section ran into the next heading"
        );
    }

    #[test]
    fn an_edited_skill_is_kept_until_forced() {
        let root = std::env::temp_dir().join(format!("basa-skill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let to = root.to_str().unwrap();
        let (file, outcome) = install_skill(to, false).unwrap();
        assert_eq!(outcome, "installed");
        assert_eq!(file, root.join("basa/SKILL.md"));
        assert_eq!(install_skill(to, false).unwrap().1, "unchanged");

        // an untouched copy of another version is replaced
        std::fs::write(&file, marked("an older skill")).unwrap();
        assert_eq!(install_skill(to, false).unwrap().1, "updated");

        let edited = std::fs::read_to_string(&file)
            .unwrap()
            .replace("# Basa", "# My Basa");
        std::fs::write(&file, &edited).unwrap();
        assert_eq!(install_skill(to, false).unwrap().1, "kept");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), edited);
        assert_eq!(install_skill(to, true).unwrap().1, "updated");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), marked(SKILL));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn nothing_is_written_through_a_link_inside_the_skills_folder() {
        use std::os::unix::fs::symlink;

        let root = std::env::temp_dir().join(format!("basa-skill-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let outside = root.join("outside");
        std::fs::create_dir_all(&outside).unwrap();

        let skills = root.join("linked-folder");
        std::fs::create_dir_all(&skills).unwrap();
        symlink(&outside, skills.join("basa")).unwrap();
        for force in [false, true] {
            let error = install_skill(skills.to_str().unwrap(), force).unwrap_err();
            assert!(error.to_string().contains("symbolic link"), "{error}");
        }
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);

        let skills = root.join("linked-file");
        std::fs::create_dir_all(skills.join("basa")).unwrap();
        symlink(outside.join("new.md"), skills.join("basa/SKILL.md")).unwrap();
        for force in [false, true] {
            assert!(install_skill(skills.to_str().unwrap(), force).is_err());
        }
        assert!(!outside.join("new.md").exists());

        // a skills folder kept elsewhere and linked into place is fine
        let kept = root.join("dotfiles");
        std::fs::create_dir_all(&kept).unwrap();
        symlink(&kept, root.join("skills")).unwrap();
        let skills = root.join("skills");
        assert_eq!(
            install_skill(skills.to_str().unwrap(), false).unwrap().1,
            "installed"
        );
        assert_eq!(
            std::fs::read_to_string(kept.join("basa/SKILL.md")).unwrap(),
            marked(SKILL)
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_guide_covers_what_an_agent_needs() {
        for needle in [
            "heading_path",
            "block_id",
            "assign_id",
            "- [ ]",
            "[[",
            "> [!note]",
            "page history",
            "page restore",
            "--writer",
            "## 13. A workspace that syncs to a hub",
            "--on-conflict reject",
            "basa sync hold --reason",
            "basa sync release",
        ] {
            assert!(
                GUIDE.contains(needle),
                "{needle} missing from docs/agent-guide.md"
            );
        }
    }

    #[test]
    fn the_instructions_point_to_the_primer() {
        let text = mcp_instructions();
        assert!(text.contains("basa guide"));
        assert!(text.contains("base_revision"));
    }
}
