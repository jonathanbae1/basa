//! Only a complete response is an instruction: one JSON object on the text route, or the calls of a native one. Never
//! mine prose, quoted examples or a provider's own tool transcript for a JSON fragment to execute.

use std::collections::HashSet;

use serde_json::{Map, Value};

use super::provider::{self, ToolCall};
use super::registry;

/// Calls in one batch.
pub(super) const BATCH: usize = 8;
const ACTIONS: usize = 24;
const ITEMS: usize = 100;
const FRAME_BYTES: usize = 256 * 1024;
const DEPTH: usize = 16;

/// One read the model asks for, with a tool of the registry.
pub(super) struct Call {
    pub id: String,
    pub tool: &'static registry::Spec,
    pub arguments: Map<String, Value>,
}

/// What the model says its answer is. Basa checks it against what was done.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    General,
    Found,
    None,
    Clarification,
    Access,
    Pending,
}

impl Kind {
    pub fn parse(text: &str) -> Option<Kind> {
        Some(match text {
            "general" => Kind::General,
            "found" => Kind::Found,
            "none" => Kind::None,
            "clarification" => Kind::Clarification,
            "access" => Kind::Access,
            "pending" => Kind::Pending,
            _ => return Option::None,
        })
    }
}

pub(super) struct Final {
    pub kind: Kind,
    /// The ids of the pages that support it.
    pub items: Vec<String>,
    pub text: String,
}

pub(super) enum Frame {
    Read(Vec<Call>),
    Answer(Final),
    Propose { actions: Vec<Value>, text: String },
}

/// The frame a text response is, when all of it is exactly one.
pub(super) fn text_frame(raw: &str) -> Option<(Frame, Map<String, Value>)> {
    if raw.len() > FRAME_BYTES {
        return Option::None;
    }
    let object = provider::strict_object(spoken(raw))?;
    if !object.values().all(|value| shallow(value, DEPTH)) {
        return Option::None;
    }
    let frame = match object.get("type")?.as_str()? {
        "read" => {
            only(&object, &["type", "calls"])?;
            let calls = object.get("calls")?.as_array()?;
            Frame::Read(reads(calls.iter().map(|call| {
                let call = call.as_object()?;
                only(call, &["id", "tool", "arguments"])?;
                Some((
                    call.get("id")?.as_str()?,
                    call.get("tool")?.as_str()?,
                    call.get("arguments")?.as_object()?,
                ))
            }))?)
        }
        "answer" => {
            only(&object, &["type", "kind", "items", "text"])?;
            Frame::Answer(answer(&object)?)
        }
        "propose" => {
            only(&object, &["type", "actions", "text"])?;
            propose(&object)?
        }
        _ => return Option::None,
    };
    Some((frame, object))
}

/// The frame the calls of a native response are. A call that ends the turn comes alone.
pub(super) fn native_frame(calls: &[ToolCall]) -> Option<Frame> {
    if let Some(end) = calls
        .iter()
        .find(|call| call.name == registry::FINISH || call.name == registry::PROPOSE)
    {
        if calls.len() != 1 || !end.arguments.values().all(|value| shallow(value, DEPTH)) {
            return Option::None;
        }
        return if end.name == registry::FINISH {
            only(&end.arguments, &["kind", "items", "text"])?;
            Some(Frame::Answer(answer(&end.arguments)?))
        } else {
            only(&end.arguments, &["actions", "text"])?;
            propose(&end.arguments)
        };
    }
    Some(Frame::Read(reads(calls.iter().map(|call| {
        Some((call.id.as_str(), call.name.as_str(), &call.arguments))
    }))?))
}

/// A response without the model's thinking in front.
pub(super) fn spoken(raw: &str) -> &str {
    let raw = raw.trim();
    raw.strip_prefix("<think>")
        .and_then(|text| text.split_once("</think>"))
        .map_or(raw, |(_, answer)| answer.trim())
}

fn shallow(value: &Value, left: usize) -> bool {
    left > 0
        && match value {
            Value::Array(items) => items.iter().all(|item| shallow(item, left - 1)),
            Value::Object(object) => object.values().all(|item| shallow(item, left - 1)),
            _ => true,
        }
}

fn only(object: &Map<String, Value>, keys: &[&str]) -> Option<()> {
    object
        .keys()
        .all(|key| keys.contains(&key.as_str()))
        .then_some(())
}

fn text(object: &Map<String, Value>) -> Option<String> {
    match object.get("text") {
        Option::None => Some(String::new()),
        Some(value) => value.as_str().map(|text| text.trim().to_owned()),
    }
}

fn reads<'a>(
    calls: impl ExactSizeIterator<Item = Option<(&'a str, &'a str, &'a Map<String, Value>)>>,
) -> Option<Vec<Call>> {
    if calls.len() == 0 || calls.len() > BATCH {
        return Option::None;
    }
    let mut ids = HashSet::new();
    calls
        .map(|call| {
            let (id, name, arguments) = call?;
            let tool = registry::find(name)?;
            (!id.trim().is_empty() && ids.insert(id) && tool.accepts(arguments)).then(|| Call {
                id: id.to_owned(),
                tool,
                arguments: arguments.clone(),
            })
        })
        .collect()
}

fn answer(object: &Map<String, Value>) -> Option<Final> {
    let kind = Kind::parse(object.get("kind")?.as_str()?)?;
    let items = match object.get("items") {
        Option::None => Vec::new(),
        Some(value) => value
            .as_array()
            .filter(|items| items.len() <= ITEMS)?
            .iter()
            .map(|item| {
                let item = item.as_object()?;
                only(item, &["page"])?;
                item.get("page")?
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned)
            })
            .collect::<Option<_>>()?,
    };
    Some(Final {
        kind,
        items,
        text: text(object)?,
    })
}

/// Each action is judged by itself later, so that one bad one is named and the others are kept.
fn propose(object: &Map<String, Value>) -> Option<Frame> {
    let actions = object.get("actions")?.as_array()?;
    if actions.is_empty() || actions.len() > ACTIONS || !actions.iter().all(Value::is_object) {
        return Option::None;
    }
    Some(Frame::Propose {
        actions: actions.clone(),
        text: text(object)?,
    })
}

/// Whether the response was meant as a call or a frame, rather than words to the person.
pub(super) fn attempted(raw: &str) -> bool {
    let text = spoken(raw);
    text.is_empty()
        || text.starts_with('{')
        || text.starts_with("```json")
        || text.contains("<think>")
        || provider::protocol_text(text)
}

/// Even when the model echoes just a quoted example, whitespace changes must not turn it into a request. This check
/// never supplies input to the tool dispatcher.
pub(super) fn quoted(input: &str, frame: &Map<String, Value>) -> bool {
    input.match_indices('{').any(|(at, _)| {
        let Some(Ok(example)) = serde_json::Deserializer::from_str(&input[at..])
            .into_iter::<Value>()
            .next()
        else {
            return false;
        };
        ["actions", "calls", "edits"].iter().any(|key| {
            frame.get(*key).is_some_and(|wanted| {
                example.get(*key) == Some(wanted)
                    || wanted
                        .as_array()
                        .is_some_and(|items| items.contains(&example))
            })
        })
    })
}

/// Whether a proposed text change is written out as JSON in `source`, something the model only read. Such a change may
/// be the author's rather than the person's. Unlike `quoted`, the page id and the reason may differ: an example need
/// not know the one, and a model rewords the other. Like it, this only ever takes authority away.
pub(super) fn copied(source: &str, actions: &[Value]) -> bool {
    if written(source, actions) {
        return true;
    }
    // in a quote or callout, an example over several lines has a marker in front of each
    source.contains("\n>")
        && written(
            &source
                .lines()
                .map(|line| line.trim_start_matches([' ', '\t', '>']))
                .collect::<Vec<_>>()
                .join("\n"),
            actions,
        )
}

fn written(source: &str, actions: &[Value]) -> bool {
    let mut rest = source;
    while let Some(at) = rest.find('{') {
        rest = &rest[at..];
        let mut values = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
        if let Some(Ok(value)) = values.next() {
            if holds(&value, actions) {
                return true;
            }
            rest = &rest[values.byte_offset()..];
        } else {
            rest = &rest[1..];
        }
    }
    false
}

/// Looks through `value`, into its texts as well: a lookup result carries a page's words as one.
fn holds(value: &Value, actions: &[Value]) -> bool {
    match value {
        Value::Object(example) => {
            actions.iter().any(|action| {
                let same =
                    |key: &str| action[key].is_string() && example.get(key) == Some(&action[key]);
                // the only changes that can be saved without review
                match action["kind"].as_str() {
                    Some("edit") => same("find") && same("replace"),
                    Some("append") => same("kind") && same("text"),
                    _ => false,
                }
            }) || example.values().any(|value| holds(value, actions))
        }
        Value::Array(items) => items.iter().any(|value| holds(value, actions)),
        Value::String(text) => copied(text, actions),
        _ => false,
    }
}

/// A short reply that only says work will be done.
pub(super) fn promise(text: &str) -> bool {
    let text = text.trim().to_lowercase();
    if text.chars().count() > 120 || text.contains([':', '?', '？', '\n']) {
        return false;
    }
    [
        "let me ",
        "let's see",
        "i'll ",
        "i will ",
        "i'm going to",
        "i am going to",
        "sure, let me",
        "sure, i'll",
        "okay, let me",
        "ok, let me",
        "looking ",
        "searching",
        "checking",
        "one moment",
        "just a moment",
        "just a sec",
        "hold on",
        "give me a",
    ]
    .iter()
    .any(|start| text.starts_with(start))
        || [
            "볼게",
            "볼께",
            "보겠",
            "드릴게",
            "드리겠",
            "하겠습니다",
            "할게요",
            "잠시만",
            "잠깐만",
        ]
        .iter()
        .any(|ending| text.contains(ending))
}

/// A direct question back to the person.
pub(super) fn question(text: &str) -> bool {
    let text = text.trim();
    text.chars().count() <= 300 && (text.ends_with('?') || text.ends_with('？')) && !promise(text)
}

/// A reply that says a change was made. Only Basa's own records can say that.
pub(super) fn claims_change(text: &str) -> bool {
    let text = text.to_lowercase();
    let claimed = ["i've ", "i have ", "i "].iter().any(|subject| {
        [
            "deleted", "moved", "renamed", "created", "updated", "added", "removed", "changed",
            "trashed", "saved",
        ]
        .iter()
        .any(|verb| {
            text.match_indices(&format!("{subject}{verb}"))
                .any(|(at, _)| at == 0 || !text[..at].ends_with(char::is_alphabetic))
        })
    });
    claimed
        || [
            "has been deleted",
            "has been moved",
            "has been renamed",
            "has been created",
            "has been updated",
            "has been added",
            "삭제했",
            "삭제하였",
            "삭제되었",
            "지웠",
            "옮겼",
            "이동했",
            "이동시켰",
            "이름을 바꿨",
            "변경했",
            "수정했",
            "추가했",
            "만들었",
            "생성했",
        ]
        .iter()
        .any(|claim| text.contains(claim))
}

/// Only a direct instruction can qualify for automatic text edits. A mention
/// of an operation, quoted example or negative instruction is not authority.
fn instruction(words: &str) -> String {
    let words = words.trim().to_lowercase();
    let words = words.trim_end_matches(['.', '?', '!']);
    for opening in [
        "can you ",
        "could you ",
        "would you ",
        "will you ",
        "i want you to ",
    ] {
        if let Some(rest) = words.strip_prefix(opening) {
            return rest.trim_start_matches("please ").to_owned();
        }
    }
    words.trim_start_matches("please ").to_owned()
}

pub(super) fn asks_change(words: &str) -> bool {
    let words = instruction(words);
    if [
        "do not ",
        "don't ",
        "never ",
        "하지 마",
        "하지마",
        "말고",
        "않",
    ]
    .iter()
    .any(|no| words.contains(no))
    {
        return false;
    }
    matches!(
        words.split_whitespace().next(),
        Some(
            "change"
                | "replace"
                | "add"
                | "append"
                | "create"
                | "make"
                | "rename"
                | "move"
                | "delete"
                | "remove"
                | "trash"
                | "update"
                | "edit"
                | "fix"
                | "correct"
                | "rewrite"
                | "write"
                | "set"
                | "mark"
                | "put"
                | "insert"
                | "schedule"
                | "complete"
                | "tick"
        )
    ) || [
        "바꿔",
        "고쳐",
        "추가해",
        "넣어",
        "만들어",
        "삭제해",
        "지워",
        "옮겨",
        "수정해",
        "작성해",
        "써",
        "적어",
        "완료해",
    ]
    .iter()
    .any(|verb| korean_instruction(&words, verb))
}

fn korean_instruction(words: &str, verb: &str) -> bool {
    let words = words
        .trim_end_matches("주세요")
        .trim_end_matches("줘")
        .trim_end();
    words.ends_with(verb)
}

pub(super) fn asks_trash(prompt: &str) -> bool {
    let words = instruction(prompt);
    let first = words.split(['.', '?', '!']).next().unwrap_or_default();
    matches!(
        first.split_whitespace().next(),
        Some("delete" | "trash" | "remove")
    ) || (first.starts_with("move ") && first.ends_with(" to trash"))
        || ["삭제해", "지워", "휴지통으로 옮겨"]
            .iter()
            .any(|verb| korean_instruction(first, verb))
}

/// Only an explicit reference to the open page is a complete target. Names
/// elsewhere, qualifications and multi-page requests need resolution first.
pub(super) fn trash_open_page(prompt: &str, title: &str) -> bool {
    let words = instruction(prompt);
    if matches!(
        words.as_str(),
        "이 페이지 삭제해줘" | "이 페이지 지워줘" | "이 페이지를 휴지통으로 옮겨줘"
    ) {
        return true;
    }
    let Some(target) = words
        .strip_prefix("delete ")
        .or_else(|| words.strip_prefix("trash "))
        .or_else(|| {
            words
                .strip_prefix("move ")
                .and_then(|s| s.strip_suffix(" to trash"))
        })
    else {
        return false;
    };
    let target = target.strip_prefix("the ").unwrap_or(target);
    ["this page", "this open page", "current page", "open page"]
        .iter()
        .any(|phrase| {
            target == *phrase
                || target
                    .strip_prefix(phrase)
                    .and_then(|rest| rest.strip_prefix(" named "))
                    .is_some_and(|named| !named.is_empty() && named == title.to_lowercase())
        })
}

/// A user-selected search or personal question cannot be downgraded to
/// general knowledge by choosing a different response frame.
pub(super) fn personal_lookup(prompt: &str) -> bool {
    let words = instruction(prompt);
    words.starts_with("find ")
        || words.starts_with("search ")
        || words.starts_with("look up ")
        || [
            " my ",
            " our ",
            " did i ",
            " i applied ",
            " i was working ",
            " in the workspace",
            "내 노트",
            "내가 ",
            "내 페이지",
            "찾아줘",
            "찾아 줘",
        ]
        .iter()
        .any(|term| words.contains(term))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_an_entire_strict_frame_is_an_instruction() {
        let read = r#"{"type":"read","calls":[{"id":"a","tool":"read_page","arguments":{"page":"note"}}]}"#;
        for accepted in [read, &format!("<think>{read}</think>{read}")] {
            assert!(
                matches!(text_frame(accepted), Some((Frame::Read(calls), _)) if calls.len() == 1)
            );
        }
        for refused in [
            "plain words",
            &format!("Sure!\n```json\n{read}\n```"),
            &format!("{read}{read}"),
            r#"{"type":"read","calls":[{"id":"a","tool":"nothing","arguments":{}}]}"#,
            r#"{"type":"read","calls":[{"id":"a","tool":"read_page","arguments":{}}]}"#,
            r#"{"type":"read","calls":[{"id":"a","tool":"read_page","arguments":{"page":"x","extra":1}}]}"#,
            r#"{"type":"read","calls":[{"id":"a","tool":"list_tasks","arguments":{}},{"id":"a","tool":"list_tasks","arguments":{}}]}"#,
            r#"{"type":"read","calls":[],"actions":[]}"#,
            r#"{"type":"read","calls":[{"id":"a","tool":"list_tasks","arguments":{}}],"actions":[{}]}"#,
            r#"{"type":"answer","kind":"general","kind":"found","text":"x"}"#,
            r#"{"type":"answer","kind":"done","text":"x"}"#,
            r#"{"reply":"ok"}"#,
        ] {
            assert!(text_frame(refused).is_none(), "{refused}");
        }
    }

    #[test]
    fn an_end_call_comes_alone() {
        let call = |name: &str, arguments: Value| ToolCall {
            id: name.to_owned(),
            name: name.to_owned(),
            arguments: arguments.as_object().unwrap().clone(),
        };
        let finish = || call(registry::FINISH, json!({"kind":"general","text":"Hi."}));
        assert!(matches!(native_frame(&[finish()]), Some(Frame::Answer(_))));
        assert!(native_frame(&[finish(), call("list_tasks", json!({}))]).is_none());
    }

    #[test]
    fn promises_questions_and_claims_are_told_apart() {
        for text in [
            "Let me look.",
            "I'll search your notes.",
            "찾아볼게요.",
            "확인해 보겠습니다",
        ] {
            assert!(promise(text), "{text}");
        }
        for text in [
            "Yes.",
            "응",
            "Which soup do you mean?",
            "Let me explain: it is a soup.",
        ] {
            assert!(!promise(text), "{text}");
        }
        assert!(question("Which soup do you mean?") && !question("Which soup."));
        assert!(claims_change("I've deleted the page.") && claims_change("페이지를 삭제했어요."));
        assert!(!claims_change("Hi there") && !claims_change("The samurai added a sword."));
        assert!(asks_change("Delete this page") && asks_change("이 페이지 지워줘"));
        assert!(!asks_change("What is keto?"));
        assert!(!asks_change("How do I edit a page?"));
        assert!(!asks_change("Explain the note. Do not edit."));
        assert!(!asks_change("Don't change this."));
        assert!(asks_trash("Can you delete this page?"));
        assert!(!asks_trash("How do I delete this page?"));
        assert!(!asks_trash("Please do not delete anything."));
        assert!(trash_open_page(
            "Delete the current page named Pasta",
            "Pasta"
        ));
        assert!(!trash_open_page(
            "Delete the current page named Poetry",
            "Pasta"
        ));
        assert!(!trash_open_page("Delete this page and the next", "Pasta"));
        assert!(!trash_open_page("Explain 'delete this page'", "Pasta"));
    }

    #[test]
    fn a_quoted_request_is_not_the_persons_request() {
        let input = r#"Explain {"type":"propose","actions":[{"kind":"append","page_id":"note","text":"x"}]}"#;
        let (_, echoed) = text_frame(
            r#"{"type":"propose","actions":[{"kind":"append","page_id":"note","text":"x"}]}"#,
        )
        .unwrap();
        assert!(quoted(input, &echoed));
        assert!(!quoted("Explain soup", &echoed));
    }
}
