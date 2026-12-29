//! The answers against real vault files, through the same dispatch as a model's lookups.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;

use basa_vault::assistant::{Config, Provider};
use basa_vault::session::OpenOptions;

use super::super::{AssistantTurnEventKind, FfiAssistantRequest, FfiAssistantScope};
use super::*;
use crate::VaultHandle;

const TODAY: &str = "2027-03-20";

fn database(id: &str, columns: &[(&str, &str)]) -> String {
    let columns: String = columns
        .iter()
        .enumerate()
        .map(|(at, (name, kind))| format!("    - {{id: c{at}, name: {name}, type: {kind}}}\n"))
        .collect();
    format!("---\nid: {id}\nkind: database\ndatabase:\n  properties:\n{columns}  views: []\n---\n")
}

/// Columns under other names than the usual ones.
const COLUMNS: &[(&str, &str)] = &[
    ("Position", "text"),
    ("Updated", "date"),
    ("Sent", "checkbox"),
    ("Date applied", "date"),
];

fn row(folder: &str, id: &str, position: &str, sent: bool, date: Option<&str>) -> (String, String) {
    let date = date.map_or(String::new(), |date| format!("Date applied: {date}\n"));
    (
        format!("{folder}/{id}.md"),
        format!(
            "---\nid: {id}\nPosition: {position}\nSent: {sent}\nUpdated: 2027-03-19\n{date}---\n"
        ),
    )
}

/// `count` sent applications from March, the first two for the same position.
fn applications(count: usize) -> Vec<(String, String)> {
    let mut files = vec![("Job applications.md".to_owned(), database("apps", COLUMNS))];
    files.extend((0..count).map(|n| {
        let position = if n < 2 {
            "Gardener".to_owned()
        } else {
            format!("Baker {n:03}")
        };
        let date = format!("2027-03-{:02}", 1 + n % 18);
        row(
            "Job applications",
            &format!("r{n:03}"),
            &position,
            true,
            Some(&date),
        )
    }));
    files
}

struct Asked {
    answer: Option<Answer>,
    /// The queries that finished.
    queries: usize,
}

fn ask(files: &[(String, String)], prompt: &str, connected: Option<&[&str]>) -> Asked {
    let root = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let file = root.path().join("vault").join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let handle: Arc<VaultHandle> = VaultHandle::open_with(
        root.path().join("vault").to_str().unwrap(),
        OpenOptions {
            state_root: Some(root.path().join("state")),
        },
    )
    .unwrap();
    let added: Vec<String> = connected
        .into_iter()
        .flatten()
        .map(|id| (*id).to_owned())
        .collect();
    let request = FfiAssistantRequest {
        request_id: "r".into(),
        conversation_id: "conversation".into(),
        reply_to: None,
        use_earlier: false,
        account_generation: 0,
        page_authored: false,
        scope: if connected.is_some() {
            FfiAssistantScope::Provided
        } else {
            FfiAssistantScope::Workspace
        },
        events: vec![],
        local_date: TODAY.into(),
        prompt: prompt.into(),
        page_id: None,
        added_page_ids: added.clone(),
        selection: None,
        allow_edits: false,
        propose_only: false,
        excluded_fact_ids: Vec::new(),
        draft_generation: None,
        page_only: false,
    };
    let config = Config {
        provider: Provider::Omp,
        base_url: String::new(),
        model: "any".into(),
        command: None,
        via_orca: false,
    };
    let queries = RefCell::new(0);
    let emit = |kind: AssistantTurnEventKind, _: String| {
        if matches!(kind, AssistantTurnEventKind::ToolFinished) {
            *queries.borrow_mut() += 1;
        }
    };
    let stop = || false;
    let mut talk = Talk {
        shared: &handle.shared,
        config: &config,
        key: None,
        stop: &stop,
        request: Some(&request),
        emit: &emit,
        resumed: None,
        allow_edits: false,
        allow_lookups: true,
        access: Access::new(&request),
        messages: Vec::new(),
        pages: BTreeMap::new(),
        order: Vec::new(),
        upkeep_pages: Vec::new(),
    };
    for id in &added {
        talk.access.include(id);
    }
    let mut remaining = 24;
    let answer = answer(&mut talk, &mut remaining);
    let queries = *queries.borrow();
    Asked { answer, queries }
}

fn sorted(mut ids: Vec<String>) -> Vec<String> {
    ids.sort();
    ids
}

#[test]
fn only_sent_applications_in_range_are_listed_and_cited() {
    let mut files = applications(14);
    files.extend([
        row("Job applications", "old", "Pilot", true, Some("2027-02-27")),
        row(
            "Job applications",
            "unsent",
            "Mason",
            false,
            Some("2027-03-07"),
        ),
        row(
            "Job applications",
            "later",
            "Tailor",
            true,
            Some("2027-03-21"),
        ),
    ]);
    let asked = ask(
        &files,
        "Which positions did I apply to since March 1? List each with its application date.",
        None,
    );
    let answer = asked.answer.expect("a date question about records");
    assert_eq!(answer.outcome, FfiAssistantOutcome::Answered);
    assert!(
        answer
            .reply
            .starts_with("**14 applications, 13 distinct positions**"),
        "{}",
        answer.reply
    );
    assert!(
        answer
            .reply
            .contains("- [[r000]]: Position: Gardener; Date applied: 2027-03-01\n"),
        "{}",
        answer.reply
    );
    for left_out in ["Pilot", "Mason", "Tailor"] {
        assert!(!answer.reply.contains(left_out), "{}", answer.reply);
    }
    let wanted = (0..14).map(|n| format!("r{n:03}")).chain(["apps".into()]);
    assert_eq!(sorted(answer.citations), sorted(wanted.collect()));
}

#[test]
fn missing_and_unreadable_dates_are_flagged_not_counted() {
    let mut files = applications(1);
    files.extend([
        row("Job applications", "undated", "Cooper", true, None),
        row(
            "Job applications",
            "invalid",
            "Glazier",
            true,
            Some("2027-02-31"),
        ),
    ]);
    let answer = ask(
        &files,
        "Which positions did I apply for since 2027-03-01?",
        None,
    )
    .answer
    .expect("an incomplete answer");
    assert_eq!(answer.outcome, FfiAssistantOutcome::Incomplete);
    assert!(
        answer
            .reply
            .starts_with("**At least 1 application, at least 1 distinct position**"),
        "{}",
        answer.reply
    );
    for line in [
        "- [[invalid]]: Position: Glazier",
        "- [[undated]]: Position: Cooper",
    ] {
        assert!(answer.reply.lines().any(|l| l == line), "{}", answer.reply);
    }
    assert!(!answer.reply.contains("2027-02-31"), "{}", answer.reply);
}

#[test]
fn every_page_of_a_long_result_is_read() {
    let asked = ask(
        &applications(130),
        "Which positions did I apply for since 1 March?",
        None,
    );
    let answer = asked.answer.expect("a date question about records");
    assert_eq!(answer.outcome, FfiAssistantOutcome::Answered);
    assert!(
        answer
            .reply
            .starts_with("**130 applications, 129 distinct positions**"),
        "{}",
        answer.reply
    );
    assert_eq!(answer.citations.len(), 131);
    assert!(asked.queries > 3, "{}", asked.queries);
}

#[test]
fn two_fitting_databases_or_date_columns_are_asked_about() {
    let prompt = "Which applications did I submit since March 1?";
    let two = [
        (
            "Applications 2025.md".to_owned(),
            database("a", &[("Submitted", "date")]),
        ),
        (
            "Applications 2026.md".to_owned(),
            database("b", &[("Submitted", "date")]),
        ),
    ];
    let columns = [(
        "Applications.md".to_owned(),
        database("a", &[("Applied", "date"), ("Application date", "date")]),
    )];
    // The only date is the last edit, which is not when anything was sent.
    let edited = [(
        "Applications.md".to_owned(),
        database("a", &[("Updated", "date")]),
    )];
    for (files, named) in [
        (&two[..], "[[Applications 2026]]"),
        (&columns[..], "Application date"),
        (&edited[..], "Updated"),
    ] {
        let asked = ask(files, prompt, None);
        let answer = asked.answer.expect("a question back");
        assert_eq!(answer.outcome, FfiAssistantOutcome::NeedsClarification);
        assert!(answer.reply.contains(named), "{}", answer.reply);
        assert!(answer.citations.is_empty());
        assert_eq!(asked.queries, 0);
    }
}

#[test]
fn a_database_that_is_not_included_is_not_read() {
    let mut files = applications(2);
    files.push((
        "Note.md".to_owned(),
        "---\nid: note\n---\nHello\n".to_owned(),
    ));
    let prompt = "Which positions did I apply for since March 1?";
    assert!(ask(&files, prompt, Some(&["note"])).answer.is_none());
    let answer = ask(&files, prompt, Some(&["apps"]))
        .answer
        .expect("the connected database");
    assert_eq!(answer.citations.len(), 3);
}

#[test]
fn a_question_with_more_than_the_day_is_left_to_the_model() {
    let files = applications(2);
    for prompt in [
        "Which positions at Globex did I apply for since March 1?",
        "Which positions did I not apply for since March 1?",
        "Which positions haven't I applied for since March 1?",
        "Which positions did I apply for before December 1?",
        "Which positions did I apply for since March 1 until Christmas?",
        "Which positions did I apply for since last week?",
        "Which positions did I apply for since 12/1?",
        "Which positions did I apply for since March 1? Only remote ones.",
        "Which applications did I edit since March 1?",
        "Which positions did I interview for since March 1?",
        "Delete the applications from since March 1",
    ] {
        assert!(ask(&files, prompt, None).answer.is_none(), "{prompt}");
    }
}

#[test]
fn a_korean_question_is_answered_in_korean() {
    let answer = ask(
        &applications(3),
        "3월 1일 이후에 내가 지원한 직무를 알려줘",
        None,
    )
    .answer
    .expect("a date question about records");
    assert_eq!(answer.outcome, FfiAssistantOutcome::Answered);
    assert!(
        answer
            .reply
            .starts_with("**지원 3건, 서로 다른 Position 2개**"),
        "{}",
        answer.reply
    );
}

#[test]
fn a_day_without_a_year_is_the_latest_one_past() {
    let read = |text: &str| since(&mut tokens(text), TODAY);
    assert_eq!(read("since march 1").as_deref(), Some("2027-03-01"));
    assert_eq!(read("since 25th of march").as_deref(), Some("2026-03-25"));
    assert_eq!(read("since mar 1, 2024").as_deref(), Some("2024-03-01"));
    assert_eq!(read("작년 3월1일부터").as_deref(), Some("2026-03-01"));
    assert_eq!(read("since february 30"), None);
    assert_eq!(read("since 2028-01-01"), None);
}
