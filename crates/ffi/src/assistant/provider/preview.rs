//! What of a model's output may be read as an instruction or shown before it is whole.

use std::collections::HashSet;

use serde_json::{Map, Value};

use super::{Live, Preview};

/// Markup of tool protocols and thoughts, in the form `fold` gives.
const MARKERS: [&str; 36] = [
    "<|start",
    "<|message",
    "<|channel",
    "<|recipient",
    "<|call",
    "<|end",
    "<|return",
    "<|constrain",
    "<|tool",
    "<|begin",
    "<|im_",
    "<|assistant",
    "<|user",
    "<|system",
    "<|dsml",
    "<||dsml",
    "</|",
    "<function",
    "</function",
    "<tool_call",
    "</tool_call",
    "<tool_response",
    "<invoke",
    "</invoke",
    "<parameter",
    "</parameter",
    "<message>",
    "</message>",
    "<think>",
    "</think>",
    "<thinking>",
    "</thinking>",
    "to=tool_",
    "to=functions.",
    "tool_rows(",
    "dsml|",
];
/// The longest marker, in bytes.
const MARKER_LENGTH: usize = 16;
/// How far a link is held back before its bracket is taken for a plain one.
const LINK_HOLD: usize = 600;

/// Whether `text` holds markup of a tool protocol or of hidden thoughts, outside code.
pub(in crate::assistant) fn protocol_text(text: &str) -> bool {
    Guard::default().check(text, true).is_none()
}

/// `text` as one JSON object and nothing else, with no name given twice in any object of it.
pub(in crate::assistant) fn strict_object(text: &str) -> Option<Map<String, Value>> {
    let Value::Object(object) = serde_json::from_str(text).ok()? else {
        return None;
    };
    unique(text).then_some(object)
}

/// Whether no object in this valid JSON gives a name twice; the parser itself keeps the last one.
fn unique(json: &str) -> bool {
    let bytes = json.as_bytes();
    // the names of each open object; none for an array
    let mut open: Vec<Option<HashSet<String>>> = Vec::new();
    let mut name = false;
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'{' => {
                open.push(Some(HashSet::new()));
                name = true;
            }
            b'[' => {
                open.push(None);
                name = false;
            }
            b'}' | b']' => {
                open.pop();
                name = false;
            }
            b',' => name = matches!(open.last(), Some(Some(_))),
            b'"' => {
                let start = at;
                at += 1;
                while at < bytes.len() && bytes[at] != b'"' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                if name {
                    name = false;
                    let Some(Ok(key)) = json.get(start..=at).map(serde_json::from_str::<String>)
                    else {
                        return false;
                    };
                    if let Some(Some(names)) = open.last_mut()
                        && !names.insert(key)
                    {
                        return false;
                    }
                }
            }
            _ => {}
        }
        at += 1;
    }
    true
}

/// Follows a growing text line by line and says how much of it is safe to show.
#[derive(Default)]
struct Guard {
    /// The start of the first line that is not yet whole.
    at: usize,
    /// The mark and length of the code fence that is open.
    fence: Option<(char, usize)>,
}

impl Guard {
    /// `None` for protocol markup, else how many bytes of `text` can be shown. `done` when no more text comes.
    fn check(&mut self, text: &str, done: bool) -> Option<usize> {
        loop {
            let rest = &text[self.at..];
            if rest.is_empty() {
                return Some(text.len());
            }
            let end = rest.find('\n').map(|end| end + 1);
            let line = &rest[..end.unwrap_or(rest.len())];
            let whole = end.is_some() || done;
            if let Some((mark, length)) = self.fence {
                if !whole {
                    return Some(text.len());
                }
                if closes(line, mark, length) {
                    self.fence = None;
                }
            } else if let Some(fence) = opens(line) {
                if !whole {
                    return Some(text.len());
                }
                self.fence = Some(fence);
            } else {
                let shown = inspect(line, whole)?;
                if !whole {
                    return Some(self.at + shown);
                }
            }
            self.at += line.len();
        }
    }
}

fn opens(line: &str) -> Option<(char, usize)> {
    let body = line.trim_start_matches(' ');
    let mark = body.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let length = body.len() - body.trim_start_matches(mark).len();
    let fence = line.len() - body.len() <= 3
        && length >= 3
        && !(mark == '`' && body[length..].contains('`'));
    fence.then_some((mark, length))
}

fn closes(line: &str, mark: char, length: usize) -> bool {
    let body = line.trim();
    body.len() >= length && body.chars().all(|c| c == mark)
}

/// Where the run of exactly `length` backticks that ends a code span ends in `text`.
fn closing(text: &str, length: usize) -> Option<usize> {
    let mut at = 0;
    while let Some(found) = text[at..].find('`') {
        let start = at + found;
        let run = text[start..].len() - text[start..].trim_start_matches('`').len();
        if run == length {
            return Some(start + run);
        }
        at = start + run;
    }
    None
}

/// The plain form of a character, so that full-width and hidden characters do not disguise a marker.
fn fold(c: char) -> Option<char> {
    match c {
        '\u{200b}'..='\u{200d}' | '\u{feff}' => None,
        '\u{ff01}'..='\u{ff5e}' => {
            char::from_u32(u32::from(c) - 0xfee0).map(|c| c.to_ascii_lowercase())
        }
        '\u{2581}' => Some('_'),
        c => Some(c.to_ascii_lowercase()),
    }
}

/// How much of a line outside a fence can be shown; `None` when it holds markup outside its code spans.
fn inspect(line: &str, whole: bool) -> Option<usize> {
    // the folded text outside code, and for each of its bytes where that character is in `line`
    let mut plain = String::new();
    let mut places = Vec::new();
    let mut shown = line.len();
    let mut at = 0;
    while let Some(c) = line[at..].chars().next() {
        if c == '`' {
            let run = line[at..].len() - line[at..].trim_start_matches('`').len();
            if let Some(end) = closing(&line[at + run..], run) {
                plain.push(' ');
                places.push(at);
                at += run + end;
            } else if whole {
                at += run;
            } else {
                // whether this is code shows when it closes
                shown = at;
                break;
            }
            continue;
        }
        if let Some(folded) = fold(c) {
            plain.push(folded);
            places.resize(plain.len(), at);
        }
        at += c.len_utf8();
    }
    if MARKERS.iter().any(|marker| plain.contains(marker)) {
        return None;
    }
    if !whole {
        let from = plain.len().saturating_sub(MARKER_LENGTH);
        let arriving = (from..plain.len()).find(|&start| {
            plain.is_char_boundary(start)
                && MARKERS
                    .iter()
                    .any(|marker| marker.starts_with(&plain[start..]))
        });
        for start in arriving.into_iter().chain(open_link(&plain)) {
            shown = shown.min(places[start]);
        }
    }
    Some(shown)
}

/// Where a link that is still arriving starts.
fn open_link(plain: &str) -> Option<usize> {
    let word = plain
        .char_indices()
        .rfind(|(_, c)| c.is_whitespace())
        .map_or(0, |(at, c)| at + c.len_utf8());
    let last = &plain[word..];
    let address = (!last.is_empty()
        && (last.contains("://") || "https://".starts_with(last) || "http://".starts_with(last)))
    .then_some(word);

    let mut open = Vec::new();
    let mut pending = None;
    let mut chars = plain.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '[' => open.push(at),
            ']' => {
                if let Some(start) = open.pop()
                    && open.is_empty()
                {
                    match chars.peek().map(|&(_, next)| next) {
                        // its address may follow
                        None => pending = Some(start),
                        Some('(') if !chars.clone().any(|(_, c)| c == ')') => pending = Some(start),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    let bracket = open
        .first()
        .copied()
        .or(pending)
        .filter(|start| plain.len() - start <= LINK_HOLD);
    address.into_iter().chain(bracket).min()
}

enum Stage {
    Start,
    Fields,
    Text,
    Over,
}

/// Shows the `"text"` of an answer object while the object arrives, once the fields before it are admitted.
pub(super) struct Shown<'a> {
    live: Option<&'a Live<'a>>,
    stage: Stage,
    raw: String,
    /// Where reading goes on in `raw`.
    at: usize,
    fields: Map<String, Value>,
    text: String,
    /// How much of `text` was shown.
    sent: usize,
    guard: Guard,
}

impl<'a> Shown<'a> {
    pub fn new(live: Option<&'a Live<'a>>) -> Shown<'a> {
        Shown {
            live,
            stage: Stage::Start,
            raw: String::new(),
            at: 0,
            fields: Map::new(),
            text: String::new(),
            sent: 0,
            guard: Guard::default(),
        }
    }

    pub fn push(&mut self, piece: &str) {
        let Some(live) = self.live else {
            return;
        };
        if matches!(self.stage, Stage::Over) {
            return;
        }
        self.raw.push_str(piece);
        if matches!(self.stage, Stage::Start) {
            self.start();
        }
        if matches!(self.stage, Stage::Fields) {
            self.read_fields(live);
        }
        if matches!(self.stage, Stage::Text) {
            self.decode(live);
        }
    }

    /// Passes on what the provider says the reply took.
    pub fn usage(&self, input: u64, output: u64) {
        if let Some(live) = self.live {
            (live.emit)(Preview::Usage { input, output });
        }
    }

    /// Takes back what was shown; nothing more of this answer is.
    pub fn reset(&mut self) {
        if let Some(live) = self.live
            && self.sent > 0
        {
            (live.emit)(Preview::Reset);
        }
        self.sent = 0;
        self.stage = Stage::Over;
    }

    fn start(&mut self) {
        let mut rest = self.raw.trim_start();
        if let Some(thought) = rest.strip_prefix("<think>") {
            let Some((_, after)) = thought.split_once("</think>") else {
                return;
            };
            rest = after.trim_start();
        } else if "<think>".starts_with(rest) {
            return;
        }
        match rest.chars().next() {
            Some('{') => {
                self.at = self.raw.len() - rest.len() + 1;
                self.stage = Stage::Fields;
            }
            Some(_) => self.stage = Stage::Over,
            None => {}
        }
    }

    fn read_fields(&mut self, live: &Live<'_>) {
        loop {
            let rest = self.raw[self.at..]
                .trim_start_matches(|c: char| c == ',' || c.is_ascii_whitespace());
            if rest.is_empty() {
                return;
            }
            let (name, end) = match first(rest) {
                Ok(Some((Value::String(name), end))) => (name, end),
                Ok(None) => return,
                _ => return self.reset(),
            };
            let rest = rest[end..].trim_start();
            let Some(rest) = rest.strip_prefix(':') else {
                if rest.is_empty() {
                    return;
                }
                return self.reset();
            };
            let rest = rest.trim_start();
            if rest.is_empty() {
                return;
            }
            if name == "text" {
                if rest.starts_with('"') && (live.admit)(&self.fields) {
                    self.at = self.raw.len() - rest.len() + 1;
                    self.stage = Stage::Text;
                } else {
                    self.reset();
                }
                return;
            }
            let (value, end) = match first(rest) {
                Ok(Some(found)) => found,
                Ok(None) => return,
                Err(_) => return self.reset(),
            };
            let after = rest[end..].trim_start();
            // a number is whole only when something follows it
            if after.is_empty() {
                return;
            }
            let repeated = !unique(&rest[..end]) || self.fields.contains_key(&name);
            if repeated || !after.starts_with([',', '}']) {
                return self.reset();
            }
            self.at = self.raw.len() - after.len();
            self.fields.insert(name, value);
        }
    }

    fn decode(&mut self, live: &Live<'_>) {
        let mut closed = false;
        while let Some(c) = self.raw[self.at..].chars().next() {
            match c {
                '"' => {
                    closed = true;
                    break;
                }
                '\\' => match escape(&self.raw.as_bytes()[self.at..]) {
                    Ok(Some((c, length))) => {
                        self.text.push(c);
                        self.at += length;
                    }
                    Ok(None) => break,
                    Err(()) => return self.reset(),
                },
                c if c < ' ' => return self.reset(),
                c => {
                    self.text.push(c);
                    self.at += c.len_utf8();
                }
            }
        }
        let Some(safe) = self.guard.check(&self.text, closed) else {
            return self.reset();
        };
        if safe > self.sent {
            (live.emit)(Preview::Delta(&self.text[self.sent..safe]));
            self.sent = safe;
        }
        if closed {
            self.stage = Stage::Over;
        }
    }
}

/// The JSON value `text` starts with and where it ends; `None` while it is still arriving.
fn first(text: &str) -> Result<Option<(Value, usize)>, serde_json::Error> {
    let mut values = serde_json::Deserializer::from_str(text).into_iter::<Value>();
    match values.next() {
        Some(Ok(value)) => Ok(Some((value, values.byte_offset()))),
        Some(Err(error)) if !error.is_eof() => Err(error),
        _ => Ok(None),
    }
}

/// The character of the string escape `bytes` starts with, and the escape's length; `None` while it is still arriving.
fn escape(bytes: &[u8]) -> Result<Option<(char, usize)>, ()> {
    let Some(&kind) = bytes.get(1) else {
        return Ok(None);
    };
    let c = match kind {
        b'"' => '"',
        b'\\' => '\\',
        b'/' => '/',
        b'b' => '\u{8}',
        b'f' => '\u{c}',
        b'n' => '\n',
        b'r' => '\r',
        b't' => '\t',
        b'u' => return unicode(bytes),
        _ => return Err(()),
    };
    Ok(Some((c, 2)))
}

fn unicode(bytes: &[u8]) -> Result<Option<(char, usize)>, ()> {
    let hex = |digits: &[u8]| {
        std::str::from_utf8(digits)
            .ok()
            .and_then(|digits| u32::from_str_radix(digits, 16).ok())
            .ok_or(())
    };
    if bytes.len() < 6 {
        return Ok(None);
    }
    let mut code = hex(&bytes[2..6])?;
    let mut length = 6;
    if (0xd800..0xdc00).contains(&code) {
        if bytes.len() < 12 {
            return Ok(None);
        }
        let low = hex(&bytes[8..12])?;
        if &bytes[6..8] != br"\u" || !(0xdc00..0xe000).contains(&low) {
            return Err(());
        }
        code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
        length = 12;
    }
    char::from_u32(code).map(|c| Some((c, length))).ok_or(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// Feeds `frame` in pieces of `size` characters. Returns what was on screen after each change.
    fn streamed(frame: &str, size: usize) -> Vec<String> {
        let screen = RefCell::new(vec![String::new()]);
        let admit = |fields: &Map<String, Value>| fields.get("type") == Some(&"answer".into());
        let emit = |preview: Preview<'_>| {
            let mut screen = screen.borrow_mut();
            let now = match preview {
                Preview::Delta(more) => format!("{}{more}", screen.last().unwrap()),
                Preview::Reset => String::new(),
                Preview::Usage { .. } => return,
            };
            screen.push(now);
        };
        let live = Live {
            admit: &admit,
            emit: &emit,
        };
        let mut shown = Shown::new(Some(&live));
        let chars: Vec<char> = frame.chars().collect();
        for piece in chars.chunks(size) {
            shown.push(&piece.iter().collect::<String>());
        }
        screen.into_inner()
    }

    fn answer(text: &str) -> String {
        serde_json::json!({"type": "answer", "items": [{"page": "p"}], "text": text}).to_string()
    }

    fn framed(text: &str) -> String {
        // "type" first, as the model is asked to answer
        let body = answer(text);
        let text = serde_json::to_string(text).unwrap();
        assert!(body.contains(&text));
        format!(r#"{{"type":"answer","items":[{{"page":"p"}}],"text":{text}}}"#)
    }

    #[test]
    fn an_admitted_answer_shows_before_its_frame_ends_in_any_pieces() {
        let text = "Soup 😀 and \"stock\"\nsee [[Soup page]] at https://example.com/a now.";
        let frame = framed(text);
        for size in [1, 2, 3, 7, 1000] {
            let screen = streamed(&frame, size);
            assert_eq!(screen.last().unwrap(), text, "{size}");
            assert!(screen.iter().all(|shown| text.starts_with(shown.as_str())));
        }
        assert!(streamed(&frame, 1).len() > 20);
        // the frame without its end already shows the text
        let cut = &frame[..frame.len() - 8];
        assert!(streamed(cut, 1).last().unwrap().starts_with("Soup 😀"));
        // a surrogate pair split between pieces is one character
        let escaped = r#"{"type":"answer","text":"a\ud83d\ude00b"}"#;
        for size in [1, 5, 9] {
            assert_eq!(streamed(escaped, size).last().unwrap(), "a😀b");
        }
    }

    #[test]
    fn links_show_only_when_whole() {
        let text = "Read [[Long page title]] and [this](https://example.com/x) today";
        let screen = streamed(&framed(text), 1);
        for shown in &screen {
            let open = shown.matches('[').count();
            assert_eq!(open, shown.matches(']').count(), "{shown}");
            assert!(
                !shown.ends_with("](") && !shown.ends_with("https://"),
                "{shown}"
            );
        }
    }

    #[test]
    fn markup_is_never_shown_and_takes_the_preview_back() {
        for bad in [
            "Fine so far. <｜DSML｜function_calls>",
            "Fine so far. <|channel|>analysis",
            "Fine so far. <think>secret",
            "Fine so far. <\u{200b}tool_call>",
        ] {
            let screen = streamed(&framed(bad), 1);
            assert_eq!(screen.last().unwrap(), "", "{bad}");
            assert!(
                screen.iter().all(|shown| !shown.contains(['<', '｜'])),
                "{bad}: {screen:?}"
            );
        }
        let code = "Write `<function>` or:\n```\n<tool_call>\n```\ndone";
        assert_eq!(streamed(&framed(code), 1).last().unwrap(), code);
        assert!(!protocol_text(code));
        assert!(protocol_text("<function=read>"));
        assert!(protocol_text("a ` b <tool_call>"));
    }

    #[test]
    fn nothing_shows_for_a_frame_that_is_not_an_admitted_answer() {
        for frame in [
            r#"{"type":"read","text":"no"}"#,
            r#"{"text":"text first","type":"answer"}"#,
            r#"{"type":"answer","type":"read","text":"no"}"#,
            r#"Sure: {"type":"answer","text":"no"}"#,
            "```json\n{\"type\":\"answer\",\"text\":\"no\"}\n```",
        ] {
            assert_eq!(streamed(frame, 1), [""], "{frame}");
        }
        let thought =
            r#"<think>{"type":"answer","text":"no"}</think>{"type":"answer","text":"yes"}"#;
        assert_eq!(streamed(thought, 1).last().unwrap(), "yes");
    }

    #[test]
    fn a_strict_object_has_each_name_once_and_nothing_around_it() {
        assert!(strict_object(r#"{"a":{"b":1},"c":[{"b":1},{"b":"a\"}"}]}"#).is_some());
        for bad in [
            r#"{"a":1,"a":2}"#,
            r#"{"a":1,"\u0061":2}"#,
            r#"{"a":[{"b":1,"b":1}]}"#,
            r#"{"a":1} {"a":1}"#,
            r#"[{"a":1}]"#,
            r#"{"a":1"#,
        ] {
            assert!(strict_object(bad).is_none(), "{bad}");
        }
    }
}
