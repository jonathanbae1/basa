//! A local model given a 4,096-token context.

use std::collections::BTreeMap;

use super::super::talk::{self, Edits, Talk};
use super::super::tools::Access;
use super::*;

const WINDOW: usize = 4_096;
/// What the model may answer with, which the request has to leave room for.
const ANSWER: usize = 1_024;

/// The count Basa makes of a text without a tokenizer.
fn tokens(text: &str) -> usize {
    let ascii = text.bytes().filter(u8::is_ascii).count();
    ascii.div_ceil(3) + (text.len() - ascii).div_ceil(2)
}

/// What the model reads of one request: the words of every message and the tools offered.
fn sent(body: &Value) -> usize {
    let messages = body["messages"].as_array().unwrap().iter().map(|message| {
        let calls = message["tool_calls"].as_array();
        tokens(message["content"].as_str().unwrap_or_default())
            + calls.map_or(0, |calls| {
                calls
                    .iter()
                    .map(|call| tokens(&call["function"].to_string()))
                    .sum()
            })
    });
    messages.sum::<usize>() + tokens(&body["tools"].to_string())
}

fn call(id: &str, name: &str, arguments: &Value) -> Value {
    json!({"tool_calls":[{"id":id,"type":"function",
        "function":{"name":name,"arguments":arguments.to_string()}}]})
}

/// Runs one native turn about the open note as a model with `WINDOW` tokens would.
fn turn(handle: &VaultHandle, config: FfiAssistantConfig, prompt: &str) -> (Answer, bool) {
    let config = config_in(config);
    let request = request(prompt);
    let mut talk = Talk {
        shared: &handle.shared,
        config: &config,
        key: None,
        stop: &|| false,
        emit: &|_, _| {},
        request: Some(&request),
        resumed: None,
        allow_edits: true,
        allow_lookups: true,
        access: Access::new(&request),
        messages: vec![talk::system(
            Edits::Saved,
            true,
            true,
            FfiAssistantScope::Workspace,
            "",
        )],
        pages: BTreeMap::new(),
        order: Vec::new(),
        upkeep_pages: Vec::new(),
    };
    let open = {
        let vault = lock(&handle.shared.vault);
        talk.give(&vault, "note").unwrap();
        talk.access.include("note");
        talk.shown(&vault, "note", PAGE_LIMIT)
    };
    let question = json!({"today":request.local_date,"request":prompt,"open_page":open});
    talk.messages.push(Message {
        role: Role::Person,
        text: question.to_string(),
    });
    let Ok(answer) = talk.rounds(true, Some(WINDOW)) else {
        panic!("the turn did not fit the window");
    };
    let open_cut = talk.access.seen.excerpted.contains("long");
    (answer, open_cut)
}

#[test]
fn long_pages_are_cut_to_fit_and_the_question_and_calls_stay_whole() {
    // Korean is the costliest: a page of it is several windows long.
    let long = format!(
        "---\nid: \"long\"\n---\n# 요리\n\n{}",
        "오늘은 국을 끓이고 나물을 무친 다음 남은 재료를 정리했다.\n\n".repeat(400)
    );
    let note = format!(
        "---\nid: \"note\"\n---\n{}",
        "A long line about the garden and its many beds.\n\n".repeat(300)
    );
    let (_root, handle) = vault(&[("Note.md", &note), ("Long.md", &long)]);
    let (config, asked) = server(
        vec![
            call("a", "read_page", &json!({"page":"long"})),
            call(
                "b",
                "finish_turn",
                &json!({"kind":"found","items":[{"page":"long"}],"text":"It is about soup."}),
            ),
        ],
        |_| {},
    );
    let prompt = "What does the page Long say about soup?";
    let (answer, long_excerpted) = turn(&handle, config, prompt);

    assert_eq!(answer.reply, "It is about soup.");
    assert!(long_excerpted, "a cut page must not be edited");
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    for body in asked.iter() {
        assert_eq!(body["max_completion_tokens"], ANSWER);
        assert!(sent(body) <= WINDOW - ANSWER, "{}", sent(body));
        let question = &body["messages"][1];
        assert_eq!(question["role"], "user");
        assert!(question["content"].as_str().unwrap().contains(prompt));
    }
    let messages = asked[1]["messages"].as_array().unwrap();
    assert_eq!(messages[2]["tool_calls"][0]["id"], "a");
    assert_eq!(messages[3]["tool_call_id"], "a");
    let result: Value = serde_json::from_str(messages[3]["content"].as_str().unwrap()).unwrap();
    assert_eq!(result["cut"], true);
    assert!(result["read"]["text"].as_str().unwrap().contains("요리"));
}
