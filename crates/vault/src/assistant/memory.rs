//! Facts the person explicitly asked to have remembered, in `assistant/facts.json` of the local state folder, and
//! what a correction or a deletion takes back: every turn that could repeat the old value stops being sent.

use std::collections::BTreeSet;
use std::io;

use serde::{Deserialize, Serialize};

use super::conversation::{Exchange, Reach};
use crate::ops::{read_private, write_private};
use crate::session::Vault;

const FACTS: &str = "assistant/facts.json";
/// A shorter value appears by chance in too many turns to retire them by its words.
const MATCHED_VALUE: usize = 4;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactSource {
    /// Typed and confirmed by the person; needs no page.
    #[default]
    Typed,
    /// Taken from an answer; needs whatever that turn needed.
    Exchange {
        conversation_id: String,
        request_id: String,
    },
    /// Taken from a page; needs the page.
    Page { page_id: String },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fact {
    /// Stays the same through corrections.
    pub id: String,
    pub value: String,
    pub source: FactSource,
    /// What a request must grant before the fact goes to a model.
    pub reach: Reach,
    /// Saved facts its source had taken along: holding one of them back holds this back too.
    pub facts: BTreeSet<String>,
    /// A digest of the model, account and endpoint it may go to.
    pub provider: String,
    pub model: String,
    pub paused: bool,
    pub version: u32,
    pub created_ms: u64,
    pub updated_ms: u64,
}

/// Which turns to stop sending.
#[derive(Debug, Default)]
pub struct Retired<'a> {
    /// Turns that took this fact along.
    pub fact: Option<&'a str>,
    /// Turns that say this.
    pub value: Option<&'a str>,
    /// These turns, as (conversation, request).
    pub turns: BTreeSet<(String, String)>,
}

impl Vault {
    pub fn assistant_facts(&self) -> io::Result<Vec<Fact>> {
        match read_private(&self.state_dir().join(FACTS)) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    pub fn save_assistant_facts(&self, facts: &[Fact]) -> io::Result<()> {
        write_private(&self.state_dir().join(FACTS), &serde_json::to_vec(facts)?)
    }

    /// Marks what `retired` names, and every turn built on one of those, as shown only.
    pub fn retire_assistant_turns(&self, retired: Retired<'_>) -> io::Result<()> {
        let value = retired
            .value
            .map(|value| value.trim().to_lowercase())
            .filter(|value| value.chars().count() >= MATCHED_VALUE);
        let (mut conversations, _) = self.assistant_conversations()?;
        let mut gone = retired.turns;
        let says = |exchange: &Exchange| {
            value.as_ref().is_some_and(|value| {
                exchange.prompt.to_lowercase().contains(value)
                    || exchange
                        .answer
                        .as_ref()
                        .is_some_and(|answer| answer.text.to_lowercase().contains(value))
            })
        };
        let mut changed = vec![false; conversations.len()];
        loop {
            let before = gone.len();
            for (at, conversation) in conversations.iter_mut().enumerate() {
                for exchange in &mut conversation.exchanges {
                    let key = (conversation.id.clone(), exchange.request_id.clone());
                    let hit = gone.contains(&key)
                        || retired
                            .fact
                            .is_some_and(|fact| exchange.facts.contains(fact))
                        || !exchange.used.is_disjoint(&gone)
                        || says(exchange);
                    if hit {
                        changed[at] |= !exchange.shown_only;
                        exchange.shown_only = true;
                        gone.insert(key);
                    }
                }
            }
            if gone.len() == before {
                break;
            }
        }
        for (conversation, changed) in conversations.iter().zip(changed) {
            if changed {
                self.save_assistant_conversation(conversation)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::conversation::Conversation;
    use crate::session::OpenOptions;

    #[test]
    fn a_correction_retires_the_turns_that_could_bring_the_old_value_back() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("vault")).unwrap();
        let vault = Vault::open(
            &root.path().join("vault"),
            OpenOptions {
                state_root: Some(root.path().join("state")),
            },
        )
        .unwrap();
        let exchange = |id: &str, prompt: &str| Exchange {
            request_id: id.into(),
            prompt: prompt.into(),
            ..Exchange::default()
        };
        let mut used_fact = exchange("r2", "plan lunch");
        used_fact.facts.insert("f1".into());
        let mut built_on_it = exchange("r3", "and dinner?");
        built_on_it.used.insert(("a".into(), "r2".into()));
        let mut elsewhere = exchange("r4", "second generation");
        elsewhere.used.insert(("a".into(), "r3".into()));
        for conversation in [
            Conversation {
                id: "a".into(),
                exchanges: vec![used_fact, built_on_it, exchange("r5", "unrelated")],
                ..Conversation::default()
            },
            Conversation {
                id: "b".into(),
                exchanges: vec![elsewhere, exchange("r6", "I am allergic to PEANUTS")],
                ..Conversation::default()
            },
        ] {
            vault.save_assistant_conversation(&conversation).unwrap();
        }
        vault
            .retire_assistant_turns(Retired {
                fact: Some("f1"),
                value: Some("allergic to peanuts"),
                ..Retired::default()
            })
            .unwrap();
        let shown_only = |id: &str| {
            vault
                .assistant_conversation(id)
                .unwrap()
                .unwrap()
                .exchanges
                .iter()
                .map(|exchange| exchange.shown_only)
                .collect::<Vec<_>>()
        };
        assert_eq!(shown_only("a"), [true, true, false]);
        assert_eq!(shown_only("b"), [true, true]);
    }
}
