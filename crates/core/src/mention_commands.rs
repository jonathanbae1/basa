//! `page.linkMention`: one unlinked mention of a page, as `links::unlinked_mentions` located it, becomes a page link.

use crate::commands::{
    Command, PageFiles, Planned, invalid, parse_writable_with, require_file, require_page, write,
};
use crate::envelope::{LIMITS, SpanKind, parse_page};
use crate::links::{TitleMatcher, mention_text};
use crate::markdown::Resolver;
use crate::model::{PageId, WorkspaceState};
use crate::ops::{Change, Rejection};
use crate::search::{fold_text, resolve_link_target};
use crate::tree::{Pages, live_pages};

/// Resolves a page link by the titles of the workspace's pages. The vault's own index also resolves by path and file
/// name, so a host that writes the link checks that it reaches the page as well.
struct TitleResolver<'a>(&'a WorkspaceState);

impl Resolver for TitleResolver<'_> {
    fn resolve_page(&self, target: &str) -> Option<PageId> {
        resolve_link_target(self.0, target)
    }
}

fn stale() -> Rejection {
    invalid(
        "stale_mention",
        "the text is no longer a mention of the page at that place",
    )
}

/// The byte offset of the `chars`-th character of `text`, or of its end.
fn byte_at(text: &str, chars: usize) -> Option<usize> {
    text.char_indices()
        .map(|(offset, _)| offset)
        .chain(std::iter::once(text.len()))
        .nth(chars)
}

fn covered(ranges: &[(usize, usize)], (from, to): (usize, usize)) -> bool {
    ranges
        .iter()
        .any(|&(start, end)| start <= from && to <= end)
}

pub(crate) fn plan(
    state: &WorkspaceState,
    files: &PageFiles,
    command: &Command,
) -> Option<Result<Vec<Planned>, Rejection>> {
    let Command::PageLinkMention {
        page_id,
        target_id,
        block,
        from,
        to,
        text,
        ..
    } = command
    else {
        return None;
    };
    Some((|| {
        if page_id == target_id {
            return Err(invalid("self_link", "a page does not mention itself"));
        }
        let source = require_page(&state.pages, page_id)?;
        let target = require_page(&state.pages, target_id)?;
        if source.trashed_at.is_some() || target.trashed_at.is_some() {
            return Err(invalid("in_trash", "the page is in the trash"));
        }
        let title = target.display_title();
        let folded = fold_text(title);
        if live_pages(&state.pages)
            .into_iter()
            .any(|other| other.id != *target_id && fold_text(other.display_title()) == folded)
        {
            return Err(invalid(
                "ambiguous_title",
                "another page has the same title, so a link by title would not name this page",
            ));
        }
        let matcher = TitleMatcher::new(title)
            .ok_or_else(|| invalid("title_too_short", "the title is too short to be mentioned"))?;
        let file = require_file(files, page_id)?;
        let resolver = TitleResolver(state);
        let before = parse_writable_with(file, &resolver)?;
        let doc = before.doc.as_ref().ok_or_else(stale)?;
        let node = doc.children().get(*block).ok_or_else(stale)?;
        let mention = mention_text(node, target_id);
        let range = byte_at(&mention.text, *from)
            .zip(byte_at(&mention.text, *to))
            .ok_or_else(stale)?;
        if mention.text.get(range.0..range.1) != Some(text.as_str())
            || !matcher
                .mentions(&mention.text, &mention.excluded)
                .any(|found| found == range)
        {
            return Err(stale());
        }
        let span = before
            .spans
            .iter()
            .find(|span| match &span.kind {
                SpanKind::Block(index) => index == block,
                SpanKind::Group(indices) => indices.contains(block),
                _ => false,
            })
            .ok_or_else(stale)?;
        let link = if text == title {
            format!("[[{title}]]")
        } else {
            format!("[[{title}|{text}]]")
        };
        let block_source = std::str::from_utf8(&file.bytes[span.range.clone()])
            .map_err(|_| invalid("not_located", "the block is not valid text"))?;
        // The source of the block is not the text a reader sees (escapes, entities, markup), so each place the
        // text occurs is tried, and the one where the page reads back as the same text with that range linked wins.
        for (offset, _) in block_source.match_indices(text.as_str()) {
            let at = span.range.start + offset;
            let mut bytes = Vec::with_capacity(file.bytes.len() + link.len());
            bytes.extend_from_slice(&file.bytes[..at]);
            bytes.extend_from_slice(link.as_bytes());
            bytes.extend_from_slice(&file.bytes[at + text.len()..]);
            let after = parse_page(&bytes, &resolver, LIMITS);
            let Some(next) = after.doc.as_ref().filter(|_| after.read_only.is_none()) else {
                continue;
            };
            let others_unchanged = next.children().len() == doc.children().len()
                && doc
                    .children()
                    .iter()
                    .zip(next.children())
                    .enumerate()
                    .all(|(index, (old, new))| index == *block || old == new);
            if !others_unchanged {
                continue;
            }
            let linked = mention_text(&next.children()[*block], target_id);
            if linked.text == mention.text
                && covered(&linked.excluded, range)
                && mention
                    .excluded
                    .iter()
                    .all(|&kept| covered(&linked.excluded, kept))
            {
                return Ok(vec![write(file, Change::Replace { bytes })]);
            }
        }
        Err(invalid(
            "not_located",
            "the mention is not plain text of the page source",
        ))
    })())
}

pub(crate) fn reduce(
    pages: &mut Pages,
    command: &Command,
) -> Option<Result<Vec<PageId>, Rejection>> {
    let Command::PageLinkMention {
        page_id,
        target_id,
        now,
        ..
    } = command
    else {
        return None;
    };
    Some((|| {
        require_page(pages, target_id)?;
        require_page(pages, page_id)?;
        pages.get_mut(page_id).unwrap().updated_at = *now;
        Ok(vec![page_id.clone()])
    })())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{PageFile, plan as plan_command, reduce as reduce_commands};
    use crate::links::unlinked_mentions;
    use crate::model::PageMeta;

    fn fixture(title: &str, source: &str) -> (WorkspaceState, PageFiles) {
        let mut state = WorkspaceState::default();
        for (id, title) in [("target", title), ("source", "Source")] {
            let mut page = PageMeta::new(id.into(), None, format!("{id}.md"));
            page.title = title.into();
            state.pages.insert(id.into(), page);
        }
        let doc = parse_page(source.as_bytes(), &TitleResolver(&state), LIMITS)
            .doc
            .unwrap();
        state.docs.insert("source".into(), doc);
        let mut files = PageFiles::default();
        files.files.insert(
            "source".into(),
            PageFile {
                path: "source.md".into(),
                revision: "r1".into(),
                bytes: source.as_bytes().to_vec(),
            },
        );
        (state, files)
    }

    fn command_for(state: &WorkspaceState) -> Command {
        let hits = unlinked_mentions(state, "target", 10);
        let hit = hits.first().expect("a mention");
        Command::PageLinkMention {
            page_id: hit.source.id.clone(),
            target_id: "target".into(),
            block: hit.block,
            from: hit.from,
            to: hit.to,
            text: hit.text.clone(),
            now: 5.0,
        }
    }

    fn written(state: &WorkspaceState, files: &PageFiles, command: &Command) -> String {
        let steps = plan_command(state, files, command).unwrap();
        let [Planned::Write(request)] = steps.as_slice() else {
            panic!("{steps:?}")
        };
        assert_eq!(request.path, "source.md");
        assert_eq!(request.base.as_deref(), Some("r1"));
        let Change::Replace { bytes } = &request.change else {
            panic!("{request:?}")
        };
        String::from_utf8(bytes.clone()).unwrap()
    }

    fn reason(state: &WorkspaceState, files: &PageFiles, command: &Command) -> String {
        plan_command(state, files, command)
            .unwrap_err()
            .reason()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn links_the_located_mention_and_changes_no_other_byte() {
        let source = "---\nid: source\n---\n\n# Head\n\nFirst   paragraph.\r\n\nRead the Note * here\n\n* a\n* b\n";
        let (state, files) = fixture("Note", source);
        let after = written(&state, &files, &command_for(&state));
        assert_eq!(after, source.replace("the Note *", "the [[Note]] *"));
    }

    #[test]
    fn keeps_the_written_case_as_an_alias_and_a_hangul_particle_outside_the_link() {
        let source = "Read the NOTE now.\n";
        let (state, files) = fixture("Note", source);
        assert_eq!(
            written(&state, &files, &command_for(&state)),
            "Read the [[Note|NOTE]] now.\n"
        );
        let source = "- first\n- 이 **페이지는** 좋다\n";
        let (state, files) = fixture("페이지", source);
        assert_eq!(
            written(&state, &files, &command_for(&state)),
            "- first\n- 이 **[[페이지]]는** 좋다\n"
        );
    }

    #[test]
    fn skips_an_occurrence_in_the_source_that_a_reader_does_not_see() {
        let source = "[site](https://Note.example/) is Note.\n";
        let (state, files) = fixture("Note", source);
        assert_eq!(
            written(&state, &files, &command_for(&state)),
            "[site](https://Note.example/) is [[Note]].\n"
        );
    }

    #[test]
    fn refuses_a_view_that_no_longer_matches_the_page() {
        let (state, files) = fixture("Note", "One.\n\nRead Note here.\n");
        let command = command_for(&state);
        let (_, edited) = fixture("Note", "One.\n\nRead Other here.\n");
        assert_eq!(reason(&state, &edited, &command), "stale_mention");
        let (_, moved) = fixture("Note", "One.\n\nRead the Note here.\n");
        assert_eq!(reason(&state, &moved, &command), "stale_mention");
        let (_, shorter) = fixture("Note", "Read Note here.\n");
        assert_eq!(reason(&state, &shorter, &command), "stale_mention");
        let Command::PageLinkMention {
            page_id,
            target_id,
            from,
            to,
            text,
            now,
            ..
        } = command
        else {
            unreachable!()
        };
        let wrong_block = Command::PageLinkMention {
            page_id,
            target_id,
            block: 0,
            from,
            to,
            text,
            now,
        };
        assert_eq!(reason(&state, &files, &wrong_block), "stale_mention");
    }

    #[test]
    fn refuses_text_in_code_or_inside_an_existing_link() {
        let (state, files) = fixture("Note", "Use `Note` and [[Note]].\n\nA Note.\n");
        let hit = command_for(&state);
        let Command::PageLinkMention { block, .. } = hit else {
            unreachable!()
        };
        assert_eq!(block, 1);
        for (from, to) in [(5, 9), (14, 18)] {
            let command = Command::PageLinkMention {
                page_id: "source".into(),
                target_id: "target".into(),
                block: 0,
                from,
                to,
                text: "Note".into(),
                now: 5.0,
            };
            assert_eq!(reason(&state, &files, &command), "stale_mention");
        }
    }

    #[test]
    fn refuses_a_title_another_page_shares() {
        let (mut state, files) = fixture("Note", "Read Note here.\n");
        let mut other = PageMeta::new("a-first".into(), None, "a-first.md".into());
        other.title = "note".into();
        state.pages.insert("a-first".into(), other);
        assert_eq!(
            reason(&state, &files, &command_for(&state)),
            "ambiguous_title"
        );
    }

    #[test]
    fn the_overlay_only_stamps_the_edit_time_of_the_page() {
        let (state, _) = fixture("Note", "Read Note here.\n");
        let overlay = reduce_commands(&state.pages, &[command_for(&state)]).unwrap();
        assert_eq!(overlay["source"].as_ref().unwrap().updated_at, 5.0);
        assert_eq!(overlay.len(), 1);
    }
}
