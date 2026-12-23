//! Replies that cost no more than they must: a size limit, many reads in one call, and each schema said once.
//!
//! `Budget::fit` runs last, on a finished reply. It can only drop items from the end of the listing or shorten one
//! item's text, and the reply says so. Totals, aggregates, gaps, revisions and errors are out of its reach: when they
//! alone are too large, the call fails and names the size it needs.

use std::io;
use std::num::NonZeroUsize;
use std::ops::{Add, Sub};

use basa_core::cell_values::is_computed_cell;
use basa_core::model::PropType;
use basa_core::ops::RejectCode;
use serde::Serialize;
use serde_json::{Map, Value};

use super::error::{Result, RetrievalError};
use super::listing::{Fingerprint, Listing, PageRequest, Skip, Skipped};
use super::passages::{Extent, PageHit, PageOutline, SectionEntry, extent, is_positional};
use super::reader::{PageText, Reader};
use super::source::{SourceRef, Spot, evidence_revision};
use crate::session::PageRef;

const DEFAULT_TOKENS: usize = 4_000;
/// The most a caller may ask for. `MAX_BYTES` is what `MAX_TOKENS` comes to in ASCII or in Korean.
const MAX_TOKENS: usize = 25_000;
const MAX_BYTES: usize = 75_000;
/// A text is not cut shorter than this, so that reading on takes a sensible number of calls.
const MIN_TEXT_BYTES: usize = 256;
const MAX_READS: usize = 50;

/// The size of something as compact JSON.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Size {
    ascii: usize,
    /// Characters outside ASCII.
    wide: usize,
    bytes: usize,
}

impl Size {
    const COMMA: Self = Self {
        ascii: 1,
        wide: 0,
        bytes: 1,
    };

    pub fn of(value: &impl Serialize) -> Self {
        let mut size = Self::default();
        serde_json::to_writer(&mut size, value)
            .expect("a reply has string keys and no failing field");
        size
    }

    pub fn bytes(self) -> usize {
        self.bytes
    }

    /// An estimate that leans high: a token for three ASCII characters or for one other character. No tokenizer is
    /// asked, so only `bytes` is exact.
    pub fn tokens(self) -> usize {
        self.ascii.div_ceil(3) + self.wide
    }

    /// What `c` takes inside a JSON string.
    fn of_char(c: char) -> Self {
        let ascii = match c {
            '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
            '\0'..='\u{1f}' => 6,
            _ if c.is_ascii() => 1,
            _ => 0,
        };
        Self {
            ascii,
            wide: usize::from(ascii == 0),
            bytes: if ascii == 0 { c.len_utf8() } else { ascii },
        }
    }
}

impl Add for Size {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            ascii: self.ascii + other.ascii,
            wide: self.wide + other.wide,
            bytes: self.bytes + other.bytes,
        }
    }
}

impl Sub for Size {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self {
            ascii: self.ascii - other.ascii,
            wide: self.wide - other.wide,
            bytes: self.bytes - other.bytes,
        }
    }
}

/// Counts what is written to it. A write may end inside a character.
impl io::Write for Size {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let ascii = buf.iter().filter(|byte| byte.is_ascii()).count();
        let continuing = buf.iter().filter(|byte| **byte & 0xC0 == 0x80).count();
        self.ascii += ascii;
        self.wide += buf.len() - ascii - continuing;
        self.bytes += buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The largest reply body a caller takes, before any wrapper of the protocol that carries it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    tokens: usize,
    bytes: usize,
}

impl Budget {
    /// The `max_tokens` (estimated) and `max_bytes` (exact) arguments of a call. Given only one, the other is as large
    /// as it may be.
    pub fn new(max_tokens: Option<usize>, max_bytes: Option<usize>) -> Result<Self> {
        let within = |argument: &str, asked: Option<usize>, most: usize| match asked {
            Some(asked) if asked == 0 || asked > most => Err(RetrievalError::bad_argument(
                argument,
                format!("{argument} is from 1 to {most}"),
            )),
            asked => Ok(asked.unwrap_or(most)),
        };
        let max_tokens = max_tokens.or(max_bytes.is_none().then_some(DEFAULT_TOKENS));
        Ok(Self {
            tokens: within("max_tokens", max_tokens, MAX_TOKENS)?,
            bytes: within("max_bytes", max_bytes, MAX_BYTES)?,
        })
    }

    fn holds(self, size: Size) -> bool {
        size.tokens() <= self.tokens && size.bytes <= self.bytes
    }

    /// Cut `reply` to this budget. After an error the reply is not to be used.
    pub fn fit<R: Fit>(self, reply: &mut R) -> Result<()> {
        let whole = Size::of(reply);
        if self.holds(whole) {
            return Ok(());
        }
        let sizes: Vec<Size> = reply.listing().items().iter().map(Size::of).collect();
        // take items off the end until the rest fits
        let (mut size, mut fitting) = (whole, sizes.len());
        while fitting > 1 && !self.holds(size) {
            fitting -= 1;
            size = size - sizes[fitting] - Size::COMMA;
        }
        let mut keep = NonZeroUsize::new(fitting).unwrap_or(NonZeroUsize::MIN);
        // the gap and the cursor that this adds may take the place of a few more
        loop {
            reply.listing().keep(keep);
            let size = Size::of(reply);
            if self.holds(size) {
                return Ok(());
            }
            match NonZeroUsize::new(keep.get() - 1) {
                Some(fewer) => keep = fewer,
                None => return self.shorten(reply, size),
            }
        }
    }

    /// Cut the text of the only item left, in a reply of `size`.
    fn shorten<R: Fit>(self, reply: &mut R, size: Size) -> Result<()> {
        let listing = reply.listing();
        listing.cut_text();
        let Some(text) = listing.items_mut().first_mut().and_then(Cut::text) else {
            return Err(too_small(size));
        };
        let full = std::mem::take(&mut text.text);
        // no offset that is given in the end has more digits
        text.next = Some(text.from + full.len());
        let mut size = Size::of(reply);
        let mut end = 0;
        for c in full.chars() {
            let longer = size + Size::of_char(c);
            if !self.holds(longer) {
                if end < MIN_TEXT_BYTES {
                    let least = full[end..]
                        .chars()
                        .scan(end, |at, c| {
                            let start = *at;
                            *at += c.len_utf8();
                            (start < MIN_TEXT_BYTES).then(|| Size::of_char(c))
                        })
                        .fold(size, Add::add);
                    return Err(too_small(least));
                }
                break;
            }
            size = longer;
            end += c.len_utf8();
        }
        // never all of `full`: the reply did not fit even without the offset
        let end = good_end(&full[..end]);
        if let Some(text) = reply.listing().items_mut().first_mut().and_then(Cut::text) {
            text.next = Some(text.from + end);
            text.text = full;
            text.text.truncate(end);
        }
        Ok(())
    }
}

/// Where to end a cut text: after its last line or else its last word, unless that gives up more than half.
fn good_end(text: &str) -> usize {
    let after_line = text.trim_end_matches(|c| c != '\n').len();
    let after_word = text.trim_end_matches(|c: char| !c.is_whitespace()).len();
    [after_line, after_word]
        .into_iter()
        .find(|end| *end > text.len() / 2)
        .unwrap_or(text.len())
}

fn too_small(needed: Size) -> RetrievalError {
    let (tokens, bytes) = (needed.tokens(), needed.bytes);
    RetrievalError::new(
        RejectCode::OverLimit,
        "budget_too_small",
        format!(
            "the smallest useful reply is about {tokens} tokens, {bytes} bytes; raise the budget or ask for less"
        ),
    )
    .with("needed_tokens", tokens)
    .with("needed_bytes", bytes)
}

/// A reply that a budget may cut: it has one listing, and everything beside it always stays.
pub trait Fit: Serialize {
    type Item: Serialize + Cut;

    fn listing(&mut self) -> &mut Listing<Self::Item>;
}

impl<T: Serialize + Cut> Fit for Listing<T> {
    type Item = T;

    fn listing(&mut self) -> &mut Listing<T> {
        self
    }
}

/// An item of a listing that a budget cuts.
pub trait Cut {
    /// The text that may be shortened when not even this one item fits. Without one, the item stays whole or is left
    /// to the next page.
    fn text(&mut self) -> Option<&mut Text> {
        None
    }
}

impl Cut for PageHit {}

impl Cut for SectionEntry {}

impl Fit for PageOutline {
    type Item = SectionEntry;

    fn listing(&mut self) -> &mut Listing<SectionEntry> {
        &mut self.sections
    }
}

/// A text that may be cut, and where to read on. To be flattened into its item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Text {
    text: String,
    #[serde(skip)]
    from: usize,
    /// Where the rest starts, in bytes of the whole text. It holds for the revision the text was read at.
    #[serde(rename = "text_next", skip_serializing_if = "Option::is_none")]
    next: Option<usize>,
}

impl Text {
    /// `full` from the offset `from`: 0, or the `text_next` of an earlier reply.
    pub fn new(mut full: String, from: usize) -> Result<Self> {
        if from > 0 {
            if from >= full.len() || !full.is_char_boundary(from) {
                return Err(RetrievalError::bad_argument(
                    "from",
                    "pass a text_next unchanged, with the extent and revision it came with",
                ));
            }
            full.drain(..from);
        }
        Ok(Self {
            text: full,
            from,
            next: None,
        })
    }
}

/// One part of one page to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub page: PageRef,
    pub part: Part,
    /// The `SourceRef::revision` that `part` was found at. Needed when it is an extent or counts blocks or lines.
    pub revision: Option<String>,
    /// The `text_next` of the item to read on, with the extent and revision of that item. 0: from the start.
    pub from: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// The body, without the frontmatter.
    Whole,
    /// `around`: how many transcript lines to add on both sides.
    Spot { spot: Spot, around: usize },
    /// The extent of an earlier item.
    Extent(Extent),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadRequest {
    pub reads: Vec<Read>,
    pub paging: PageRequest,
}

/// The answer to one or more of the reads. `reads` are their positions in the request, from 0.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum ReadItem {
    Text {
        reads: Vec<usize>,
        source: SourceRef,
        extent: Extent,
        #[serde(flatten)]
        text: Text,
    },
    Failed {
        reads: Vec<usize>,
        error: Failure,
    },
}

/// A `RetrievalError` as the replies of the tools spell one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Failure {
    code: RejectCode,
    message: String,
    detail: Map<String, Value>,
}

impl From<RetrievalError> for Failure {
    fn from(mut error: RetrievalError) -> Self {
        error
            .detail
            .insert("reason".to_owned(), error.reason.into());
        Self {
            code: error.code,
            message: error.message,
            detail: error.detail,
        }
    }
}

impl Cut for ReadItem {
    fn text(&mut self) -> Option<&mut Text> {
        match self {
            Self::Text { text, .. } => Some(text),
            Self::Failed { .. } => None,
        }
    }
}

/// What the reads come to, before any text is made.
enum Planned {
    Text {
        reads: Vec<usize>,
        /// Position in the pages read.
        page: usize,
        extent: Extent,
        from: usize,
    },
    Failed {
        read: usize,
        error: RetrievalError,
    },
}

/// Read parts of pages. Each file is read once, and parts of a page that touch or overlap are one item.
///
/// A read that fails is an item too, so that it is counted and paged like the others and stops none of them.
pub fn read(reader: &Reader, request: &ReadRequest) -> Result<Listing<ReadItem>> {
    if request.reads.is_empty() || request.reads.len() > MAX_READS {
        return Err(RetrievalError::bad_argument(
            "reads",
            format!("pass 1 to {MAX_READS} reads"),
        ));
    }
    let mut pages = Vec::new();
    let mut plan = Vec::new();
    let mut skipped = Skipped::default();
    for (at, read) in request.reads.iter().enumerate() {
        match locate(reader, read, &mut pages) {
            Ok((page, extent)) => join(&mut plan, &pages, at, page, extent, read.from),
            Err(error) => {
                match error.reason {
                    "page_changed" => skipped.note(Skip::Stale),
                    "page_unreadable" => skipped.note(Skip::Unreadable),
                    _ => {}
                }
                plan.push(Planned::Failed { read: at, error });
            }
        }
    }

    let mut result = Fingerprint::new(&["read"]);
    for item in &plan {
        match item {
            Planned::Text {
                reads,
                page,
                extent,
                from,
            } => {
                let page = &pages[*page];
                let key = format!("{reads:?} {extent} {from}");
                result.record(&page.meta.id, Some(page.revision), &key);
            }
            Planned::Failed { read, error } => {
                result.record(asked(&request.reads[*read].page), None, error.reason);
            }
        }
    }
    let window = request.paging.window(plan.len(), result)?;
    let range = window.range();
    let mut tail = false;
    let items = plan
        .into_iter()
        .skip(range.start)
        .take(range.len())
        .map(|item| match item {
            Planned::Text {
                reads,
                page,
                extent,
                from,
            } => {
                let page = &pages[page];
                tail |= from > 0;
                match Text::new(extent.text(page), from) {
                    Ok(text) => {
                        let source = reader.source(page.meta);
                        ReadItem::Text {
                            reads,
                            source: match extent.spot(page) {
                                Some(spot) => source.at(spot),
                                None => source,
                            },
                            extent,
                            text,
                        }
                    }
                    Err(error) => ReadItem::Failed {
                        reads,
                        error: error.into(),
                    },
                }
            }
            Planned::Failed { read, error } => ReadItem::Failed {
                reads: vec![read],
                error: error.into(),
            },
        })
        .collect();
    let mut listing = Listing::new(window, items, skipped.gaps(None));
    if tail {
        // what came before `from` is not in this reply
        listing.cut_text();
    }
    Ok(listing)
}

/// The page of a read, by its position in `pages`, and the stretch of it. Whether the caller may read the page is
/// decided before anything else it sent is looked at.
fn locate<'v>(
    reader: &Reader<'_, 'v>,
    read: &Read,
    pages: &mut Vec<PageText<'v>>,
) -> Result<(usize, Extent)> {
    let id = &reader.page(&read.page)?.id;
    let known = pages.iter().position(|page| page.meta.id == *id);
    let at = known.unwrap_or(pages.len());
    if known.is_none() {
        pages.push(reader.read(&read.page)?);
    }
    let page = &pages[at];
    match &read.revision {
        Some(revision) if *revision != evidence_revision(page.revision) => {
            return Err(RetrievalError::page_changed(asked(&read.page)));
        }
        None if match &read.part {
            Part::Whole => false,
            Part::Spot { spot, .. } => is_positional(spot),
            Part::Extent(_) => true,
        } =>
        {
            return Err(RetrievalError::bad_argument(
                "revision",
                "this part holds for one revision only; pass the revision it came with",
            ));
        }
        _ => {}
    }
    if read.from > 0 && !matches!(read.part, Part::Extent(_)) {
        return Err(RetrievalError::bad_argument(
            "from",
            "from needs the extent it came with",
        ));
    }
    let extent = match &read.part {
        Part::Whole => extent(page, None, 0)?,
        Part::Spot { spot, around } => extent(page, Some(spot), *around)?,
        Part::Extent(extent) => {
            extent.check(page)?;
            extent.clone()
        }
    };
    Ok((at, extent))
}

/// Add a stretch to the plan, as one with every planned stretch it touches. What reads on from an offset stays apart:
/// the offset counts from the start of its own extent.
fn join(
    plan: &mut Vec<Planned>,
    pages: &[PageText],
    read: usize,
    page: usize,
    mut extent: Extent,
    from: usize,
) {
    let mut reads = vec![read];
    let mut place = plan.len();
    while let Some((at, union)) = plan.iter().enumerate().find_map(|(at, item)| match item {
        Planned::Text {
            page: other_page,
            extent: other,
            from: 0,
            ..
        } if from == 0 && *other_page == page => Some((at, extent.union(other, &pages[page])?)),
        _ => None,
    }) {
        if let Planned::Text { reads: others, .. } = plan.remove(at) {
            reads.extend(others);
        }
        extent = union;
        // the place of the first read it answers
        place = place.min(at);
    }
    reads.sort_unstable();
    plan.insert(
        place.min(plan.len()),
        Planned::Text {
            reads,
            page,
            extent,
            from,
        },
    );
}

fn asked(page: &PageRef) -> &str {
    match page {
        PageRef::Id(text) | PageRef::Path(text) => text,
    }
}

/// The columns of the databases a reply speaks of, each database once.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Schemas(Vec<Schema>);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Schema {
    source: SourceRef,
    columns: Vec<Column>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Column {
    name: String,
    #[serde(rename = "type")]
    kind: PropType,
    /// The names of a select column's options that the database's own file declares. A row may hold another.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    options: Vec<String>,
    /// Its values come from other columns or pages.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    computed: bool,
    /// The database a relation points to, when the caller may read it.
    #[serde(skip_serializing_if = "Option::is_none")]
    database: Option<String>,
}

impl Schemas {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Add the columns of `database` that the caller may see, unless they are here already. `false`: the page is not a
    /// database.
    pub fn add(&mut self, reader: &Reader, database: &PageRef) -> Result<bool> {
        // a page whose frontmatter cannot be read is not known to be no database
        let meta = reader.checked(database)?;
        if self.0.iter().any(|known| known.source.id == meta.id) {
            return Ok(true);
        }
        let definition = match reader.schema(database) {
            Ok(definition) => definition,
            Err(error) if error.reason == "not_a_database" => return Ok(false),
            Err(error) => return Err(error),
        };
        let columns = definition
            .properties
            .into_iter()
            .filter(|prop| reader.view().shows_property(prop))
            .map(|prop| Column {
                computed: is_computed_cell(&prop),
                kind: prop.kind,
                name: prop.name,
                options: prop.options.into_iter().map(|option| option.name).collect(),
                database: prop
                    .relation
                    .and_then(|relation| relation.database)
                    .filter(|target| reader.check(target).is_ok()),
            })
            .collect();
        self.0.push(Schema {
            source: reader.source(meta),
            columns,
        });
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use basa_core::ops::Address;
    use serde_json::json;

    use super::super::access::Scope;
    use super::super::listing::Gap;
    use super::*;
    use crate::base_store::test_dir::TempDir;
    use crate::session::{OpenOptions, Vault};

    #[derive(Serialize)]
    struct Item {
        id: usize,
        #[serde(flatten)]
        text: Text,
    }

    impl Cut for Item {
        fn text(&mut self) -> Option<&mut Text> {
            Some(&mut self.text)
        }
    }

    #[derive(Serialize)]
    struct Whole(String);

    impl Cut for Whole {}

    #[derive(Serialize)]
    struct Reply<T> {
        sum: u32,
        #[serde(flatten)]
        listing: Listing<T>,
    }

    impl<T: Serialize + Cut> Fit for Reply<T> {
        type Item = T;

        fn listing(&mut self) -> &mut Listing<T> {
            &mut self.listing
        }
    }

    fn reply<T>(
        total: usize,
        cursor: Option<&str>,
        gaps: Vec<Gap>,
        item: impl Fn(usize) -> T,
    ) -> Reply<T> {
        let window = PageRequest::new(total, cursor)
            .unwrap()
            .window(total, Fingerprint::new(&["test"]))
            .unwrap();
        let items = window.range().map(item).collect();
        Reply {
            sum: 42,
            listing: Listing::new(window, items, gaps),
        }
    }

    fn budget(tokens: Option<usize>, bytes: Option<usize>) -> Budget {
        Budget::new(tokens, bytes).unwrap()
    }

    fn assert_within(budget: Budget, reply: &impl Serialize) -> Value {
        let json = serde_json::to_string(reply).unwrap();
        let ascii = json.chars().filter(char::is_ascii).count();
        assert!(json.len() <= budget.bytes, "{} bytes", json.len());
        assert!(ascii.div_ceil(3) + json.chars().count() - ascii <= budget.tokens);
        serde_json::from_str(&json).unwrap()
    }

    #[test]
    fn a_reply_that_fits_exactly_is_left_alone_and_one_byte_less_cuts_it() {
        let make = || reply(3, None, Vec::new(), |i| Whole(format!("면접 {i}")));
        let whole = serde_json::to_value(make()).unwrap();
        let size = Size::of(&make());
        assert_eq!(size.bytes(), serde_json::to_string(&make()).unwrap().len());

        let mut same = make();
        budget(None, Some(size.bytes())).fit(&mut same).unwrap();
        budget(Some(size.tokens()), None).fit(&mut same).unwrap();
        assert_eq!(serde_json::to_value(&same).unwrap(), whole);

        // three tiny items do not leave room for a cursor
        let error = budget(None, Some(size.bytes() - 1))
            .fit(&mut make())
            .unwrap_err();
        assert_eq!(error.reason, "budget_too_small");
    }

    #[test]
    fn dropped_items_come_on_the_next_pages_and_what_the_reply_says_stays() {
        let item = |i: usize| Whole(format!("{i} {}", "가\"a\n".repeat(i % 7 * 5)));
        for budget in [budget(None, Some(700)), budget(Some(200), None)] {
            let (mut seen, mut cursor) = (Vec::new(), None::<String>);
            loop {
                let gaps = vec![Gap::Scope, Gap::Stale { records: 2 }];
                let mut page = reply(40, cursor.as_deref(), gaps, item);
                budget.fit(&mut page).unwrap();
                let json = assert_within(budget, &page);
                assert_eq!((&json["sum"], &json["total"]), (&json!(42), &json!(40)));
                assert_eq!(json["counts_complete"], false);
                assert_eq!(json["complete"], false);
                assert_eq!(json["gaps"][0]["reason"], "scope");
                assert_eq!(json["gaps"][1], json!({"reason": "stale", "records": 2}));
                seen.extend(page.listing.items().iter().map(|item| item.0.clone()));
                cursor = page.listing.next_cursor();
                if cursor.is_none() {
                    break;
                }
            }
            assert_eq!(seen, (0..40).map(|i| item(i).0).collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_text_too_long_for_one_reply_is_read_to_its_end() {
        let lines = "면접 \"준비\" 노트\\ and notes\u{1}🙂\n".repeat(80);
        let unbroken = "예산".repeat(900);
        for full in [&lines, &unbroken] {
            for budget in [budget(None, Some(900)), budget(Some(330), None)] {
                let (mut read, mut from) = (String::new(), 0);
                loop {
                    let mut page = reply(2, None, Vec::new(), |id| Item {
                        id,
                        text: Text::new(full.clone(), from).unwrap(),
                    });
                    budget.fit(&mut page).unwrap();
                    let json = assert_within(budget, &page);
                    read.push_str(json["items"][0]["text"].as_str().unwrap());
                    match json["items"][0]["text_next"].as_u64() {
                        Some(next) => {
                            assert_eq!(json["complete"], false);
                            assert_eq!(json["gaps"][0]["reason"], "budget");
                            assert!(json["next_cursor"].is_string());
                            let next = usize::try_from(next).unwrap();
                            assert!(next > from);
                            assert_eq!(next, read.len());
                            from = next;
                        }
                        None => break,
                    }
                }
                assert_eq!(read, *full);
            }
        }
    }

    fn assert_needed_is_enough<R: Fit>(make: impl Fn() -> R) {
        for small in [budget(None, Some(1)), budget(Some(20), None)] {
            let error = small.fit(&mut make()).unwrap_err();
            assert_eq!(error.code, RejectCode::OverLimit);
            assert_eq!(error.reason, "budget_too_small");
            let size = |key: &str| {
                let size = error.detail[key].as_u64().unwrap();
                Some(usize::try_from(size).unwrap())
            };
            let enough = budget(size("needed_tokens"), size("needed_bytes"));
            let mut reply = make();
            enough.fit(&mut reply).unwrap();
            assert_within(enough, &reply);
        }
    }

    #[test]
    fn a_budget_too_small_fails_with_a_size_that_is_enough() {
        let text = || {
            reply(2, None, Vec::new(), |id| Item {
                id,
                text: Text::new("노트 \"a\"\n".repeat(100), 0).unwrap(),
            })
        };
        let whole = || reply(2, None, Vec::new(), |_| Whole("노트".repeat(100)));
        assert_needed_is_enough(text);
        assert_needed_is_enough(whole);
        assert_needed_is_enough(|| reply(1, None, vec![Gap::Scope], |_| Whole(String::new())));
    }

    #[test]
    fn a_budget_or_an_offset_out_of_range_is_a_bad_argument() {
        for (tokens, bytes, argument) in [
            (Some(0), None, "max_tokens"),
            (Some(MAX_TOKENS + 1), None, "max_tokens"),
            (None, Some(0), "max_bytes"),
            (None, Some(MAX_BYTES + 1), "max_bytes"),
        ] {
            let error = Budget::new(tokens, bytes).unwrap_err();
            assert_eq!(error.detail["argument"], argument);
        }
        assert_eq!(budget(None, None).tokens, DEFAULT_TOKENS);
        assert_eq!(budget(None, Some(10)).tokens, MAX_TOKENS);
        // inside a character, at the end and past it
        for from in [1, 3, 4] {
            let error = Text::new("가".to_owned(), from).unwrap_err();
            assert_eq!(error.detail["argument"], "from");
        }
    }

    const TRACKER: &str = "---\nid: tracker-id\nkind: database\ndatabase:\n  properties:\n    - id: stage\n      name: Stage\n      type: select\n      options:\n        - id: open\n          name: Open\n    - id: company\n      name: Company\n      type: relation\n      relation:\n        database: companies-id\n    - id: old\n      name: Old\n      type: relation\n      relation:\n        database: gone-id\n    - id: owner\n      name: Owner\n      type: text\n  views: []\n---\n";

    fn vault(dir: &TempDir) -> Vault {
        let root = dir.path().join("vault");
        fs::create_dir_all(root.join("Tracker")).unwrap();
        for (path, text) in [
            ("Tracker.md", TRACKER),
            (
                "Tracker/Row.md",
                "---\nid: row-id\nstage: Private option\n---\n",
            ),
            (
                "Companies.md",
                "---\nid: companies-id\nkind: database\ndatabase:\n  properties: []\n  views: []\n---\n",
            ),
            ("Note.md", "---\nid: note-id\n---\nText.\n"),
        ] {
            fs::write(root.join(path), text).unwrap();
        }
        let options = OpenOptions {
            state_root: Some(dir.path().join("state")),
        };
        Vault::open(&root, options).unwrap()
    }

    fn id(id: &str) -> PageRef {
        PageRef::Id(id.to_owned())
    }

    #[test]
    fn a_schema_is_said_once_and_only_with_what_its_file_declares() {
        let dir = TempDir::new("budget-schemas");
        let vault = vault(&dir);
        let scope = Scope::agent();
        let view = scope.view(&vault);
        let reader = Reader::new(&view);
        let mut schemas = Schemas::default();
        assert!(!schemas.add(&reader, &id("note-id")).unwrap());
        assert!(schemas.is_empty());
        assert!(schemas.add(&reader, &id("tracker-id")).unwrap());
        assert!(
            schemas
                .add(&reader, &PageRef::Path("Tracker.md".to_owned()))
                .unwrap()
        );

        let json = serde_json::to_value(&schemas).unwrap();
        assert_eq!(json.as_array().unwrap().len(), 1);
        assert_eq!(json[0]["source"]["id"], "tracker-id");
        assert!(json[0]["source"]["revision"].is_string());
        assert_eq!(
            json[0]["columns"],
            json!([
                {"name": "Stage", "type": "select", "options": ["Open"]},
                {"name": "Company", "type": "relation", "database": "companies-id"},
                {"name": "Old", "type": "relation"},
                {"name": "Owner", "type": "text"},
            ])
        );
    }

    #[test]
    fn a_schema_out_of_scope_does_not_exist_and_a_changed_one_is_refused() {
        let dir = TempDir::new("budget-schema-scope");
        let vault = vault(&dir);
        let mut scope = Scope::default();
        scope.connect("tracker-id");
        let mut schemas = Schemas::default();
        {
            let view = scope.view(&vault);
            let reader = Reader::new(&view);
            for hidden in ["companies-id", "none"] {
                assert_eq!(
                    schemas.add(&reader, &id(hidden)).unwrap_err(),
                    RetrievalError::no_page(hidden)
                );
            }
            schemas.add(&reader, &id("tracker-id")).unwrap();
            let json = serde_json::to_value(&schemas).unwrap();
            assert_eq!(
                json[0]["columns"],
                json!([{"name": "Stage", "type": "select", "options": ["Open"]}])
            );
        }

        let changed = TRACKER.replace("name: Open", "name: Changed");
        fs::write(dir.path().join("vault/Tracker.md"), &changed).unwrap();
        let view = scope.view(&vault);
        let error = Schemas::default()
            .add(&Reader::new(&view), &id("tracker-id"))
            .unwrap_err();
        assert_eq!(error.reason, "page_changed");
        drop(view);
        drop(vault);

        let broken = changed.replace("kind: database", "kind: [");
        fs::write(dir.path().join("vault/Tracker.md"), broken).unwrap();
        let options = OpenOptions {
            state_root: Some(dir.path().join("state")),
        };
        let vault = Vault::open(&dir.path().join("vault"), options).unwrap();
        let scope = Scope::agent();
        let view = scope.view(&vault);
        let error = Schemas::default()
            .add(&Reader::new(&view), &PageRef::Path("Tracker.md".to_owned()))
            .unwrap_err();
        assert_eq!(error.reason, "page_unreadable");
    }

    const GUIDE: &str = "---\nid: guide-id\nsecret_key: hidden value\n---\nOpening.\n\n## One\n\nFirst text.\n\n## Two\n\nSecond text.\n\n## Three\n\nThird text.\n";

    fn guide(dir: &TempDir) -> Vault {
        let vault = vault(dir);
        let root = vault.root().to_owned();
        drop(vault);
        fs::write(root.join("Guide.md"), GUIDE).unwrap();
        let broken = "---\nowner: [hidden value\n---\nBody.\n";
        fs::write(root.join("Broken.md"), broken).unwrap();
        let long = format!(
            "---\nid: long-id\n---\n{}",
            "면접 준비 and notes.\n".repeat(400)
        );
        fs::write(root.join("Long.md"), long).unwrap();
        let options = OpenOptions {
            state_root: Some(dir.path().join("state")),
        };
        Vault::open(&root, options).unwrap()
    }

    fn part(page: &str, part: Part) -> Read {
        Read {
            page: id(page),
            part,
            revision: None,
            from: 0,
        }
    }

    fn section(heading: &str) -> Part {
        Part::Spot {
            spot: Spot::Block {
                block: Address::HeadingPath {
                    heading_path: vec![heading.to_owned()],
                    index: None,
                    occurrence: None,
                },
            },
            around: 0,
        }
    }

    fn ask(
        reader: &Reader,
        reads: Vec<Read>,
        limit: usize,
        cursor: Option<&str>,
    ) -> Result<Listing<ReadItem>> {
        let paging = PageRequest::new(limit, cursor)?;
        read(reader, &ReadRequest { reads, paging })
    }

    #[test]
    fn parts_that_touch_are_one_item_and_failures_are_items_on_every_page() {
        let dir = TempDir::new("budget-read");
        let vault = guide(&dir);
        let scope = Scope::agent();
        let view = scope.view(&vault);
        let reader = Reader::new(&view);
        let reads = || {
            vec![
                part("guide-id", section("One")),
                part("none", Part::Whole),
                part("guide-id", section("Three")),
                part("note-id", Part::Whole),
                part("guide-id", section("One")),
                part("guide-id", section("Missing")),
            ]
        };
        let all = serde_json::to_value(ask(&reader, reads(), 10, None).unwrap()).unwrap();
        let answered: Vec<_> = all["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["reads"].clone())
            .collect();
        assert_eq!(
            answered,
            [
                json!([0, 4]),
                json!([1]),
                json!([2]),
                json!([3]),
                json!([5])
            ]
        );
        assert_eq!(all["items"][0]["text"], "## One\n\nFirst text.");
        assert_eq!(all["items"][0]["source"]["id"], "guide-id");
        assert!(all["items"][0]["source"]["revision"].is_string());
        assert_eq!(all["items"][1]["error"]["code"], "not_found");
        assert_eq!(all["items"][1]["error"]["detail"]["reason"], "page");
        assert_eq!(
            all["items"][4]["error"]["detail"]["reason"],
            "block_not_found"
        );

        let (mut paged, mut cursor) = (Vec::new(), None::<String>);
        loop {
            let mut page = ask(&reader, reads(), 2, cursor.as_deref()).unwrap();
            budget(None, Some(700)).fit(&mut page).unwrap();
            assert_eq!(page.total(), 5);
            let page = serde_json::to_value(&page).unwrap();
            paged.extend(page["items"].as_array().unwrap().clone());
            cursor = page["next_cursor"].as_str().map(str::to_owned);
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(json!(paged), all["items"]);

        // a read between two others joins all three
        let joined = vec![
            part("guide-id", section("One")),
            part("guide-id", section("Three")),
            part("guide-id", section("Two")),
        ];
        let joined = serde_json::to_value(ask(&reader, joined, 10, None).unwrap()).unwrap();
        assert_eq!(joined["total"], 1);
        assert_eq!(joined["items"][0]["reads"], json!([0, 1, 2]));
        assert_eq!(joined["complete"], true);

        // the body never brings the frontmatter
        let whole = ask(&reader, vec![part("guide-id", Part::Whole)], 1, None).unwrap();
        let whole = serde_json::to_string(&whole).unwrap();
        assert!(whole.contains("Opening.") && !whole.contains("hidden value"));
        let mut broken = part("", Part::Whole);
        broken.page = PageRef::Path("Broken.md".to_owned());
        let broken = serde_json::to_string(&ask(&reader, vec![broken], 1, None).unwrap()).unwrap();
        assert!(broken.contains("Body.") && !broken.contains("hidden value"));

        for count in [0, MAX_READS + 1] {
            let reads = vec![part("note-id", Part::Whole); count];
            assert_eq!(
                ask(&reader, reads, 10, None).unwrap_err().detail["argument"],
                "reads"
            );
        }
    }

    #[test]
    fn a_cut_page_is_read_on_to_its_end_and_only_at_its_revision() {
        let dir = TempDir::new("budget-read-on");
        let vault = guide(&dir);
        let scope = Scope::agent();
        let view = scope.view(&vault);
        let reader = Reader::new(&view);
        let mut next = part("long-id", Part::Whole);
        let mut text = String::new();
        let last = loop {
            let mut page = ask(&reader, vec![next.clone()], 1, None).unwrap();
            let budget = budget(Some(1_000), None);
            budget.fit(&mut page).unwrap();
            let json = assert_within(budget, &page);
            let item = &json["items"][0];
            // no single reply holds the whole text, the last one neither
            assert_eq!(json["complete"], false);
            text.push_str(item["text"].as_str().unwrap());
            let read = Read {
                page: id("long-id"),
                part: Part::Extent(item["extent"].as_str().unwrap().parse().unwrap()),
                revision: item["source"]["revision"].as_str().map(str::to_owned),
                from: 0,
            };
            match item["text_next"].as_u64() {
                Some(from) => {
                    next = Read {
                        from: usize::try_from(from).unwrap(),
                        ..read
                    }
                }
                None => break read,
            }
        };
        assert_eq!(text, "면접 준비 and notes.\n".repeat(400).trim_end());

        let refused = |read: Read| {
            let reply = ask(&reader, vec![read], 1, None).unwrap();
            let reply = serde_json::to_value(&reply).unwrap();
            let detail = &reply["items"][0]["error"]["detail"];
            let argument = detail["argument"].as_str().unwrap_or_default();
            (
                detail["reason"].as_str().unwrap().to_owned(),
                argument.to_owned(),
                reply["complete"] == true,
            )
        };
        let bad = |argument: &str| ("bad_argument".to_owned(), argument.to_owned(), true);
        let old = Read {
            revision: Some("0".repeat(64)),
            ..last.clone()
        };
        assert_eq!(
            refused(old.clone()),
            ("page_changed".to_owned(), String::new(), false)
        );
        // out of scope is said before anything about the revision
        let hidden = Read {
            page: id("none"),
            ..old
        };
        assert_eq!(refused(hidden).0, "page");
        let unbound = Read {
            revision: None,
            ..last.clone()
        };
        assert_eq!(refused(unbound), bad("revision"));
        let past = Read {
            from: text.len(),
            ..last.clone()
        };
        let past = refused(past);
        assert_eq!((past.0.as_str(), past.1.as_str()), ("bad_argument", "from"));
        let no_extent = Read {
            part: Part::Whole,
            from: 5,
            ..last.clone()
        };
        assert_eq!(refused(no_extent), bad("from"));
        // made up to reach the frontmatter
        let forged = Read {
            part: Part::Extent("b0-40".parse().unwrap()),
            ..last
        };
        assert_eq!(refused(forged), bad("extent"));
    }
}
