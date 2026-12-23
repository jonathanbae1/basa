//! One page of an ordered result, its cursor, and what is missing from it.
//!
//! A cursor is a position and a fingerprint of the whole result, not a permission: every page of a result runs the
//! query and its checks again, and a result that differs in any record, revision or argument refuses the cursor.

use std::num::NonZeroUsize;
use std::ops::Range;

use basa_core::ops::hex;
use serde::Serialize;
use serde::ser::{SerializeStruct, Serializer};
use sha2::{Digest, Sha256};

use super::error::{Result, RetrievalError};

const CURSOR_VERSION: &str = "v1";
/// 64 bits: a cursor only has to notice a change, its fingerprint protects nothing.
const FINGERPRINT_BYTES: usize = 8;

/// The identity of a result: the question, then every record of the whole result in order, before paging.
pub struct Fingerprint(Sha256);

impl Fingerprint {
    /// `question` is everything that shapes the result except the limit, the cursor and the budget: the capability's
    /// name, its arguments, and the local day when a date is relative to it.
    pub fn new(question: &[&str]) -> Self {
        let mut fingerprint = Self(Sha256::new());
        for part in question {
            fingerprint.part(part);
        }
        fingerprint
    }

    /// Add the next record of the result. `key` tells apart several items of one page, such as block addresses.
    pub fn record(&mut self, id: &str, revision: Option<&str>, key: &str) {
        self.part(id);
        self.part(revision.unwrap_or_default());
        self.part(key);
    }

    fn part(&mut self, text: &str) {
        // the length keeps ("ab", "c") apart from ("a", "bc")
        self.0.update((text.len() as u64).to_le_bytes());
        self.0.update(text);
    }

    fn finish(self) -> String {
        hex(&self.0.finalize()[..FINGERPRINT_BYTES])
    }
}

/// The `limit` and `cursor` arguments of a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageRequest {
    limit: NonZeroUsize,
    resume: Option<(usize, String)>,
}

impl PageRequest {
    pub fn new(limit: usize, cursor: Option<&str>) -> Result<Self> {
        let limit = NonZeroUsize::new(limit)
            .ok_or_else(|| RetrievalError::bad_argument("limit", "limit is 1 or more"))?;
        let resume = cursor
            .map(|cursor| {
                decode(cursor).ok_or_else(|| {
                    RetrievalError::bad_argument("cursor", "pass a next_cursor unchanged")
                })
            })
            .transpose()?;
        Ok(Self { limit, resume })
    }

    /// The part of a result of `total` records that this request asks for.
    pub fn window(&self, total: usize, result: Fingerprint) -> Result<Window> {
        let fingerprint = result.finish();
        let start = match &self.resume {
            None => 0,
            Some((start, made_for)) if *made_for == fingerprint && *start < total => *start,
            Some(_) => return Err(RetrievalError::cursor_stale()),
        };
        Ok(Window {
            start,
            end: start.saturating_add(self.limit.get()).min(total),
            total,
            fingerprint,
        })
    }
}

fn decode(cursor: &str) -> Option<(usize, String)> {
    let mut parts = cursor.split(':');
    let (version, start, fingerprint) = (parts.next()?, parts.next()?, parts.next()?);
    (version == CURSOR_VERSION && parts.next().is_none() && !fingerprint.is_empty())
        .then_some((start.parse().ok()?, fingerprint.to_owned()))
}

/// Which records to render. Only these need their text read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    start: usize,
    end: usize,
    total: usize,
    fingerprint: String,
}

impl Window {
    pub fn range(&self) -> Range<usize> {
        self.start..self.end
    }
}

/// Why a result may lack records or text. Records that merely wait on a later page are not a gap: `next_cursor` says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Gap {
    /// The caller may not read everything the question covers. Said from its scope alone, whether or not anything was
    /// left out, and never with a number.
    Scope,
    /// Permitted records left out because their file changed after it was indexed.
    Stale { records: usize },
    /// Permitted records left out because their file cannot be read.
    Unreadable { records: usize },
    /// Permitted records left out because a value the question depends on does not fit its column's type, such as words
    /// in a date column, so nobody can say whether they belong.
    Undetermined { records: usize },
    /// Items or text cut to fit the caller's budget.
    Budget,
}

/// Why a record cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    /// Missing, trashed or out of scope. Never told to the caller.
    Hidden,
    /// Its file changed after it was indexed.
    Stale,
    /// Its properties could not be read, so they would look empty.
    Unreadable,
    /// A value the question depends on does not fit its column's type.
    Undetermined,
}

/// The records a result had to leave out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Skipped {
    stale: usize,
    unreadable: usize,
    undetermined: usize,
}

impl Skipped {
    pub fn note(&mut self, skip: Skip) {
        match skip {
            Skip::Hidden => {}
            Skip::Stale => self.stale += 1,
            Skip::Unreadable => self.unreadable += 1,
            Skip::Undetermined => self.undetermined += 1,
        }
    }

    /// The gaps of a result, given `Reader::scope_gap` of what it covers.
    pub fn gaps(self, scope: Option<Gap>) -> Vec<Gap> {
        let mut gaps = Vec::from_iter(scope);
        for (records, gap) in [
            (
                self.stale,
                Gap::Stale {
                    records: self.stale,
                },
            ),
            (
                self.unreadable,
                Gap::Unreadable {
                    records: self.unreadable,
                },
            ),
            (
                self.undetermined,
                Gap::Undetermined {
                    records: self.undetermined,
                },
            ),
        ] {
            if records > 0 {
                gaps.push(gap);
            }
        }
        gaps
    }
}

/// One page of a result.
///
/// Serialized as `total`, `complete`, `counts_complete`, `gaps` when there are any, `next_cursor` when more follows,
/// and `items`.
#[derive(Debug, Clone, PartialEq)]
pub struct Listing<T> {
    items: Vec<T>,
    window: Window,
    gaps: Vec<Gap>,
}

impl<T> Listing<T> {
    /// `items` are the rendered records of `window`, one for each, in order. A record that cannot be shown is left out
    /// before the window is made and counted in a gap.
    pub fn new(window: Window, items: Vec<T>, gaps: Vec<Gap>) -> Self {
        assert_eq!(items.len(), window.range().len(), "one item per record");
        Self {
            items,
            window,
            gaps,
        }
    }

    pub fn items(&self) -> &[T] {
        &self.items
    }

    /// For shortening an item's text in place; add `Gap::Budget` with `cut_text`.
    pub fn items_mut(&mut self) -> &mut [T] {
        &mut self.items
    }

    /// Every record of the result, on this page or not.
    pub fn total(&self) -> usize {
        self.window.total
    }

    pub fn gaps(&self) -> &[Gap] {
        &self.gaps
    }

    /// Whether `total`, and any count or aggregate made from the same records, covers all there is.
    pub fn counts_complete(&self) -> bool {
        self.gaps.iter().all(|gap| *gap == Gap::Budget)
    }

    /// Whether this reply alone holds the whole answer.
    pub fn complete(&self) -> bool {
        self.gaps.is_empty() && self.items.len() == self.window.total
    }

    pub fn next_cursor(&self) -> Option<String> {
        let next = self.window.start + self.items.len();
        (next < self.window.total)
            .then(|| format!("{CURSOR_VERSION}:{next}:{}", self.window.fingerprint))
    }

    /// Keep the first `keep` items; the cursor then resumes at the first one dropped. At least one stays, or a caller
    /// paging through would never advance: when not even one fits, shorten its text or refuse the budget.
    pub fn keep(&mut self, keep: NonZeroUsize) {
        if keep.get() < self.items.len() {
            self.items.truncate(keep.get());
            self.cut_text();
        }
    }

    /// Say that text inside the items was cut to fit a budget.
    pub fn cut_text(&mut self) {
        if !self.gaps.contains(&Gap::Budget) {
            self.gaps.push(Gap::Budget);
        }
    }
}

impl<T: Serialize> Serialize for Listing<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut out = serializer.serialize_struct("Listing", 6)?;
        out.serialize_field("total", &self.total())?;
        out.serialize_field("complete", &self.complete())?;
        out.serialize_field("counts_complete", &self.counts_complete())?;
        if self.gaps.is_empty() {
            out.skip_field("gaps")?;
        } else {
            out.serialize_field("gaps", &self.gaps)?;
        }
        match self.next_cursor() {
            Some(cursor) => out.serialize_field("next_cursor", &cursor)?,
            None => out.skip_field("next_cursor")?,
        }
        out.serialize_field("items", &self.items)?;
        out.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn result(records: &[(&str, &str)]) -> Fingerprint {
        let mut fingerprint = Fingerprint::new(&["rows", "status=done"]);
        for (id, revision) in records {
            fingerprint.record(id, Some(revision), "");
        }
        fingerprint
    }

    fn page(
        records: &[(&str, &str)],
        limit: usize,
        cursor: Option<&str>,
    ) -> Result<Listing<String>> {
        let window = PageRequest::new(limit, cursor)?.window(records.len(), result(records))?;
        let items = records[window.range()]
            .iter()
            .map(|(id, _)| (*id).to_owned())
            .collect();
        Ok(Listing::new(window, items, Vec::new()))
    }

    const ROWS: &[(&str, &str)] = &[("a", "1"), ("b", "1"), ("c", "1"), ("d", "1"), ("e", "1")];

    #[test]
    fn following_the_cursor_visits_every_record_once_even_when_a_budget_cuts_pages() {
        let mut seen = Vec::new();
        let mut cursor = None;
        loop {
            let mut listing = page(ROWS, 3, cursor.as_deref()).unwrap();
            listing.keep(NonZeroUsize::new(2).unwrap());
            assert_eq!(listing.total(), 5);
            assert!(!listing.complete());
            seen.extend_from_slice(listing.items());
            cursor = listing.next_cursor();
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(seen, ["a", "b", "c", "d", "e"]);
    }

    #[test]
    fn a_cursor_is_refused_once_the_result_is_another() {
        let cursor = page(ROWS, 2, None).unwrap().next_cursor().unwrap();
        let edited = [("a", "2"), ("b", "1"), ("c", "1"), ("d", "1"), ("e", "1")];
        let reordered = [("b", "1"), ("a", "1"), ("c", "1"), ("d", "1"), ("e", "1")];
        for other in [&edited[..], &reordered[..], &ROWS[..4], &[]] {
            let error = page(other, 2, Some(&cursor)).unwrap_err();
            assert_eq!(error.reason, "cursor_stale");
        }
        // the page size is not part of the question
        assert_eq!(
            page(ROWS, 9, Some(&cursor)).unwrap().items(),
            ["c", "d", "e"]
        );
    }

    #[test]
    fn a_malformed_page_request_is_a_bad_argument() {
        for cursor in [
            "",
            "v1",
            "v1:2",
            "v1:2:",
            "v2:2:ab",
            "v1:-1:ab",
            "v1:2:ab:c",
        ] {
            let error = PageRequest::new(1, Some(cursor)).unwrap_err();
            assert_eq!(error.reason, "bad_argument", "{cursor}");
        }
        assert_eq!(
            PageRequest::new(0, None).unwrap_err().detail["argument"],
            "limit"
        );
        // well formed, for a position the result does not have
        let cursor = page(ROWS, 2, None).unwrap().next_cursor().unwrap();
        let beyond = cursor.replacen(":2:", ":5:", 1);
        assert_eq!(
            page(ROWS, 2, Some(&beyond)).unwrap_err().reason,
            "cursor_stale"
        );
    }

    #[test]
    fn a_reply_says_what_it_lacks() {
        let whole = page(ROWS, 5, None).unwrap();
        assert_eq!(
            serde_json::to_value(&whole).unwrap(),
            json!({"total": 5, "complete": true, "counts_complete": true, "items": ["a", "b", "c", "d", "e"]})
        );

        let mut cut = page(ROWS, 5, None).unwrap();
        cut.keep(NonZeroUsize::MIN);
        assert!(cut.counts_complete() && !cut.complete());

        let window = PageRequest::new(5, None)
            .unwrap()
            .window(1, result(&ROWS[..1]))
            .unwrap();
        let partial = Listing::new(
            window,
            vec!["a"],
            vec![Gap::Scope, Gap::Stale { records: 2 }],
        );
        assert_eq!(
            serde_json::to_value(&partial).unwrap(),
            json!({
                "total": 1, "complete": false, "counts_complete": false,
                "gaps": [{"reason": "scope"}, {"reason": "stale", "records": 2}],
                "items": ["a"],
            })
        );
    }

    #[test]
    fn a_listing_can_be_flattened_into_a_larger_reply() {
        #[derive(Serialize)]
        struct Rows {
            database: &'static str,
            #[serde(flatten)]
            records: Listing<String>,
        }
        let mut skipped = Skipped::default();
        skipped.note(Skip::Hidden);
        assert_eq!(skipped.gaps(None), []);
        skipped.note(Skip::Undetermined);
        skipped.note(Skip::Undetermined);
        skipped.note(Skip::Unreadable);
        let mut records = page(ROWS, 1, None).unwrap();
        records.gaps = skipped.gaps(Some(Gap::Scope));
        let cursor = records.next_cursor();
        let rows = Rows {
            database: "db",
            records,
        };
        assert_eq!(
            serde_json::to_value(&rows).unwrap(),
            json!({
                "database": "db", "total": 5, "complete": false, "counts_complete": false,
                "gaps": [
                    {"reason": "scope"},
                    {"reason": "unreadable", "records": 1},
                    {"reason": "undetermined", "records": 2},
                ],
                "next_cursor": cursor, "items": ["a"],
            })
        );
    }

    #[test]
    fn an_empty_result_is_complete() {
        let empty = page(&[], 5, None).unwrap();
        assert!(empty.complete() && empty.next_cursor().is_none());
    }
}
