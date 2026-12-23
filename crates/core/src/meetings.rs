//! Meetings. A recorded meeting is an ordinary page: a note under headings, with a task list of
//! actions, and below them the transcript in a toggle titled `Transcript`. A page is recognised by
//! that toggle, never by its title or its folder, so a meeting stays one wherever it is moved.

use crate::envelope::BlockIdx;
use crate::model::{DocNode, PageKind, PageMeta, WorkspaceState};
use crate::tree::is_effectively_trashed;

/// The summary of the toggle that holds a meeting's transcript.
pub const TRANSCRIPT: &str = "Transcript";

/// What a list of meetings shows of one, beside its page.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outline {
    /// The clock of the transcript's last stretch, `m:ss` or `h:mm:ss`: about how long it was.
    pub length: Option<String>,
    /// The tasks of the note, and how many of them are not done.
    pub actions: usize,
    pub open_actions: usize,
}

/// Every meeting of the workspace that is not in the trash, itself or with a page above it.
pub fn meetings(state: &WorkspaceState) -> impl Iterator<Item = (&PageMeta, &DocNode)> {
    state.docs.iter().filter_map(|(id, doc)| {
        if !is_meeting(doc) {
            return None;
        }
        let page = state.pages.get(id)?;
        (page.kind == PageKind::Page && !is_effectively_trashed(&state.pages, id))
            .then_some((page, doc))
    })
}

/// Whether a page's body has the transcript toggle, at its top level.
pub fn is_meeting(doc: &DocNode) -> bool {
    transcript(doc).is_some()
}

/// When the recording started, in milliseconds since 1970, as the page's `meetingStartedMs` says.
pub fn started_ms(page: &PageMeta) -> Option<i64> {
    page.extra
        .get("meetingStartedMs")
        .and_then(serde_json::Value::as_f64)
        .filter(|ms| (0.0..253_402_300_800_000.).contains(ms))
        .map(|ms| ms as i64)
}

/// The local `YYYY-MM-DD HH:MM` a recording's title carries (`Meeting 2026-12-22 14:05`), wherever
/// it stands in the title.
pub fn title_stamp(title: &str) -> Option<&str> {
    const SHAPE: &[u8] = b"0000-00-00 00:00";
    title
        .as_bytes()
        .windows(SHAPE.len())
        .position(|stamp| {
            stamp
                .iter()
                .zip(SHAPE)
                .all(|(byte, expected)| match expected {
                    b'0' => byte.is_ascii_digit(),
                    _ => byte == expected,
                })
        })
        // Every byte of the match is ASCII, so both ends are character boundaries.
        .map(|at| &title[at..at + SHAPE.len()])
}

/// The transcript's position among the page's top-level blocks, and its lines below the summary in order, each with
/// the clock written on it.
pub fn transcript_lines(
    doc: &DocNode,
) -> Option<(BlockIdx, impl Iterator<Item = (Option<&str>, &DocNode)>)> {
    let (block, toggle) = transcript(doc)?;
    let lines = children(toggle).skip(1).flat_map(children);
    Some((block, lines.map(|line| (clock(line), line))))
}

pub fn outline(doc: &DocNode) -> Outline {
    let mut outline = Outline {
        length: transcript_lines(doc).and_then(|(_, lines)| {
            lines
                .filter_map(|(clock, _)| clock)
                .last()
                .map(str::to_owned)
        }),
        ..Outline::default()
    };
    for list in children(doc).filter(|node| node.kind == "taskList") {
        for item in children(list) {
            outline.actions += 1;
            let done = item
                .attrs
                .as_ref()
                .and_then(|attrs| attrs.get("checked")?.as_bool())
                .unwrap_or(false);
            outline.open_actions += usize::from(!done);
        }
    }
    outline
}

fn children(node: &DocNode) -> impl Iterator<Item = &DocNode> {
    node.content.iter().flatten()
}

fn transcript(doc: &DocNode) -> Option<(BlockIdx, &DocNode)> {
    children(doc).enumerate().find(|(_, node)| {
        node.kind == "details"
            && children(node).next().is_some_and(|summary| {
                let text: String = children(summary)
                    .filter_map(|part| part.text.as_deref())
                    .collect();
                text.trim() == TRANSCRIPT
            })
    })
}

/// The bold `m:ss` a stretch of the transcript opens with, before the speaker if one is named.
fn clock(paragraph: &DocNode) -> Option<&str> {
    let first = children(paragraph).next()?;
    if !first.marks.iter().flatten().any(|mark| mark.kind == "bold") {
        return None;
    }
    let bold = first.text.as_deref()?.trim();
    let clock = bold.split_once(' ').map_or(bold, |(clock, _)| clock);
    let mut parts = 0;
    let digits = clock.split(':').all(|part| {
        parts += 1;
        !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())
    });
    (digits && (2..=3).contains(&parts)).then_some(clock)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::{self, Limits, NoResolver};

    fn doc(source: &str) -> DocNode {
        let limits = Limits {
            max_input_bytes: 1 << 20,
        };
        markdown::parse(source, &NoResolver, limits).expect("parses")
    }

    const PAGE: &str = "## Summary\n\nThe beta starts in January.\n\n## Actions\n\n\
- [ ] Sarah: write the invitation\n- [x] Book the room\n\n\
<details>\n<summary>Transcript</summary>\n\n**0:00** We start in January.\n\n**1:05 Sarah** I will write it.\n\n\
A line the person added.\n\n</details>\n";

    #[test]
    fn a_meeting_is_known_by_its_transcript_toggle() {
        let page = doc(PAGE);
        assert!(is_meeting(&page));
        assert_eq!(
            outline(&page),
            Outline {
                length: Some("1:05".into()),
                actions: 2,
                open_actions: 1,
            }
        );
        assert!(!is_meeting(&doc("## Transcript\n\ntext\n")));
        assert!(!is_meeting(&doc(
            "<details>\n<summary>Transcripts</summary>\n\ntext\n\n</details>\n"
        )));
    }

    #[test]
    fn a_title_stamp_is_found_wherever_it_stands() {
        assert_eq!(
            title_stamp("Meeting 2026-12-22 14:05"),
            Some("2026-12-22 14:05")
        );
        assert_eq!(
            title_stamp("회의 - 2026-12-22 14:05 (1)"),
            Some("2026-12-22 14:05")
        );
        assert_eq!(title_stamp("Plan 2026-12-22"), None);
    }
}
