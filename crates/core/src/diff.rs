//! Difference between two versions of a page file, for the history view and the agent inbox.
//! A pure function of two byte strings: the frontmatter is compared key by key, the body
//! line by line with three lines of context, and a removed line that an added line replaces is
//! compared word by word so a view can emphasize what changed inside it.
//!
//! Line endings are compared as LF and a byte-order mark is ignored, so a version that differs
//! only in them is `identical`. Invalid UTF-8 is read lossily, as the envelope does (UTF-2).

use crate::envelope::decode;
use crate::frontmatter::split_frontmatter;
use crate::frontmatter_patch::split_frontmatter_keys;

/// Lines of unchanged text kept around each change.
const CONTEXT: usize = 3;
/// A line diff needing more edits than this is not computed: the lines between the common head
/// and tail are shown as removed, then added. The search keeps `O(D^2)` integers; 2 000 edits
/// bound it at about 16 MB, and a page that differs this much is rewritten, not edited.
const MAX_EDITS: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    Context,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffKind,
    /// The line without its terminator.
    pub text: String,
    /// The changed parts of a modified line, as UTF-16 offsets `[start, end)` into `text`,
    /// ascending and not touching. Empty for a context line and for a line that has no
    /// counterpart (a wholly added or removed line).
    pub changed: Vec<(u32, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    /// The 1-based body line the hunk starts at in the old version.
    pub old_start: u32,
    /// The 1-based body line the hunk starts at in the new version.
    pub new_start: u32,
    pub lines: Vec<DiffLine>,
}

/// A frontmatter key whose value differs. `old` is `None` for an added key, `new` for a
/// removed one; the text is the YAML value as written, without the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyChange {
    pub key: String,
    pub old: Option<String>,
    pub new: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageDiff {
    pub frontmatter: Vec<KeyChange>,
    pub hunks: Vec<Hunk>,
    /// Neither the frontmatter nor the body differs, line endings aside.
    pub identical: bool,
}

/// The difference from `old` to `new`.
///
/// A frontmatter whose keys cannot be split (`split_frontmatter_keys` declines it) is compared
/// as one value under the key `frontmatter`.
pub fn diff_pages(old: &[u8], new: &[u8]) -> PageDiff {
    let (old_text, new_text) = (normalized(old), normalized(new));
    let (old_split, new_split) = (split_frontmatter(&old_text), split_frontmatter(&new_text));
    let frontmatter = frontmatter_changes(&old_split.yaml, &new_split.yaml);
    let hunks = body_hunks(&old_split.body, &new_split.body);
    PageDiff {
        identical: frontmatter.is_empty() && hunks.is_empty(),
        frontmatter,
        hunks,
    }
}

/// The text with LF line ends and no byte-order mark.
fn normalized(bytes: &[u8]) -> String {
    let (text, _, _) = decode(bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    text.replace("\r\n", "\n").replace('\r', "\n")
}

// ---------------------------------------------------------------------------------------------
// Frontmatter
// ---------------------------------------------------------------------------------------------

fn frontmatter_changes(old_yaml: &str, new_yaml: &str) -> Vec<KeyChange> {
    let (Some(old), Some(new)) = (key_values(old_yaml), key_values(new_yaml)) else {
        return if old_yaml.trim() == new_yaml.trim() {
            Vec::new()
        } else {
            vec![KeyChange {
                key: "frontmatter".to_owned(),
                old: Some(old_yaml.trim().to_owned()),
                new: Some(new_yaml.trim().to_owned()),
            }]
        };
    };
    let mut changes = Vec::new();
    for (key, before) in &old {
        match new.iter().find(|(k, _)| k == key) {
            Some((_, after)) if after == before => {}
            Some((_, after)) => changes.push(KeyChange {
                key: key.clone(),
                old: Some(before.clone()),
                new: Some(after.clone()),
            }),
            None => changes.push(KeyChange {
                key: key.clone(),
                old: Some(before.clone()),
                new: None,
            }),
        }
    }
    for (key, after) in &new {
        if !old.iter().any(|(k, _)| k == key) {
            changes.push(KeyChange {
                key: key.clone(),
                old: None,
                new: Some(after.clone()),
            });
        }
    }
    changes
}

/// The keys of a frontmatter YAML in file order with their value text; `None` when the keys
/// cannot be split.
fn key_values(yaml: &str) -> Option<Vec<(String, String)>> {
    let entries = split_frontmatter_keys(yaml)?;
    entries
        .into_iter()
        .map(|(key, range)| Some((key, value_text(yaml.get(range)?))))
        .collect()
}

/// The value of one frontmatter entry as written: the text after the key's colon, then the
/// continuation lines with their common indentation removed. The comment and blank lines the
/// entry owns above its key are not part of the value.
fn value_text(entry: &str) -> String {
    let mut lines = entry
        .lines()
        .skip_while(|l| l.trim().is_empty() || l.trim_start().starts_with('#'));
    let Some(first) = lines.next() else {
        return String::new();
    };
    let rest = first.get(separator_end(first)..).unwrap_or("").trim();
    let continuation: Vec<&str> = lines.collect();
    let indent = continuation
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    let mut out = String::from(rest);
    for line in continuation {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line.get(indent.min(line.len())..).unwrap_or("").trim_end());
    }
    out.trim().to_owned()
}

/// Byte offset just after the colon that ends the key on `line`: the first colon followed by a
/// space or the end of the line, outside a quoted key.
fn separator_end(line: &str) -> usize {
    let bytes = line.as_bytes();
    let mut i = 0;
    if let Some(&quote @ (b'"' | b'\'')) = bytes.first() {
        i = 1;
        while i < bytes.len() {
            if quote == b'"' && bytes[i] == b'\\' {
                i += 2;
                continue;
            }
            if bytes[i] == quote {
                // YAML escapes a quote inside single quotes by doubling it.
                if quote == b'\'' && bytes.get(i + 1) == Some(&b'\'') {
                    i += 2;
                    continue;
                }
                i += 1;
                break;
            }
            i += 1;
        }
    }
    while i < bytes.len() {
        if bytes[i] == b':' && bytes.get(i + 1).is_none_or(|b| matches!(b, b' ' | b'\t')) {
            return i + 1;
        }
        i += 1;
    }
    line.len()
}

// ---------------------------------------------------------------------------------------------
// Body
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    /// Old index, new index.
    Equal(usize, usize),
    Delete(usize),
    Insert(usize),
}

fn lines_of(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    lines
}

fn body_hunks(old: &str, new: &str) -> Vec<Hunk> {
    let (old_lines, new_lines) = (lines_of(old), lines_of(new));
    let ops = line_ops(&old_lines, &new_lines);
    hunks_of(&ops, &old_lines, &new_lines)
}

/// The edit script from `old` to `new`, equal lines included, in order.
fn line_ops(old: &[&str], new: &[&str]) -> Vec<Op> {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (old_mid, new_mid) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);

    let mut ops: Vec<Op> = (0..head).map(|i| Op::Equal(i, i)).collect();
    let middle = edit_script(old_mid, new_mid).unwrap_or_else(|| {
        (0..old_mid.len())
            .map(Op::Delete)
            .chain((0..new_mid.len()).map(Op::Insert))
            .collect()
    });
    ops.extend(middle.into_iter().map(|op| match op {
        Op::Equal(a, b) => Op::Equal(a + head, b + head),
        Op::Delete(a) => Op::Delete(a + head),
        Op::Insert(b) => Op::Insert(b + head),
    }));
    ops.extend((0..tail).map(|i| Op::Equal(old.len() - tail + i, new.len() - tail + i)));
    deletions_first(&mut ops);
    ops
}

/// Myers' shortest edit script over any comparable items, indices relative to the slices;
/// `None` when it needs more than `MAX_EDITS` edits.
fn edit_script<T: PartialEq>(a: &[T], b: &[T]) -> Option<Vec<Op>> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    if n == 0 || m == 0 {
        return Some(
            (0..a.len())
                .map(Op::Delete)
                .chain((0..b.len()).map(Op::Insert))
                .collect(),
        );
    }
    let max_d = ((n + m) as usize).min(MAX_EDITS) as isize;
    let offset = max_d + 2;
    let mut v = vec![0isize; (2 * max_d + 5) as usize];
    // trace[d] holds `v` for the diagonals -d-1..=d+1 as it was before round d.
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut found = false;
    'rounds: for d in 0..=max_d {
        trace.push(v[(offset - d - 1) as usize..=(offset + d + 1) as usize].to_vec());
        let mut k = -d;
        while k <= d {
            let at = |k: isize| (offset + k) as usize;
            let mut x = if k == -d || (k != d && v[at(k - 1)] < v[at(k + 1)]) {
                v[at(k + 1)]
            } else {
                v[at(k - 1)] + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[at(k)] = x;
            if x >= n && y >= m {
                found = true;
                break 'rounds;
            }
            k += 2;
        }
    }
    if !found {
        return None;
    }

    let (mut x, mut y) = (n, m);
    let mut ops = Vec::new();
    for d in (0..trace.len() as isize).rev() {
        let at = |k: isize| (k + d + 1) as usize;
        let before = &trace[d as usize];
        let k = x - y;
        let prev_k = if k == -d || (k != d && before[at(k - 1)] < before[at(k + 1)]) {
            k + 1
        } else {
            k - 1
        };
        let (prev_x, prev_y) = (before[at(prev_k)], before[at(prev_k)] - prev_k);
        while x > prev_x && y > prev_y {
            ops.push(Op::Equal(x as usize - 1, y as usize - 1));
            x -= 1;
            y -= 1;
        }
        if d > 0 {
            ops.push(if x == prev_x {
                Op::Insert(prev_y as usize)
            } else {
                Op::Delete(prev_x as usize)
            });
        }
        x = prev_x;
        y = prev_y;
    }
    ops.reverse();
    Some(ops)
}

/// Group the changes of `ops` into hunks with `CONTEXT` lines around them; changes closer than
/// twice that share a hunk.
fn hunks_of(ops: &[Op], old: &[&str], new: &[&str]) -> Vec<Hunk> {
    // Old and new lines consumed before each op: where a hunk that starts there starts.
    let (mut old_before, mut new_before) =
        (Vec::with_capacity(ops.len()), Vec::with_capacity(ops.len()));
    let (mut o, mut n) = (0u32, 0u32);
    for op in ops {
        old_before.push(o);
        new_before.push(n);
        match op {
            Op::Equal(..) => (o, n) = (o + 1, n + 1),
            Op::Delete(_) => o += 1,
            Op::Insert(_) => n += 1,
        }
    }

    let changed: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter(|(_, op)| !matches!(op, Op::Equal(..)))
        .map(|(i, _)| i)
        .collect();
    let mut hunks = Vec::new();
    let mut group_start = 0;
    while group_start < changed.len() {
        let mut group_end = group_start;
        while group_end + 1 < changed.len()
            && changed[group_end + 1] - changed[group_end] <= 2 * CONTEXT
        {
            group_end += 1;
        }
        let from = changed[group_start].saturating_sub(CONTEXT);
        let to = (changed[group_end] + CONTEXT + 1).min(ops.len());
        let mut lines: Vec<DiffLine> = ops[from..to]
            .iter()
            .map(|op| match *op {
                Op::Equal(_, b) => line(DiffKind::Context, new[b]),
                Op::Delete(a) => line(DiffKind::Removed, old[a]),
                Op::Insert(b) => line(DiffKind::Added, new[b]),
            })
            .collect();
        emphasize(&mut lines);
        hunks.push(Hunk {
            old_start: old_before[from] + 1,
            new_start: new_before[from] + 1,
            lines,
        });
        group_start = group_end + 1;
    }
    hunks
}

/// Within each run of changes, the deletions first and then the insertions, so that a replaced
/// stretch reads as one removed block and one added block whatever path the search took.
fn deletions_first(ops: &mut [Op]) {
    let mut at = 0;
    while at < ops.len() {
        if matches!(ops[at], Op::Equal(..)) {
            at += 1;
            continue;
        }
        let end = at
            + ops[at..]
                .iter()
                .take_while(|op| !matches!(op, Op::Equal(..)))
                .count();
        ops[at..end].sort_by_key(|op| matches!(op, Op::Insert(_)));
        at = end;
    }
}

fn line(kind: DiffKind, text: &str) -> DiffLine {
    DiffLine {
        kind,
        text: text.to_owned(),
        changed: Vec::new(),
    }
}

/// Set `changed` on the lines of each removed block and the added block after it, pairing the
/// i-th removed line with the i-th added one; surplus lines have no counterpart.
fn emphasize(lines: &mut [DiffLine]) {
    let mut at = 0;
    while at < lines.len() {
        if lines[at].kind != DiffKind::Removed {
            at += 1;
            continue;
        }
        let removed_end = at
            + lines[at..]
                .iter()
                .take_while(|l| l.kind == DiffKind::Removed)
                .count();
        let added_end = removed_end
            + lines[removed_end..]
                .iter()
                .take_while(|l| l.kind == DiffKind::Added)
                .count();
        for pair in 0..(removed_end - at).min(added_end - removed_end) {
            let (removed, added) = (at + pair, removed_end + pair);
            let (before, after) = changed_words(&lines[removed].text, &lines[added].text);
            lines[removed].changed = before;
            lines[added].changed = after;
        }
        at = added_end;
    }
}

/// A word, a run of whitespace or one other character, with its UTF-16 range in the line.
struct Token<'a> {
    text: &'a str,
    start: u32,
    end: u32,
}

impl PartialEq for Token<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

fn tokens(text: &str) -> Vec<Token<'_>> {
    #[derive(PartialEq, Clone, Copy)]
    enum Class {
        Word,
        Space,
        Other,
    }
    let class = |c: char| {
        if c.is_alphanumeric() || c == '_' {
            Class::Word
        } else if c.is_whitespace() {
            Class::Space
        } else {
            Class::Other
        }
    };
    let mut out: Vec<Token> = Vec::new();
    let mut units = 0u32;
    let mut run: Option<(usize, u32, Class)> = None;
    for (byte, c) in text.char_indices() {
        let this = class(c);
        if let Some((from_byte, from_unit, kind)) = run
            && (kind != this || this == Class::Other)
        {
            out.push(Token {
                text: &text[from_byte..byte],
                start: from_unit,
                end: units,
            });
            run = None;
        }
        if run.is_none() {
            run = Some((byte, units, this));
        }
        units += c.len_utf16() as u32;
    }
    if let Some((from_byte, from_unit, _)) = run {
        out.push(Token {
            text: &text[from_byte..],
            start: from_unit,
            end: units,
        });
    }
    out
}

type Ranges = Vec<(u32, u32)>;

/// The changed ranges of a removed line and of the added line that replaces it.
fn changed_words(old: &str, new: &str) -> (Ranges, Ranges) {
    let (old_tokens, new_tokens) = (tokens(old), tokens(new));
    let whole = |tokens: &[Token]| tokens.last().map(|t| vec![(0, t.end)]).unwrap_or_default();
    let Some(script) = edit_script(&old_tokens, &new_tokens) else {
        return (whole(&old_tokens), whole(&new_tokens));
    };
    let (mut before, mut after) = (Vec::new(), Vec::new());
    for op in script {
        match op {
            Op::Delete(a) => push_range(&mut before, &old_tokens[a]),
            Op::Insert(b) => push_range(&mut after, &new_tokens[b]),
            Op::Equal(..) => {}
        }
    }
    (before, after)
}

/// Add the token's range, joined to the previous one when they touch.
fn push_range(ranges: &mut Vec<(u32, u32)>, token: &Token) {
    match ranges.last_mut() {
        Some(last) if last.1 == token.start => last.1 = token.end,
        _ => ranges.push((token.start, token.end)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(frontmatter: &str, body: &str) -> Vec<u8> {
        format!("---\n{frontmatter}---\n{body}").into_bytes()
    }

    fn kinds(hunk: &Hunk) -> Vec<(DiffKind, &str)> {
        hunk.lines
            .iter()
            .map(|l| (l.kind, l.text.as_str()))
            .collect()
    }

    #[test]
    fn identical_pages_have_no_changes() {
        let bytes = page("id: a\n", "one\ntwo\n");
        let diff = diff_pages(&bytes, &bytes);
        assert!(diff.identical);
        assert!(diff.frontmatter.is_empty() && diff.hunks.is_empty());
    }

    #[test]
    fn line_endings_and_a_byte_order_mark_are_not_a_difference() {
        let lf = page("id: a\n", "one\ntwo\n");
        let mut crlf = b"\xef\xbb\xbf".to_vec();
        crlf.extend_from_slice(b"---\r\nid: a\r\n---\r\none\r\ntwo\r\n");
        assert!(diff_pages(&lf, &crlf).identical);
    }

    #[test]
    fn lone_carriage_return_line_endings_are_not_a_difference() {
        let lf = page("id: a\n", "one\ntwo\n");
        let cr = page("id: a\n", "one\rtwo\r");
        assert!(diff_pages(&lf, &cr).identical);
        let changed = diff_pages(&page("", "a\rb\r"), &page("", "a\nc\n"));
        assert_eq!(
            kinds(&changed.hunks[0]),
            [
                (DiffKind::Context, "a"),
                (DiffKind::Removed, "b"),
                (DiffKind::Added, "c"),
            ]
        );
    }

    #[test]
    fn added_removed_and_changed_lines_come_with_context_and_word_ranges() {
        let old = page("", "alpha\nbeta\ngamma\ndelta\nepsilon\nzeta\neta\ntheta\n");
        let new = page(
            "",
            "alpha\nbeta\ngamma\ndelta\nepsilon\nzeta 한글 here\neta\nextra\ntheta\n",
        );
        let diff = diff_pages(&old, &new);
        assert!(!diff.identical);
        assert_eq!(diff.hunks.len(), 1);
        let hunk = &diff.hunks[0];
        assert_eq!((hunk.old_start, hunk.new_start), (3, 3));
        assert_eq!(
            kinds(hunk),
            [
                (DiffKind::Context, "gamma"),
                (DiffKind::Context, "delta"),
                (DiffKind::Context, "epsilon"),
                (DiffKind::Removed, "zeta"),
                (DiffKind::Added, "zeta 한글 here"),
                (DiffKind::Context, "eta"),
                (DiffKind::Added, "extra"),
                (DiffKind::Context, "theta"),
            ]
        );
        // `zeta` stays; the space, the two Korean letters, the space and `here` are new:
        // UTF-16 [4, 12).
        assert!(
            hunk.lines[3].changed.is_empty(),
            "nothing of the removed line is gone"
        );
        assert_eq!(hunk.lines[4].changed, [(4, 12)]);
        assert!(
            hunk.lines[6].changed.is_empty(),
            "a wholly added line has no counterpart"
        );
    }

    #[test]
    fn word_ranges_count_utf16_units() {
        let old = page("", "a 😀 old tail\n");
        let new = page("", "a 😀 new tail\n");
        let hunk = &diff_pages(&old, &new).hunks[0];
        assert_eq!(hunk.lines[0].changed, [(5, 8)]);
        assert_eq!(hunk.lines[1].changed, [(5, 8)]);
    }

    #[test]
    fn distant_changes_make_separate_hunks_with_their_own_start_lines() {
        let numbered = |skip: &[usize]| {
            (1..=20)
                .filter(|n| !skip.contains(n))
                .map(|n| format!("line {n}\n"))
                .collect::<String>()
        };
        let diff = diff_pages(&page("", &numbered(&[])), &page("", &numbered(&[2, 18])));
        assert_eq!(diff.hunks.len(), 2);
        assert_eq!((diff.hunks[0].old_start, diff.hunks[0].new_start), (1, 1));
        assert_eq!((diff.hunks[1].old_start, diff.hunks[1].new_start), (15, 14));
    }

    #[test]
    fn a_changed_frontmatter_key_is_reported_with_its_old_and_new_value() {
        let old = page(
            "id: a\ntitle: Old\nicon: x\ntags:\n  - one\n  - two\n",
            "body\n",
        );
        let new = page(
            "id: a\ntitle: \"New\"\ntags:\n  - one\n  - three\nstatus: done\n",
            "body\n",
        );
        let diff = diff_pages(&old, &new);
        assert!(!diff.identical);
        assert!(diff.hunks.is_empty());
        let change = |key: &str, old: Option<&str>, new: Option<&str>| KeyChange {
            key: key.into(),
            old: old.map(Into::into),
            new: new.map(Into::into),
        };
        assert_eq!(
            diff.frontmatter,
            [
                change("title", Some("Old"), Some("\"New\"")),
                change("icon", Some("x"), None),
                change("tags", Some("- one\n- two"), Some("- one\n- three")),
                change("status", None, Some("done")),
            ]
        );
    }

    #[test]
    fn a_page_gaining_frontmatter_shows_the_keys_as_added() {
        let diff = diff_pages(b"text\n", &page("id: a\n", "text\n"));
        assert_eq!(diff.frontmatter.len(), 1);
        assert_eq!(diff.frontmatter[0].new.as_deref(), Some("a"));
        assert!(diff.hunks.is_empty());
    }

    #[test]
    fn a_rewrite_beyond_the_edit_limit_is_shown_as_removed_then_added() {
        let a: String = (0..2_500).map(|n| format!("a{n}\n")).collect();
        let b: String = (0..2_500).map(|n| format!("b{n}\n")).collect();
        let diff = diff_pages(a.as_bytes(), b.as_bytes());
        assert_eq!(diff.hunks.len(), 1);
        let lines = &diff.hunks[0].lines;
        assert_eq!(lines.len(), 5_000);
        assert!(lines[..2_500].iter().all(|l| l.kind == DiffKind::Removed));
        assert!(lines[2_500..].iter().all(|l| l.kind == DiffKind::Added));
    }
}
