//! "Which records since a day?", read by Basa itself when the model cannot complete the lookup.
//!
//! The plan comes from the question, the person's day and the names in the databases this turn may read. It is
//! only made when every content word of the question is accounted for by one database: its title, the date column
//! the day is compared with, a checkbox that says the thing was done, and the columns asked for. Anything else in
//! the question ("at Acme", "not", "before") would be silently dropped, so there is no answer then. The rows are
//! read through `Talk::execute` with `query_database`, so scope, events and sources are those of any other lookup.

use std::collections::BTreeSet;

use basa_core::{
    load::is_valid_date,
    model::{PageKind, PropDef, PropType},
};
use basa_vault::{retrieval::call::QUERY_DATABASE, session::Vault};
use serde_json::{Map, Value, json};

use super::{
    FfiAssistantOutcome, protocol,
    provider::clip,
    registry,
    talk::{Answer, Talk},
    tools::Access,
};
use crate::lock;

/// Records written out. All of them are counted and cited.
const LINES: usize = 100;

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// Words for one thing, the first naming it.
const FAMILIES: &[&[&str]] = &[
    &["apply", "application", "지원"],
    &[
        "submit",
        "submission",
        "send",
        "sent",
        "제출",
        "발송",
        "보낸",
        "보냈",
    ],
    &["role", "position", "역할", "직무", "포지션", "직책"],
    &["company", "employer", "회사", "기업"],
    &["date", "day", "날짜", "일자"],
];

/// Words of a question that say nothing about which records are meant.
const STOPWORDS: &[&str] = &[
    "a", "all", "am", "an", "and", "any", "are", "at", "be", "been", "can", "could", "database",
    "date", "dates", "did", "do", "does", "each", "entries", "entry", "ever", "far", "for", "from",
    "give", "had", "has", "have", "how", "i", "in", "is", "it", "item", "items", "job", "jobs",
    "list", "many", "me", "my", "new", "now", "of", "on", "one", "ones", "our", "please", "record",
    "records", "recent", "recently", "row", "rows", "show", "so", "table", "tell", "that", "the",
    "them", "there", "these", "thing", "things", "those", "to", "today", "us", "ve", "was", "we",
    "were", "what", "when", "where", "which", "who", "will", "with", "work", "would", "you",
];
/// Korean words that say nothing, alone or with a particle.
const FILLERS: &[&str] = &[
    "내",
    "제",
    "나",
    "저",
    "내가",
    "제가",
    "몇",
    "개",
    "건",
    "곳",
    "다",
    "것",
    "거",
    "한",
    "해",
    "줘",
    "주세요",
    "해줘",
    "했어",
    "했지",
    "했는지",
    "했나",
    "했던",
    "하는",
    "전부",
    "모두",
    "올해",
    "기록",
    "있어",
    "있지",
    "뭐",
    "뭐야",
    "무엇",
];
/// Korean stems that only ask.
const ASKING: &[&str] = &[
    "어떤",
    "어느",
    "무슨",
    "목록",
    "리스트",
    "알려",
    "보여",
    "정리",
];
const PARTICLES: &[&str] = &[
    "에서", "으로", "은", "는", "이", "가", "을", "를", "에", "의", "로", "도", "들",
];
const SINCE_KOREAN: [&str; 3] = ["이후", "부터", "이래"];

fn hangul(text: &str) -> bool {
    text.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c))
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

/// One form for "apply", "applies", "applied"; "finish", "finished"; "submit", "submitted".
fn stem(word: &str) -> String {
    let cut = |suffix: &str| word.strip_suffix(suffix).filter(|rest| rest.len() > 1);
    let mut stem = if let Some(rest) = cut("ies").or_else(|| cut("ied")) {
        format!("{rest}y")
    } else {
        cut("ing")
            .or_else(|| cut("ed"))
            .or_else(|| cut("s").filter(|rest| !rest.ends_with('s')))
            .unwrap_or(word)
            .to_owned()
    };
    if stem.len() > 2 && stem.ends_with('e') {
        stem.pop();
    }
    let mut last = stem.bytes().rev();
    if stem.len() > 2
        && last.next() == last.next()
        && stem.ends_with(|c: char| c.is_ascii_alphabetic() && !"aeiou".contains(c))
    {
        stem.pop();
    }
    stem
}

/// The name of what a lowercase word is about.
fn concept(word: &str) -> String {
    let korean = hangul(word);
    let base = if korean { word.to_owned() } else { stem(word) };
    FAMILIES
        .iter()
        .find(|family| {
            family.iter().any(|known| {
                if korean {
                    hangul(known) && word.starts_with(known)
                } else {
                    !hangul(known) && stem(known) == base
                }
            })
        })
        .map_or(base, |family| family[0].to_owned())
}

fn filler(token: &str) -> bool {
    STOPWORDS.contains(&token)
        || FILLERS.contains(&token)
        || ASKING.iter().any(|stem| token.starts_with(stem))
        || PARTICLES.iter().any(|particle| {
            token
                .strip_suffix(particle)
                .is_some_and(|word| FILLERS.contains(&word))
        })
}

/// Sentences, without breaking after "Dec. 1".
fn sentences(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let ends = matches!(c, '\n' | '。' | '？' | '！')
            || matches!(c, '.' | '?' | '!')
                && chars.peek().is_none_or(|(_, next)| next.is_whitespace());
        if !ends {
            continue;
        }
        let abbreviated = c == '.'
            && words(&text[start..at]).last().is_some_and(|word| {
                word == "sept"
                    || MONTHS
                        .iter()
                        .any(|month| word.len() == 3 && month.starts_with(word))
            });
        if !abbreviated {
            found.push(&text[start..at]);
            start = at + c.len_utf8();
        }
    }
    found.push(&text[start..]);
    found.retain(|sentence| !sentence.trim().is_empty());
    found
}

fn tokens(sentence: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let breaks = |c: char| c.is_whitespace() || ",;:?!()\"“”".contains(c);
    for mut token in sentence.split(breaks) {
        token = token.trim_matches('.');
        // "12월1일" and "1일부터" are two words each
        if token.starts_with(|c: char| c.is_ascii_digit())
            && let Some((month, day)) = token.split_once('월')
            && !day.is_empty()
        {
            found.push(&token[..month.len() + '월'.len_utf8()]);
            token = day;
        }
        if let Some(at) = SINCE_KOREAN
            .iter()
            .find_map(|marker| token.find(marker))
            .filter(|at| *at > 0)
            && (token[..at].ends_with('일') || is_valid_date(&token[..at]))
        {
            found.push(&token[..at]);
            token = &token[at..];
        }
        if !token.is_empty() {
            found.push(token);
        }
    }
    found
}

fn korean_marker(token: &str) -> bool {
    SINCE_KOREAN.iter().any(|marker| {
        token
            .strip_prefix(marker)
            .is_some_and(|rest| matches!(rest, "" | "에" | "로" | "의"))
    })
}

fn number(token: &str, suffixes: &[&str]) -> Option<u32> {
    let digits = suffixes
        .iter()
        .find_map(|suffix| token.strip_suffix(suffix))
        .unwrap_or(token);
    (matches!(digits.len(), 1 | 2) && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
}

fn month(token: &str) -> Option<u32> {
    let at = MONTHS.iter().position(|month| {
        token == *month
            || month.starts_with(token) && token.len() == 3
            || token == "sept" && *month == "september"
    })?;
    u32::try_from(at + 1).ok()
}

fn year(token: &str) -> Option<u32> {
    (token.len() == 4 && (token.starts_with("19") || token.starts_with("20")))
        .then(|| token.parse().ok())
        .flatten()
}

/// The day meant, not after `today`. Without a year it is the latest such day.
fn day(today: &str, year: Option<u32>, month: u32, day: u32) -> Option<String> {
    let at = |year: u32| format!("{year:04}-{month:02}-{day:02}");
    let text = if let Some(year) = year {
        at(year)
    } else {
        let now: u32 = today.get(..4)?.parse().ok()?;
        let this = at(now);
        if this.as_str() > today {
            at(now - 1)
        } else {
            this
        }
    };
    (is_valid_date(&text) && text.as_str() <= today).then_some(text)
}

/// The day of an English date at the start of `tokens`, and how many tokens it takes.
fn english_date(tokens: &[&str], today: &str) -> Option<(String, usize)> {
    let first = *tokens.first()?;
    if is_valid_date(first) {
        return (first <= today).then(|| (first.to_owned(), 1));
    }
    let ordinal = |token: &str| number(token, &["st", "nd", "rd", "th"]);
    let (month, number, mut used) = if let Some(month) = month(first) {
        (month, ordinal(tokens.get(1)?)?, 2)
    } else {
        let number = ordinal(first)?;
        let of = usize::from(tokens.get(1) == Some(&"of"));
        (month(tokens.get(1 + of)?)?, number, 2 + of)
    };
    let year = tokens.get(used).and_then(|token| year(token));
    used += usize::from(year.is_some());
    Some((day(today, year, month, number)?, used))
}

/// The one "since <day>" of a sentence's tokens, which are removed from it.
fn since(tokens: &mut Vec<&str>, today: &str) -> Option<String> {
    let mut markers =
        (0..tokens.len()).filter(|&at| tokens[at] == "since" || korean_marker(tokens[at]));
    let at = markers.next()?;
    if markers.next().is_some() {
        return None;
    }
    if tokens[at] == "since" {
        let from = at + 1 + usize::from(tokens.get(at + 1) == Some(&"the"));
        let (date, used) = english_date(tokens.get(from..)?, today)?;
        let end = from + used;
        if tokens
            .get(end)
            .is_some_and(|next| matches!(*next, "last" | "next" | "and" | "to"))
        {
            return None;
        }
        tokens.drain(at..end);
        return Some(date);
    }
    let before = |back: usize| at.checked_sub(back).map(|at| tokens[at]);
    let (date, mut start) = match before(1)? {
        iso if is_valid_date(iso) && iso <= today => (iso.to_owned(), at - 1),
        number_of_day => {
            let number_of_day = number(number_of_day.strip_suffix('일')?, &[])?;
            let month = number(before(2)?.strip_suffix('월')?, &[])?;
            let now: u32 = today.get(..4)?.parse().ok()?;
            let named = before(3).and_then(|token| match token {
                "작년" => Some(now - 1),
                "올해" => Some(now),
                _ => year(token.strip_suffix('년')?),
            });
            let start = at - 2 - usize::from(named.is_some());
            (day(today, named, month, number_of_day)?, start)
        }
    };
    if start > 0 && tokens[start - 1] == "지난" {
        start -= 1;
    }
    tokens.drain(start..=at);
    Some(date)
}

struct Question {
    since: String,
    today: String,
    /// What the asking sentence is about, in its order. All of it must be accounted for.
    content: Vec<String>,
    /// What any sentence names: columns named there are shown.
    named: BTreeSet<String>,
    text: String,
    korean: bool,
}

impl Question {
    fn parse(prompt: &str, today: &str) -> Option<Question> {
        if protocol::asks_change(prompt) {
            return None;
        }
        let text = prompt.to_lowercase();
        if words(&text).any(|word| {
            matches!(
                word,
                "only" | "exclude" | "excluding" | "except" | "without"
            )
        }) || ["제외", "빼고"].iter().any(|word| text.contains(word))
        {
            return None;
        }
        let mut asking = sentences(&text).into_iter().filter(|sentence| {
            tokens(sentence)
                .iter()
                .any(|token| *token == "since" || korean_marker(token))
        });
        let sentence = asking.next()?;
        if asking.next().is_some()
            || sentence.contains("n't")
            || sentence.contains("n’t")
            || words(sentence).any(|word| {
                matches!(
                    word,
                    "not"
                        | "never"
                        | "no"
                        | "or"
                        | "nor"
                        | "but"
                        | "before"
                        | "until"
                        | "till"
                        | "between"
                        | "through"
                        | "unless"
                        | "than"
                )
            })
            || ["않", "못", "이전", "까지", "안 "]
                .iter()
                .any(|word| sentence.contains(word))
            || !(words(sentence)
                .any(|word| matches!(word, "which" | "what" | "list" | "show" | "many"))
                || ASKING
                    .iter()
                    .chain(&["몇"])
                    .any(|word| sentence.contains(word)))
        {
            return None;
        }
        let mut rest = tokens(sentence);
        let since = since(&mut rest, today)?;
        let content = rest
            .iter()
            .flat_map(|token| words(token))
            .filter(|word| !filler(word))
            .map(concept)
            .collect::<Vec<_>>();
        if content.is_empty() {
            return None;
        }
        Some(Question {
            since,
            today: today.to_owned(),
            content,
            named: words(&text).map(concept).collect(),
            korean: hangul(&text),
            text,
        })
    }

    /// Whether it asks about things applied for or sent in.
    fn applying(&self) -> bool {
        self.content.iter().any(|c| c == "apply" || c == "submit")
    }

    /// Whether the asking sentence speaks of a lowercase word of a name.
    fn about(&self, word: &str) -> bool {
        let wanted = concept(word);
        self.content
            .iter()
            .any(|c| *c == wanted || hangul(word) && c.starts_with(word))
    }
}

struct Plan {
    database: String,
    title: String,
    date: String,
    /// Checkboxes that must be checked.
    checked: Vec<String>,
    /// Columns shown beside the date.
    columns: Vec<String>,
    /// The column the question asks for, counted apart from the records.
    subject: Option<String>,
}

enum Fit {
    No,
    Plan(Plan),
    /// The database fits, but its columns leave open what is meant.
    Unclear(String, String, Vec<String>),
}

/// The words of a column's name that tell what it holds.
fn core(name: &str) -> Vec<String> {
    let name = name.to_lowercase();
    words(&name)
        .filter(|word| !matches!(*word, "title" | "name" | "이름" | "명"))
        .map(str::to_owned)
        .collect()
}

/// A word of a date column's name that says nothing about what happened that day.
fn neutral(word: &str) -> bool {
    matches!(concept(word).as_str(), "date" | "on" | "of" | "일")
}

/// The date columns whose name says what was asked and nothing else: not "Apply by".
fn saying<'a>(dates: &[&'a PropDef], wanted: impl Fn(&str) -> bool) -> Vec<&'a PropDef> {
    dates
        .iter()
        .copied()
        .filter(|prop| {
            let name = core(&prop.name);
            name.iter().any(|word| wanted(&concept(word)))
                && name
                    .iter()
                    .all(|word| neutral(word) || wanted(&concept(word)))
        })
        .collect()
}

#[allow(clippy::too_many_lines)]
fn fit(question: &Question, id: &str, title: &str, props: &[&PropDef]) -> Fit {
    let title_words: BTreeSet<String> = words(&title.to_lowercase()).map(concept).collect();
    let dates: Vec<&PropDef> = props
        .iter()
        .copied()
        .filter(|prop| prop.kind == PropType::Date)
        .collect();
    let mut matched = saying(&dates, |c| {
        c != "date" && question.content.iter().any(|seen| seen == c)
    });
    if matched.is_empty() && question.applying() {
        matched = saying(&dates, |c| matches!(c, "apply" | "submit"));
    }
    let titled = question
        .content
        .iter()
        .any(|c| title_words.contains(c.as_str()));
    let mut unclear = Vec::new();
    let date = match matched[..] {
        [date] => Some(date),
        [] if !titled || dates.is_empty() => return Fit::No,
        [] => match dates[..] {
            [date] if core(&date.name).iter().all(|word| neutral(word)) => Some(date),
            _ => {
                unclear = dates.iter().map(|prop| prop.name.clone()).collect();
                None
            }
        },
        _ => {
            unclear = matched.iter().map(|prop| prop.name.clone()).collect();
            None
        }
    };

    let mut checked = Vec::new();
    let mut submission = Vec::new();
    for prop in props.iter().filter(|prop| prop.kind == PropType::Checkbox) {
        let name = core(&prop.name);
        if name.is_empty() {
            continue;
        }
        let state = question.applying()
            && name
                .iter()
                .any(|w| matches!(concept(w).as_str(), "apply" | "submit"))
            && name.iter().all(|w| {
                matches!(
                    concept(w).as_str(),
                    "apply" | "submit" | "yes" | "don" | "완료" | "여부"
                )
            });
        if state {
            submission.push(prop.name.clone());
        } else if name.iter().all(|word| question.about(word)) {
            checked.push(prop.name.clone());
        }
    }
    if submission.len() > 1 {
        unclear.clone_from(&submission);
    }
    checked.append(&mut submission);

    let mut columns: Vec<(usize, bool, String)> = Vec::new();
    for prop in props {
        // Days are compared or nothing: a column of edit times must not explain "edited".
        if matches!(
            prop.kind,
            PropType::Date
                | PropType::Created
                | PropType::Edited
                | PropType::Checkbox
                | PropType::Button
        ) {
            continue;
        }
        let name = core(&prop.name);
        let named = !name.is_empty()
            && name.iter().all(|word| {
                question.named.contains(&concept(word))
                    || hangul(word) && question.text.contains(word.as_str())
            });
        if !named {
            continue;
        }
        let asked = name.iter().all(|word| question.about(word));
        let at = question
            .content
            .iter()
            .position(|c| {
                name.iter()
                    .any(|word| *c == concept(word) || c.starts_with(word))
            })
            .unwrap_or(usize::MAX);
        columns.push((at, asked, prop.name.clone()));
    }
    columns.sort_by_key(|(at, ..)| *at);

    let mut known = title_words;
    let used = date
        .map(|date| &date.name)
        .into_iter()
        .chain(&unclear)
        .chain(&checked)
        .chain(columns.iter().map(|(.., name)| name));
    for name in used {
        known.extend(core(name).iter().map(|word| concept(word)));
    }
    // Applying and sending in an application are one act.
    let acted = known.contains("apply") || known.contains("submit");
    let explained = question.content.iter().all(|c| {
        known.contains(c.as_str())
            || acted && matches!(c.as_str(), "apply" | "submit")
            || hangul(c) && known.iter().any(|word| hangul(word) && c.starts_with(word))
    });
    if !explained {
        return Fit::No;
    }
    let Some(date) = date.filter(|_| unclear.is_empty()) else {
        return Fit::Unclear(id.to_owned(), title.to_owned(), unclear);
    };
    Fit::Plan(Plan {
        database: id.to_owned(),
        title: title.to_owned(),
        date: date.name.clone(),
        checked,
        subject: columns
            .iter()
            .find(|(_, asked, _)| *asked)
            .map(|(.., name)| name.clone()),
        columns: columns.into_iter().map(|(.., name)| name).collect(),
    })
}

/// Every readable database the question could be about.
fn fits(vault: &Vault, access: &Access<'_>, question: &Question) -> Vec<Fit> {
    let view = access.scope.view(vault);
    let mut found: Vec<_> = vault
        .index()
        .state
        .pages
        .values()
        .filter(|page| page.kind == PageKind::Database && view.permits_indexed(&page.id))
        .collect();
    found.sort_by(|a, b| (a.display_title(), &a.id).cmp(&(b.display_title(), &b.id)));
    found
        .into_iter()
        .filter_map(|page| {
            let props: Vec<_> = page
                .database
                .as_ref()?
                .properties
                .iter()
                .filter(|prop| view.shows_property(prop))
                .collect();
            Some(fit(question, &page.id, page.display_title(), &props))
        })
        .filter(|fit| !matches!(fit, Fit::No))
        .collect()
}

fn link(title: &str) -> String {
    let title = clip(title);
    if title.contains(['[', ']', '|']) {
        format!("\"{title}\"")
    } else {
        format!("[[{title}]]")
    }
}

fn reply(outcome: FfiAssistantOutcome, text: String, citations: Vec<String>) -> Answer {
    Answer {
        reply: text,
        edits: Vec::new(),
        notices: Vec::new(),
        outcome,
        citations,
        calendar_drafts: Vec::new(),
        review: false,
    }
}

/// Asks which database or column is meant, without counting anything.
fn clarify(talk: &mut Talk<'_>, question: &Question, found: &[Fit]) -> Answer {
    let shared = talk.shared;
    let vault = lock(&shared.vault);
    let mut titles = Vec::new();
    let mut columns = Vec::new();
    for fit in found {
        let (id, title) = match fit {
            Fit::Plan(plan) => (&plan.database, &plan.title),
            Fit::Unclear(id, title, unclear) => {
                columns.clone_from(unclear);
                (id, title)
            }
            Fit::No => continue,
        };
        // The name goes into the conversation.
        talk.access.sent(&vault, id, false);
        titles.push(link(title));
    }
    let several = titles.len() > 1;
    let titles = titles.join(", ");
    let columns = columns
        .iter()
        .map(|name| clip(name))
        .collect::<Vec<_>>()
        .join(", ");
    let text = match (question.korean, several) {
        (false, true) => {
            format!("Several databases could answer this: {titles}. Which one do you mean?")
        }
        (false, false) => format!(
            "I can't tell which column of {titles} decides this. It could use: {columns}. Which one should I use?"
        ),
        (true, true) => format!(
            "이 질문에 해당할 수 있는 데이터베이스가 여러 개예요: {titles}. 어느 것을 볼까요?"
        ),
        (true, false) => format!(
            "{titles}에서 어느 열을 기준으로 해야 할지 알 수 없어요: {columns}. 어느 열을 볼까요?"
        ),
    };
    reply(FfiAssistantOutcome::NeedsClarification, text, Vec::new())
}

#[derive(Default)]
struct Fetched {
    items: Vec<Value>,
    /// Why records may be missing, apart from paging.
    gaps: BTreeSet<String>,
    whole: bool,
}

/// All replies of one query, through the same dispatch as a model's call. `None` when the first one fails.
fn fetch(
    talk: &mut Talk<'_>,
    mut arguments: Map<String, Value>,
    remaining: &mut usize,
    reserve: usize,
) -> Option<Fetched> {
    let tool = registry::find(QUERY_DATABASE)?;
    let mut fetched = Fetched::default();
    for page in 0..remaining.saturating_sub(reserve) {
        *remaining -= 1;
        if (talk.stop)() {
            return None;
        }
        let call = protocol::Call {
            id: format!("records-{remaining}"),
            tool,
            arguments: arguments.clone(),
        };
        let mut result = talk.execute(&call);
        if result.get("error").is_some() {
            return (page > 0).then_some(fetched);
        }
        let reply = result.get_mut("result")?;
        for gap in reply["gaps"].as_array().into_iter().flatten() {
            if let Some(reason) = gap["reason"].as_str().filter(|reason| *reason != "budget") {
                fetched.gaps.insert(reason.to_owned());
            }
        }
        if let Value::Array(items) = reply["items"].take() {
            fetched.items.extend(items);
        }
        let Some(cursor) = reply["next_cursor"].as_str() else {
            fetched.whole = reply["counts_complete"] == true;
            break;
        };
        arguments.insert("cursor".into(), cursor.into());
    }
    Some(fetched)
}

fn shown(value: &Value) -> Option<String> {
    let text = match value {
        Value::Null => return None,
        Value::String(text) => clip(text),
        Value::Array(items) => items
            .iter()
            .filter_map(shown)
            .collect::<Vec<_>>()
            .join(", "),
        value => value.to_string(),
    };
    (!text.is_empty()).then_some(text)
}

/// The values of a record's subject, several for a multi-select.
fn subjects(item: &Value, column: &str) -> Vec<String> {
    match &item["values"][column] {
        Value::Array(items) => items.iter().filter_map(shown).collect(),
        value => shown(value).into_iter().collect(),
    }
}

fn line(item: &Value, columns: &[String], korean: bool) -> String {
    let title = item["source"]["title"].as_str().unwrap_or_default();
    let fields: Vec<_> = columns
        .iter()
        .map(|column| {
            let value = shown(&item["values"][column]).unwrap_or_else(|| {
                let unreadable = item["unreadable"].get(column).is_some();
                match (korean, unreadable) {
                    (false, false) => "not set".into(),
                    (false, true) => "unreadable".into(),
                    (true, false) => "없음".into(),
                    (true, true) => "읽을 수 없음".into(),
                }
            });
            format!("{}: {value}", clip(column))
        })
        .collect();
    if fields.is_empty() {
        format!("- {}", link(title))
    } else {
        format!("- {}: {}", link(title), fields.join("; "))
    }
}

fn plural(word: &str, count: usize) -> String {
    let word = word.to_lowercase();
    if count == 1 || hangul(&word) {
        return word;
    }
    if let Some(stem) = word.strip_suffix('y')
        && !stem.ends_with(['a', 'e', 'i', 'o', 'u'])
    {
        return format!("{stem}ies");
    }
    if word.ends_with(['s', 'x']) || word.ends_with("ch") || word.ends_with("sh") {
        format!("{word}es")
    } else {
        format!("{word}s")
    }
}

/// The reply, from what the two queries delivered: the records in range, and those whose date cannot say.
#[allow(clippy::too_many_lines)]
fn compose(question: &Question, plan: &Plan, found: &Fetched, unknown: &Fetched) -> (String, bool) {
    let korean = question.korean;
    let count = found.items.len();
    let date = clip(&plan.date);
    let unsure = !unknown.items.is_empty()
        || !found.gaps.is_empty()
        || !unknown.gaps.is_empty()
        || !found.whole
        || !unknown.whole;
    let least = match (unsure, korean) {
        (false, _) => "",
        (true, false) => "at least ",
        (true, true) => "최소 ",
    };
    let noun = match (question.applying(), korean) {
        (true, false) => plural("application", count),
        (false, false) => plural("record", count),
        (true, true) => "지원".into(),
        (false, true) => "기록".into(),
    };
    let mut total = if korean {
        format!("{least}{noun} {count}건")
    } else {
        format!("{least}{count} {noun}")
    };
    let mut unnamed = 0;
    if let Some(subject) = &plan.subject
        && count > 0
    {
        let mut distinct = BTreeSet::new();
        for item in &found.items {
            let values = subjects(item, subject);
            unnamed += usize::from(values.is_empty());
            distinct.extend(values.iter().map(|value| value.to_lowercase()));
        }
        let least = match (unsure || unnamed > 0, korean) {
            (false, _) => "",
            (true, false) => "at least ",
            (true, true) => "최소 ",
        };
        let name = clip(subject);
        let distinct = distinct.len();
        total.push_str(&if korean {
            format!(", {least}서로 다른 {name} {distinct}개")
        } else {
            format!(", {least}{distinct} distinct {}", plural(&name, distinct))
        });
    }
    if let Some(first) = total.get(..1).map(str::to_uppercase) {
        total.replace_range(..1, &first);
    }
    let checked = plan
        .checked
        .iter()
        .map(|name| clip(name))
        .collect::<Vec<_>>()
        .join(", ");
    let database = link(&plan.title);
    let (since, today) = (&question.since, &question.today);
    let mut text = if korean {
        let checked = if checked.is_empty() {
            String::new()
        } else {
            format!(", {checked} 체크됨")
        };
        format!("**{total}** ({database}, {date} {since}부터 {today}까지{checked})")
    } else {
        let checked = if checked.is_empty() {
            String::new()
        } else {
            format!(" ({checked} checked)")
        };
        format!("**{total}** in {database}, with {date} from {since} through {today}{checked}.")
    };
    let mut columns = plan.columns.clone();
    columns.push(plan.date.clone());
    if count > 0 {
        text.push('\n');
    }
    for item in found.items.iter().take(LINES) {
        text.push('\n');
        text.push_str(&line(item, &columns, korean));
    }
    let mut note = |english: String, translated: String| {
        text.push_str("\n\n");
        text.push_str(if korean { &translated } else { &english });
    };
    if count > LINES {
        note(
            format!("Only the first {LINES} are listed."),
            format!("처음 {LINES}건만 적었어요."),
        );
    }
    if unnamed > 0 {
        let name = plan.subject.as_deref().map(clip).unwrap_or_default();
        note(
            format!("{unnamed} of them have no {name}."),
            format!("이 중 {unnamed}건은 {name} 값이 없어요."),
        );
    }
    if !unknown.items.is_empty() {
        let number = unknown.items.len();
        let lines: Vec<_> = unknown
            .items
            .iter()
            .take(LINES)
            .map(|item| line(item, &plan.columns, korean))
            .collect();
        let lines = lines.join("\n");
        note(
            format!(
                "Not counted: {number} with a missing or unreadable {date}, which may belong to this range:\n{lines}"
            ),
            format!(
                "{date} 값이 없거나 읽을 수 없어서 세지 않은 기록 {number}건(이 기간에 속할 수 있어요):\n{lines}"
            ),
        );
    }
    let gap = |reason: &str| found.gaps.contains(reason) || unknown.gaps.contains(reason);
    if gap("scope") {
        note(
            "Only the records you included were visible, so this is limited.".into(),
            "포함한 기록만 볼 수 있어서 전체가 아닐 수 있어요.".into(),
        );
    }
    // The records without a readable date are listed above; anything else undecided is a checkbox.
    let undecided = unknown.gaps.contains("undetermined")
        || found.gaps.contains("undetermined") && unknown.items.is_empty();
    if gap("stale") || gap("unreadable") || undecided {
        note(
            "Some records could not be read or decided, so this is incomplete.".into(),
            "읽거나 판단할 수 없는 기록이 있어서 결과가 불완전해요.".into(),
        );
    }
    if !found.whole || !unknown.whole {
        note(
            "Not every record was read, so this is incomplete.".into(),
            "기록을 끝까지 읽지 못해서 결과가 불완전해요.".into(),
        );
    }
    (text, unsure)
}

/// Answers a question for the records of one database since a day, from the records themselves. `None` when it is
/// not such a question, nothing readable fits it, the query fails or the person stopped the turn.
pub(super) fn answer(talk: &mut Talk<'_>, remaining: &mut usize) -> Option<Answer> {
    let request = talk.request.filter(|_| talk.allow_lookups)?;
    let today = &request.local_date;
    let question = Question::parse(&request.prompt, today).or_else(|| {
        // "try again?" asks to finish the earlier question; a prompt with its own day does not.
        let prompt = request.prompt.to_lowercase();
        let dated = tokens(&prompt)
            .iter()
            .any(|token| *token == "since" || korean_marker(token));
        talk.resumed
            .filter(|_| !dated)
            .and_then(|goal| Question::parse(goal, today))
    })?;
    let readable = fits(&lock(&talk.shared.vault), &talk.access, &question);
    let plan = match &readable[..] {
        [] => return None,
        [Fit::Plan(plan)] => plan,
        _ => return Some(clarify(talk, &question, &readable)),
    };

    let checked: Vec<Value> = plan
        .checked
        .iter()
        .map(|name| json!({"property": name, "op": "checked"}))
        .collect();
    let arguments = |date: Value, select: &[&String], sort: bool| {
        let mut all = checked.clone();
        all.push(date);
        let mut arguments = Map::new();
        arguments.insert("database".into(), plan.database.as_str().into());
        arguments.insert("filter".into(), json!({"all": all}));
        arguments.insert("select".into(), json!(select));
        if sort {
            arguments.insert(
                "sort".into(),
                json!([{"property": plan.date, "dir": "asc"}]),
            );
        }
        arguments
    };
    let range = json!({"all": [
        {"property": plan.date, "op": "gte", "value": question.since},
        {"property": plan.date, "op": "lte", "value": question.today},
    ]});
    let undated = json!({"any": [
        {"property": plan.date, "op": "empty"},
        {"property": plan.date, "op": "unreadable"},
    ]});
    let mut select: Vec<&String> = plan.columns.iter().collect();
    let without_date = arguments(undated, &select, false);
    select.push(&plan.date);
    let found = fetch(talk, arguments(range, &select, true), remaining, 1)?;
    let unknown = fetch(talk, without_date, remaining, 0)?;

    let ids: Vec<String> = std::iter::once(plan.database.as_str())
        .chain(
            found
                .items
                .iter()
                .chain(&unknown.items)
                .filter_map(|item| item["source"]["id"].as_str()),
        )
        .map(str::to_owned)
        .collect();
    let vault = lock(&talk.shared.vault);
    if !ids.iter().all(|id| talk.access.can_cite(&vault, id)) {
        let text = if question.korean {
            "읽는 동안 기록이 바뀌었어요. 다시 물어봐 주세요."
        } else {
            "The records changed while I was reading them. Ask again."
        };
        return Some(reply(
            FfiAssistantOutcome::Incomplete,
            text.into(),
            Vec::new(),
        ));
    }
    let (text, unsure) = compose(&question, plan, &found, &unknown);
    let outcome = if unsure {
        FfiAssistantOutcome::Incomplete
    } else if found.items.is_empty() {
        FfiAssistantOutcome::NoMatch
    } else {
        FfiAssistantOutcome::Answered
    };
    Some(reply(outcome, text, ids))
}

#[cfg(test)]
mod tests;
