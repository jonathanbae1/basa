//! Each attempt has one producer and any number of polling views. Never mutate an
//! event that a view might already have observed. The reply carries the durable steps.
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiAssistantOutcome {
    Answered,
    NeedsScope,
    NeedsClarification,
    NoMatch,
    Incomplete,
    Review,
    Applied,
    Partial,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AssistantTurnEventKind {
    Phase,
    ToolStarted,
    ToolFinished,
    ToolError,
    /// Two reported token counts, input:output, for a completed provider round.
    Usage,
    Delta,
    Reset,
    Finished,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AssistantTurnEvent {
    pub seq: u64,
    pub kind: AssistantTurnEventKind,
    pub text: String,
}

const WINDOW: usize = 128;

#[derive(Default)]
pub(super) struct Events {
    seq: u64,
    recent: VecDeque<AssistantTurnEvent>,
    // A lagging reader can reconstruct the entire (provider-size-limited) preview.
    preview: String,
    last_text: u64,
    steps: Vec<AssistantTurnEvent>,
}

impl Events {
    pub(super) fn emit(&mut self, kind: AssistantTurnEventKind, text: String) {
        use AssistantTurnEventKind::{Delta, Phase, Reset};
        if (kind == Delta && text.is_empty())
            || (kind == Phase
                && self
                    .recent
                    .back()
                    .is_some_and(|last| last.kind == Phase && last.text == text))
        {
            return;
        }
        self.seq += 1;
        if matches!(kind, Delta | Reset) {
            self.last_text = self.seq;
            if kind == Reset {
                self.preview.clear();
            }
            self.preview.push_str(&text);
        }
        let event = AssistantTurnEvent {
            seq: self.seq,
            kind,
            text,
        };
        if !matches!(kind, Delta | Reset) {
            self.steps.push(event.clone());
        }
        if self.recent.len() == WINDOW {
            self.recent.pop_front();
        }
        self.recent.push_back(event);
    }

    pub(super) fn after(&self, cursor: u64) -> Vec<AssistantTurnEvent> {
        if cursor >= self.seq {
            return Vec::new();
        }
        if self
            .recent
            .front()
            .is_some_and(|event| event.seq > cursor + 1)
        {
            let mut result: Vec<_> = self
                .steps
                .iter()
                .filter(|step| step.seq > cursor)
                .cloned()
                .collect();
            // Replace a skipped run of deltas at the sequence of its last text update.
            if self.last_text > cursor {
                let at = result.partition_point(|step| step.seq < self.last_text);
                result.insert(
                    at,
                    AssistantTurnEvent {
                        seq: self.last_text,
                        kind: AssistantTurnEventKind::Reset,
                        text: self.preview.clone(),
                    },
                );
            }
            return result;
        }
        self.recent
            .iter()
            .filter(|event| event.seq > cursor)
            .cloned()
            .collect()
    }

    pub(super) fn finish(&mut self, outcome: FfiAssistantOutcome) -> Vec<AssistantTurnEvent> {
        self.emit(AssistantTurnEventKind::Finished, format!("{outcome:?}"));
        self.steps.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AssistantTurnEventKind::{Delta, Phase, Reset, ToolFinished};

    #[test]
    fn slow_views_replace_only_missing_text_and_never_duplicate_work() {
        let mut events = Events::default();
        events.emit(Phase, "Thinking".into());
        events.emit(Delta, "obsolete".into());
        let cursor = events.after(0).last().unwrap().seq;
        events.emit(Reset, String::new());
        events.emit(ToolFinished, "One match".into());
        for _ in 0..=WINDOW {
            events.emit(Delta, "한".into());
        }
        let visible = events.after(cursor);
        assert_eq!(visible[0].kind, ToolFinished);
        assert_eq!(visible[1].kind, Reset);
        assert_eq!(visible[1].text, "한".repeat(WINDOW + 1));
        assert!(events.after(visible[1].seq).is_empty());
        let snapshot = events.finish(FfiAssistantOutcome::Answered);
        assert_eq!(
            snapshot.iter().map(|e| e.kind).collect::<Vec<_>>(),
            [Phase, ToolFinished, AssistantTurnEventKind::Finished]
        );
    }
}
