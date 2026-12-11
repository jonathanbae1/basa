//! The agent primer, `docs/agent-guide.md`, compiled into the binary. `basa guide` prints all of it; the
//! MCP server sends its "Essentials" section as the `instructions` of `initialize`, so the two
//! cannot disagree and a client that never runs a shell still gets the read, edit, conflict loop.

pub const GUIDE: &str = include_str!("../../../docs/agent-guide.md");

const ESSENTIALS_HEADING: &str = "\n## Essentials\n";

/// The text under the "Essentials" heading, up to the next `## ` heading.
pub fn essentials() -> &'static str {
    let Some((_, from)) = GUIDE.split_once(ESSENTIALS_HEADING) else {
        return GUIDE;
    };
    let end = from.find("\n## ").unwrap_or(from.len());
    from[..end].trim()
}

/// The MCP `instructions` string.
pub fn mcp_instructions() -> String {
    format!(
        "Basa edits a person's Markdown notes.\n\n{}\n\nThe full primer (block addresses, op shapes, Markdown \
conventions, conflicts, history) is printed by `basa guide` and kept in docs/agent-guide.md; every tool's \
description has a worked example.",
        essentials()
    )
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
            "📅",
            "HH:MM",
            "+ [ ] text",
            "[[Page Title]]",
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
            "## 13. A vault that syncs to a hub",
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
