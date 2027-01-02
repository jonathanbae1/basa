//! Parts of pages: what a page holds (`outline`), where a query matches (`search`) and the text of one part (`Extent`).
//!
//! Metadata, text and matches come from the page's own file. Text is made in two places only: a short excerpt in a
//! `Passage`, and `Extent::text` for a caller that asked for a part or for the whole page.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fmt::{self, Write as _};
use std::ops::Range;
use std::str::FromStr;

use basa_core::address::{self, AddressError, Location, Section};
use basa_core::database::find_database_of;
use basa_core::doc::doc_to_plain_text;
use basa_core::envelope::{BlockIdx, Page, SpanKind, decode};
use basa_core::model::{DocNode, PageKind, PageMeta};
use basa_core::ops::{Address, RejectCode};
use basa_core::report::ReadOnlyReason;
use basa_core::search::{ParsedQuery, Ranked, find_folded, fold_text, parse_query, rank_workspace};
use basa_core::tasks::first_spellings;
use basa_core::{meetings, rich_blocks, tags, tree};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value, json};

use super::error::{Result, RetrievalError};
use super::listing::{Fingerprint, Gap, Listing, PageRequest, Skipped};
use super::reader::{PageText, Reader};
use super::source::{SourceRef, Spot};
use super::{index, rank};
use crate::session::PageRef;

/// The most characters of a block that a passage quotes, and how many of them come before the match.
const EXCERPT_CHARS: usize = 320;
const EXCERPT_LEAD_CHARS: usize = 120;
/// Ages are taken in whole days, so that a result keeps its order while a caller pages through it.
const DAY_MS: f64 = 86_400_000.0;

/// Whether a spot counts blocks or lines, and so holds only for the revision it came with. An `^id` or a heading path
/// alone can be looked up in a later revision.
pub fn is_positional(spot: &Spot) -> bool {
    match spot {
        Spot::Block { block } => !matches!(
            block,
            Address::BlockId { .. }
                | Address::HeadingPath {
                    index: None,
                    occurrence: None,
                    ..
                }
        ),
        Spot::Transcript { .. } => true,
        Spot::Property { .. } => false,
    }
}

/// A stretch of one page at one revision. Written as `b120-900` (bytes of the file) or `t7:4-9` (lines of the
/// transcript in block 7); a caller sends it back to read on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Extent(Stretch);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Stretch {
    Bytes(Range<usize>),
    /// A transcript is one block: its lines have no bytes of their own in the parse.
    Lines {
        block: BlockIdx,
        lines: Range<usize>,
    },
}

/// Where a spot is in the page. `None` is the whole body, without the frontmatter. `around` adds transcript lines on
/// both sides and is ignored elsewhere.
///
/// The address of a heading stands for its section with the sections below it, an empty heading path for the text
/// before the first heading. Blocks that share one stretch of Markdown, such as adjoining lists, are read together.
pub fn extent(page: &PageText, spot: Option<&Spot>, around: usize) -> Result<Extent> {
    if matches!(page.page.read_only, Some(ReadOnlyReason::OverLimit)) {
        // it was never split, so its frontmatter cannot be left out
        return Err(RetrievalError::new(
            RejectCode::OverLimit,
            "page_too_large",
            "the page is over the size limit and has no text that can be read",
        ));
    }
    let body = Body::of(page.page);
    let stretch = match spot {
        None => Stretch::Bytes(address::body_start(page.page)..page.bytes.len()),
        Some(Spot::Block { block }) => Stretch::Bytes(body.range(body.blocks_at(block)?)?),
        Some(Spot::Transcript { block, line, .. }) => {
            let at = body.resolve(block)?;
            let count = body.transcript().filter(|(idx, _)| *idx == at);
            let count = count.map_or(0, |(_, lines)| lines.len());
            if *line >= count {
                return Err(no_block("the transcript has no such line").with("line", *line));
            }
            Stretch::Lines {
                block: at,
                lines: line.saturating_sub(around)
                    ..line.saturating_add(around).saturating_add(1).min(count),
            }
        }
        Some(Spot::Property { .. }) => {
            return Err(RetrievalError::bad_argument(
                "spot",
                "a property is not page text; ask the database for it",
            ));
        }
    };
    Ok(Extent(stretch))
}

impl Extent {
    /// Refuse an extent that a caller made up: it must hold something and lie in the body, never in the frontmatter.
    pub fn check(&self, page: &PageText) -> Result<()> {
        let valid = match &self.0 {
            Stretch::Bytes(range) => {
                // a byte that continues a character cannot be the first one after a boundary
                let boundary = |at: usize| page.bytes.get(at).is_none_or(|b| b & 0xC0 != 0x80);
                extent(page, None, 0)?;
                address::body_start(page.page) <= range.start
                    && range.start < range.end
                    && range.end <= page.bytes.len()
                    && boundary(range.start)
                    && boundary(range.end)
            }
            Stretch::Lines { block, lines } => {
                lines.start < lines.end
                    && Body::of(page.page)
                        .transcript()
                        .is_some_and(|(at, all)| at == *block && lines.end <= all.len())
            }
        };
        if valid { Ok(()) } else { Err(bad_extent()) }
    }

    /// One extent for two that touch or overlap, or when one of them holds the other.
    pub fn union(&self, other: &Self, page: &PageText) -> Option<Self> {
        let joined = |a: &Range<usize>, b: &Range<usize>| {
            (a.start <= b.end && b.start <= a.end).then(|| a.start.min(b.start)..a.end.max(b.end))
        };
        match (&self.0, &other.0) {
            (Stretch::Bytes(a), Stretch::Bytes(b)) => joined(a, b).map(Stretch::Bytes),
            (
                Stretch::Lines { block, lines },
                Stretch::Lines {
                    block: at,
                    lines: b,
                },
            ) => (block == at)
                .then(|| joined(lines, b))
                .flatten()
                .map(|lines| Stretch::Lines {
                    block: *block,
                    lines,
                }),
            (Stretch::Bytes(bytes), Stretch::Lines { block, .. })
            | (Stretch::Lines { block, .. }, Stretch::Bytes(bytes)) => {
                block_range(page.page, *block)
                    .filter(|inner| bytes.start <= inner.start && inner.end <= bytes.end)
                    .map(|_| Stretch::Bytes(bytes.clone()))
            }
        }
        .map(Extent)
    }

    /// The Markdown of the stretch or, for a transcript, one line of plain text for each of its lines, with the clock
    /// as it is written. The same revision and extent always give the same text.
    pub fn text(&self, page: &PageText) -> String {
        match &self.0 {
            Stretch::Bytes(range) => {
                let bytes = page.bytes.get(range.clone()).unwrap_or_default();
                decode(bytes).0.trim_matches(['\r', '\n']).to_owned()
            }
            Stretch::Lines { lines, .. } => {
                let all = Body::of(page.page).transcript().map(|(_, all)| all);
                let lines = all.as_deref().and_then(|all| all.get(lines.clone()));
                lines
                    .unwrap_or_default()
                    .iter()
                    .map(|(_, node)| line_text(node))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
    }

    /// The citation of the stretch: its section or block, the first one when it holds several, or its first transcript
    /// line. `None` for the whole body.
    pub fn spot(&self, page: &PageText) -> Option<Spot> {
        let body = Body::of(page.page);
        match &self.0 {
            Stretch::Bytes(range) => {
                if range.start <= address::body_start(page.page) && range.end >= page.bytes.len() {
                    return None;
                }
                let opening = &body.sections[0].own;
                if opening.len() > 1 && body.range(0..opening.len()).is_ok_and(|all| all == *range)
                {
                    return Some(Spot::Block {
                        block: opening_address(),
                    });
                }
                let first = (0..body.blocks.len()).find(|&block| {
                    block_range(page.page, block).is_some_and(|block| block.end > range.start)
                })?;
                Some(Spot::Block {
                    block: body.address(first),
                })
            }
            Stretch::Lines { block, lines } => {
                let time = body
                    .transcript()
                    .and_then(|(_, all)| all.get(lines.start)?.0.map(str::to_owned));
                Some(Spot::Transcript {
                    block: body.address(*block),
                    line: lines.start,
                    time,
                })
            }
        }
    }
}

impl fmt::Display for Extent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Stretch::Bytes(range) => write!(f, "b{}-{}", range.start, range.end),
            Stretch::Lines { block, lines } => {
                write!(f, "t{block}:{}-{}", lines.start, lines.end)
            }
        }
    }
}

impl From<Extent> for String {
    fn from(extent: Extent) -> Self {
        extent.to_string()
    }
}

impl FromStr for Extent {
    type Err = RetrievalError;

    fn from_str(text: &str) -> Result<Self> {
        let range = |text: &str| {
            let (start, end) = text.split_once('-')?;
            Some(start.parse().ok()?..end.parse().ok()?)
        };
        let stretch = if let Some(bytes) = text.strip_prefix('b') {
            range(bytes).map(Stretch::Bytes)
        } else {
            text.strip_prefix('t').and_then(|rest| {
                let (block, lines) = rest.split_once(':')?;
                Some(Stretch::Lines {
                    block: block.parse().ok()?,
                    lines: range(lines)?,
                })
            })
        };
        stretch.map(Extent).ok_or_else(bad_extent)
    }
}

impl TryFrom<String> for Extent {
    type Error = RetrievalError;

    fn try_from(text: String) -> Result<Self> {
        text.parse()
    }
}

fn bad_extent() -> RetrievalError {
    RetrievalError::bad_argument("extent", "pass the extent of an earlier read unchanged")
}

fn no_block(message: &str) -> RetrievalError {
    RetrievalError::new(RejectCode::Address, "block_not_found", message)
}

fn opening_address() -> Address {
    Address::HeadingPath {
        heading_path: Vec::new(),
        index: None,
        occurrence: None,
    }
}

/// The bytes of a top-level block, with those it shares them with. `None` when the page was not split into blocks.
fn block_range(page: &Page, block: BlockIdx) -> Option<Range<usize>> {
    page.spans
        .iter()
        .find(|span| match &span.kind {
            SpanKind::Block(at) => *at == block,
            SpanKind::Group(all) => all.contains(&block),
            _ => false,
        })
        .map(|span| span.range.clone())
}

fn line_text(node: &DocNode) -> String {
    doc_to_plain_text(node).replace('\n', " ")
}

/// A line of a transcript, with the clock written on it.
type Line<'a> = (Option<&'a str>, &'a DocNode);

/// A page's top-level blocks and sections.
pub(super) struct Body<'a> {
    page: Option<&'a Page>,
    doc: Option<&'a DocNode>,
    pub(super) blocks: &'a [DocNode],
    sections: Vec<Section>,
}

impl<'a> Body<'a> {
    fn of(page: &'a Page) -> Self {
        Self {
            page: Some(page),
            ..Self::of_doc(page.doc.as_ref())
        }
    }

    pub(super) fn of_doc(doc: Option<&'a DocNode>) -> Self {
        let blocks = doc.map_or(&[][..], DocNode::children);
        Self {
            page: None,
            doc,
            blocks,
            sections: address::sections(blocks),
        }
    }

    /// The transcript's block and its lines, each with its clock.
    fn transcript(&self) -> Option<(BlockIdx, Vec<Line<'a>>)> {
        let (block, lines) = meetings::transcript_lines(self.doc?)?;
        Some((block, lines.collect()))
    }

    /// The address to cite a block by: its `^id` when no other block has it, else its place under its heading.
    fn address(&self, block: BlockIdx) -> Address {
        let id = self.blocks.get(block).and_then(address::block_id_of);
        if let Some(id) = id
            && self
                .blocks
                .iter()
                .filter(|other| address::block_id_of(other) == Some(id))
                .count()
                == 1
        {
            return Address::BlockId {
                block_id: id.to_owned(),
            };
        }
        address::locations(&self.sections)
            .nth(block)
            .map_or_else(opening_address, |(_, location)| location.to_address())
    }

    fn resolve(&self, block: &Address) -> Result<BlockIdx> {
        let page = self
            .page
            .ok_or_else(|| no_block("the page has no blocks"))?;
        address::resolve(page, block).map_err(|error| match error {
            AddressError::Ambiguous(all) => RetrievalError::new(
                RejectCode::Address,
                "ambiguous",
                "more than one block matches the address",
            )
            .with(
                "candidates",
                all.iter()
                    .map(|c| match c.occurrence {
                        Some(o) => json!({ "occurrence": o, "block_index": c.block_index }),
                        None => json!({ "block_index": c.block_index }),
                    })
                    .collect::<Vec<_>>(),
            ),
            AddressError::NotFound | AddressError::NotASection => {
                no_block("no block matches the address")
            }
        })
    }

    /// The blocks an address stands for.
    fn blocks_at(&self, block: &Address) -> Result<Range<BlockIdx>> {
        if *block == opening_address() {
            return Ok(0..self.sections[0].own.len());
        }
        let at = self.resolve(block)?;
        let section = self.sections.iter().position(|s| s.heading == Some(at));
        Ok(at..section.map_or(at + 1, |section| self.section_end(section)))
    }

    /// The block after a section and the sections below it.
    fn section_end(&self, section: usize) -> BlockIdx {
        let depth = self.sections[section].path.len();
        self.sections[section + 1..]
            .iter()
            .find(|next| next.path.len() <= depth)
            .and_then(|next| next.heading)
            .unwrap_or(self.blocks.len())
    }

    fn range(&self, blocks: Range<BlockIdx>) -> Result<Range<usize>> {
        if blocks.is_empty() {
            return Err(no_block("the page has no text before its first heading"));
        }
        let bytes = |block| self.page.and_then(|page| block_range(page, block));
        match (bytes(blocks.start), bytes(blocks.end - 1)) {
            (Some(first), Some(last)) => Ok(first.start..last.end),
            _ => Err(no_block(
                "the page could not be split into blocks; read the whole page",
            )),
        }
    }
}

/// What to list of a page.
#[derive(Debug, Clone)]
pub struct OutlineRequest {
    pub page: PageRef,
    pub paging: PageRequest,
}

/// A page without its text.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PageOutline {
    pub page: PageCard,
    pub sections: Listing<SectionEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PageCard {
    pub source: SourceRef,
    pub kind: PageKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only: Option<ReadOnlyReason>,
    /// From the frontmatter and the text.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// The other frontmatter the caller may see, as it is written in the file: on a database row, its values by column
    /// name.
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub fields: Map<String, Value>,
    /// Names of fields that hold nested data, such as a database's schema, which is not told here.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub nested_fields: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meeting: Option<MeetingCard>,
    /// The size of the whole text, which is what reading all of it costs.
    pub body_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MeetingCard {
    /// The transcript's own block; its lines are cited as `Spot::Transcript`.
    #[serde(serialize_with = "compact")]
    pub transcript: Address,
    pub lines: usize,
    /// The clock of the last line that has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length: Option<String>,
    pub actions: usize,
    pub open_actions: usize,
}

/// A heading with everything below it, or the text before the first heading (an empty path).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SectionEntry {
    #[serde(serialize_with = "compact")]
    pub block: Address,
    /// The heading's `^id`, which also finds the section after the page was edited.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block_id: Option<String>,
    /// The size of the section with those below it.
    pub bytes: usize,
}

/// An address without its empty fields, as `read_page` writes it.
fn compact<S: Serializer>(address: &Address, serializer: S) -> Result<S::Ok, S::Error> {
    match address {
        Address::BlockId { .. } => address.serialize(serializer),
        Address::HeadingPath {
            heading_path,
            index,
            occurrence,
        } => Location {
            heading_path,
            index: *index,
            occurrence: *occurrence,
        }
        .serialize(serializer),
    }
}

/// A page's metadata and headings, to decide what to read of it.
pub fn outline(reader: &Reader, request: &OutlineRequest) -> Result<PageOutline> {
    reader.checked(&request.page)?;
    let text = reader.read(&request.page)?;
    let body = Body::of(text.page);

    let mut entries = Vec::new();
    let mut unsplit = false;
    let mut add = |block: Address, block_id: Option<&str>, blocks: Range<BlockIdx>| match body
        .range(blocks)
    {
        Ok(range) => entries.push(SectionEntry {
            block,
            block_id: block_id.map(str::to_owned),
            bytes: range.len(),
        }),
        Err(_) => unsplit = true,
    };
    if !body.sections[0].own.is_empty() {
        add(opening_address(), None, 0..body.sections[0].own.len());
    }
    let headings = address::locations(&body.sections).filter(|(_, at)| at.index.is_none());
    for (section, (heading, location)) in (1..).zip(headings) {
        add(
            location.to_address(),
            address::block_id_of(&body.blocks[heading]),
            heading..body.section_end(section),
        );
    }

    let mut result = Fingerprint::new(&["outline", &text.meta.id]);
    for _ in &entries {
        result.record(&text.meta.id, Some(text.revision), "");
    }
    let window = request.paging.window(entries.len(), result)?;
    let gaps = Vec::from_iter(unsplit.then_some(Gap::Unreadable { records: 1 }));
    let shown = entries.drain(window.range()).collect();
    Ok(PageOutline {
        page: card(reader, &text, &body),
        sections: Listing::new(window, shown, gaps),
    })
}

fn card(reader: &Reader, text: &PageText, body: &Body) -> PageCard {
    let meta = text.meta;
    let mut fields = Map::new();
    let mut nested_fields = Vec::new();
    for (name, value) in text.page.frontmatter.iter().flatten() {
        // the source and `tags` already tell these
        if matches!(name.as_str(), "id" | "title" | "tags" | "tag") || !shows(reader, meta, name) {
            continue;
        }
        match value {
            Value::Object(_) => nested_fields.push(name.clone()),
            Value::Array(items) if items.iter().any(|v| v.is_object() || v.is_array()) => {
                nested_fields.push(name.clone());
            }
            _ => {
                fields.insert(name.clone(), value.clone());
            }
        }
    }
    let meeting = body.transcript().map(|(block, lines)| {
        let outline = body.doc.map(meetings::outline).unwrap_or_default();
        MeetingCard {
            transcript: body.address(block),
            lines: lines.len(),
            length: outline.length,
            actions: outline.actions,
            open_actions: outline.open_actions,
        }
    });
    PageCard {
        source: reader.source(meta),
        kind: meta.kind,
        read_only: text.page.read_only,
        tags: first_spellings(tags::tags_of(meta, body.doc)),
        fields,
        nested_fields,
        meeting,
        body_bytes: text.bytes.len() - address::body_start(text.page),
    }
}

/// Whether the caller is told of a frontmatter key, which on a database row is also a column.
fn shows(reader: &Reader, meta: &PageMeta, name: &str) -> bool {
    let view = reader.view();
    // the schema may be one the caller cannot read: it only ever hides a field here
    let schema = find_database_of(reader.unchecked_state(), meta).and_then(|d| d.database.as_ref());
    view.shows_field(name)
        && schema.is_none_or(|schema| {
            schema
                .properties
                .iter()
                .filter(|column| column.name.to_lowercase() == name.to_lowercase())
                .all(|column| view.shows_property(column))
        })
}

/// What to look for. `query` is the search syntax of the app: words, `"phrases"`, `-without` and `#tag`.
#[derive(Debug, Clone)]
pub struct SearchRequest {
    pub query: String,
    /// Look only in these pages and the pages below them; empty for every page the caller may read.
    pub within: Vec<PageRef>,
    /// Only pages modified at this time or later, in milliseconds since 1970.
    pub modified_from: Option<f64>,
    /// Only pages modified before this time, in milliseconds since 1970.
    pub modified_before: Option<f64>,
    /// How many passages to quote from each page. 0 only counts them.
    pub per_page: usize,
    /// Now, in milliseconds since 1970: newer pages rank a little higher.
    pub now: f64,
    pub paging: PageRequest,
}

/// A page that matches, with the passages that match best, in the order of the page.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PageHit {
    pub source: SourceRef,
    #[serde(skip_serializing_if = "is_default")]
    pub title_match: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub passages: Vec<Passage>,
    /// Matching passages of the page that are not quoted. Left out when there are none.
    #[serde(skip_serializing_if = "is_default")]
    pub more_passages: usize,
}

/// A block, or a line of a transcript, that holds at least one of the words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Passage {
    /// With the revision of the page's source, where to read on.
    pub spot: Spot,
    /// Plain text: whether a task is done or in which column a table cell stands is told by reading the spot.
    pub text: String,
    /// The block holds more than `text`.
    #[serde(skip_serializing_if = "is_default")]
    pub cut: bool,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// The `within` pages of a request, and what the reply must say when the caller cannot read all below them.
fn roots<'v>(
    reader: &Reader<'_, 'v>,
    request: &SearchRequest,
) -> Result<(BTreeSet<&'v str>, Option<Gap>)> {
    let mut roots = BTreeSet::new();
    for page in &request.within {
        roots.insert(reader.page(page)?.id.as_str());
    }
    let scope = if roots.is_empty() {
        reader.scope_gap(None)
    } else {
        roots.iter().find_map(|root| reader.scope_gap(Some(root)))
    };
    Ok((roots, scope))
}

/// Whether a page is one of those a request looks in, is read by the caller and was modified in the range.
fn eligible(
    reader: &Reader,
    request: &SearchRequest,
    roots: &BTreeSet<&str>,
    skipped: &RefCell<Skipped>,
    id: &str,
) -> bool {
    let inside = roots.is_empty()
        || roots.contains(id)
        || tree::ancestors_of(&reader.unchecked_state().pages, id)
            .iter()
            .any(|above| roots.contains(above.id.as_str()));
    // checked before its date is looked at: a file that changed has another date than the indexed one
    inside
        && reader
            .check(id)
            .map_err(|skip| skipped.borrow_mut().note(skip))
            .is_ok_and(|page| in_range(reader, request, page))
}

/// What shapes a result besides its records.
fn question(kind: &[&str], request: &SearchRequest, roots: &BTreeSet<&str>) -> Fingerprint {
    let [from, before] = [request.modified_from, request.modified_before]
        .map(|bound| bound.map_or_else(String::new, |ms| ms.to_string()));
    let mut question = kind.to_vec();
    question.extend([request.query.as_str(), &from, &before]);
    question.extend(roots.iter().copied());
    Fingerprint::new(&question)
}

fn parse(query: &str) -> Result<ParsedQuery> {
    let query = parse_query(query);
    if query.terms.is_empty() && query.tags.is_empty() {
        return Err(RetrievalError::bad_argument(
            "query",
            "give at least one word or #tag to look for",
        ));
    }
    Ok(query)
}

/// Every page that matches, best first, each with its best passages. The total counts pages.
pub fn search(reader: &Reader, request: &SearchRequest) -> Result<Listing<PageHit>> {
    let query = parse(&request.query)?;
    let (roots, scope) = roots(reader, request)?;

    let state = reader.unchecked_state();
    let skipped = RefCell::new(Skipped::default());
    let now = (request.now / DAY_MS).floor() * DAY_MS;
    let ranked = rank_workspace(state, &query, now, |id| {
        eligible(reader, request, &roots, &skipped, id)
    });

    let mut result = question(&["search"], request, &roots);
    for hit in &ranked {
        result.record(
            &hit.page.id,
            reader.revision(hit.page).map(String::as_str),
            "",
        );
    }
    let window = request.paging.window(ranked.len(), result)?;
    let hits = ranked[window.range()]
        .iter()
        .map(|hit| page_hit(reader, &query, hit, request.per_page))
        .collect();
    Ok(Listing::new(window, hits, skipped.into_inner().gaps(scope)))
}

/// `search` with the matching of multilingual text and BM25 ranking of `rank`, over the pages the caller may read. The
/// statistics, ties and relations never look at another page, so nothing outside the scope changes the result.
pub fn search_relevance(reader: &Reader, request: &SearchRequest) -> Result<Listing<PageHit>> {
    let query = rank::Query::new(&parse(&request.query)?);
    let (roots, scope) = roots(reader, request)?;
    if index::is_stale(reader) {
        return Err(RetrievalError::new(
            RejectCode::Io,
            "workspace_not_scanned",
            "the workspace could not be read again, so a search could miss recent changes; try again",
        ));
    }

    let skipped = RefCell::new(Skipped::default());
    let corpus: Vec<&PageMeta> = tree::live_pages(&reader.unchecked_state().pages)
        .into_iter()
        .filter(|page| eligible(reader, request, &roots, &skipped, &page.id))
        .collect();
    let entries = index::entries(reader, &corpus);
    let anchors: Vec<&PageMeta> = roots
        .iter()
        .filter_map(|root| reader.check(root).ok())
        .collect();
    let now = (request.now / DAY_MS).floor() * DAY_MS;
    let ranked = rank::rank(reader, &query, &corpus, &entries, &anchors, now);

    let kind = ["search-relevance", index::version()];
    let mut result = question(&kind, request, &roots);
    let mut key = String::new();
    for hit in &ranked {
        key.clear();
        for unit in hit.units.iter().take(request.per_page) {
            let _ = write!(key, "{unit},");
        }
        result.record(
            &hit.page.id,
            reader.revision(hit.page).map(String::as_str),
            &key,
        );
    }
    let window = request.paging.window(ranked.len(), result)?;
    let hits = ranked[window.range()]
        .iter()
        .map(|hit| relevance_hit(reader, &query, hit, request.per_page))
        .collect();
    Ok(Listing::new(window, hits, skipped.into_inner().gaps(scope)))
}

fn relevance_hit(
    reader: &Reader,
    query: &rank::Query,
    hit: &rank::Hit,
    per_page: usize,
) -> PageHit {
    let body = Body::of_doc(reader.doc(&hit.page.id));
    let mut chosen = hit.units[..hit.units.len().min(per_page)].to_vec();
    chosen.sort_unstable();
    let mut all = Vec::new();
    if !chosen.is_empty() {
        units(&body, |block, line, text| all.push((block, line, text)));
    }
    let passages: Vec<_> = chosen
        .into_iter()
        .filter_map(|unit| {
            let (block, line, text) = all.get(unit as usize)?;
            Some(passage(&body, *block, *line, text, || {
                word_at(text, hit.match_start(query, unit, text))
            }))
        })
        .collect();
    PageHit {
        source: reader.source(hit.page),
        title_match: hit.title_match,
        more_passages: hit.units.len() - passages.len(),
        passages,
    }
}

/// The word of `text` that starts at byte `start`.
fn word_at(text: &str, start: usize) -> Range<usize> {
    text.get(start..).map_or(0..0, |rest| {
        start..start + rest.find(char::is_whitespace).unwrap_or(rest.len())
    })
}

/// Whether a page was modified in the range asked for. A folder without a page file has no time of its own, so it is in
/// no range.
fn in_range(reader: &Reader, request: &SearchRequest, page: &PageMeta) -> bool {
    let (from, before) = (request.modified_from, request.modified_before);
    from.is_none() && before.is_none()
        || reader.revision(page).is_some()
            && from.is_none_or(|from| page.updated_at >= from)
            && before.is_none_or(|before| page.updated_at < before)
}

/// A block or a transcript line that matches, before it is known whether it is quoted.
struct Candidate<'a> {
    phrase: bool,
    words: usize,
    block: BlockIdx,
    line: Option<(usize, Option<&'a str>)>,
    text: String,
    folded: String,
}

fn page_hit(reader: &Reader, query: &ParsedQuery, hit: &Ranked, per_page: usize) -> PageHit {
    let body = Body::of_doc(reader.doc(&hit.page.id));
    let phrase = query.terms.join(" ");
    let mut found = candidates(&body, query, &phrase);
    let total = found.len();
    // stable, so that equal ones stay in page order
    found.sort_by_key(|c| std::cmp::Reverse((c.phrase, c.words)));
    found.truncate(per_page);
    found.sort_by_key(|c| (c.block, c.line.map(|(line, _)| line)));
    let passages: Vec<_> = found
        .into_iter()
        .map(|c| {
            let needle = if c.phrase {
                Some(phrase.as_str())
            } else {
                let mut terms = query.terms.iter().map(String::as_str);
                terms.find(|term| c.folded.contains(term))
            };
            passage(&body, c.block, c.line, &c.text, || {
                find_folded(&c.text, &c.folded, needle.unwrap_or("")).unwrap_or(0..0)
            })
        })
        .collect();
    PageHit {
        source: reader.source(hit.page),
        title_match: hit.title_match && !query.terms.is_empty(),
        more_passages: total - passages.len(),
        passages,
    }
}

/// Every piece of a page that a query can match, in page order: each block, and of a transcript its toggle's title and
/// then each line by itself. The search index numbers them in this order.
pub(super) fn units<'a>(
    body: &Body<'a>,
    mut add: impl FnMut(BlockIdx, Option<(usize, Option<&'a str>)>, String),
) {
    let transcript = body.transcript();
    for (block, node) in body.blocks.iter().enumerate() {
        match &transcript {
            Some((at, lines)) if *at == block => {
                add(block, None, meetings::TRANSCRIPT.to_owned());
                for (line, (time, node)) in lines.iter().enumerate() {
                    add(block, Some((line, *time)), line_text(node));
                }
            }
            _ => add(block, None, doc_to_plain_text(node)),
        }
    }
}

fn candidates<'a>(body: &Body<'a>, query: &ParsedQuery, phrase: &str) -> Vec<Candidate<'a>> {
    let mut found = Vec::new();
    units(body, |block, line, text| {
        let folded = fold_text(&text);
        let words = query.terms.iter().filter(|t| folded.contains(*t)).count();
        if words > 0 {
            found.push(Candidate {
                phrase: folded.contains(phrase),
                words,
                block,
                line,
                text,
                folded,
            });
        }
    });
    found
}

/// The passage of one unit of `units`; `found` gives the bytes of `text` to quote around.
fn passage(
    body: &Body,
    block: BlockIdx,
    line: Option<(usize, Option<&str>)>,
    text: &str,
    found: impl FnOnce() -> Range<usize>,
) -> Passage {
    let address = body.address(block);
    let is_transcript = body.transcript().is_some_and(|(at, _)| at == block);
    let (spot, summary) = match line {
        Some((line, time)) => (
            Spot::Transcript {
                block: address,
                line,
                time: time.map(str::to_owned),
            },
            None,
        ),
        None => (
            Spot::Block { block: address },
            rich_blocks::node_summary(&body.blocks[block]),
        ),
    };
    // a display block is shown by its summary, as in the app's own search
    let (text, cut) = if let Some(summary) = summary {
        (summary, true)
    } else {
        let (quoted, cut) = excerpt(text, found);
        (quoted, cut || is_transcript && line.is_none())
    };
    Passage { spot, text, cut }
}

/// `text`, or the part of it around the first match when it is long.
fn excerpt(text: &str, found: impl FnOnce() -> Range<usize>) -> (String, bool) {
    if text.char_indices().nth(EXCERPT_CHARS).is_none() {
        return (text.to_owned(), false);
    }
    let found = found();
    let start = text[..found.start]
        .char_indices()
        .rev()
        .nth(EXCERPT_LEAD_CHARS - 1)
        .map_or(0, |(at, _)| at);
    let end = text[start..]
        .char_indices()
        .nth(EXCERPT_CHARS)
        .map_or(text.len(), |(at, _)| start + at)
        .max(found.end);
    let mut out = String::with_capacity(end - start + 6);
    if start > 0 {
        out.push('…');
    }
    out.push_str(text[start..end].trim());
    if end < text.len() {
        out.push('…');
    }
    (out, true)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::base_store::test_dir::TempDir;
    use crate::retrieval::access::Scope;
    use crate::session::{OpenOptions, Vault};

    const PLAN: &str = "---\nid: plan\ntitle: Plan\nstatus: open\nowner: someone\ntags: [launch]\n---\n\
Opening words.\n\nMore opening.\n\n# 결정\n\n예산은 다음 회의에서 정한다.\n\n## Details\n\nBudget is due. ^due1\n\n\
# Next\n\nShip the budget.\n\n# Next\n\nSecond part.\n";
    const MEETING: &str = "---\nid: meeting\n---\n## Summary\n\nThe beta starts in January.\n\n## Actions\n\n\
- [ ] Write the invitation\n- [x] Book the room\n\n<details>\n<summary>Transcript</summary>\n\n\
**0:00** 안녕하세요, 시작합니다.\n\n**1:05 A** The budget was approved.\n\n**2:10 B** 예산 승인 확인했습니다.\n\n\
**3:00** Goodbye.\n\n</details>\n";

    fn vault(dir: &TempDir, files: &[(&str, &str)]) -> Vault {
        let root = dir.path().join("vault");
        for (path, text) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let options = OpenOptions {
            state_root: Some(dir.path().join("state")),
        };
        Vault::open(&root, options).unwrap()
    }

    fn id(id: &str) -> PageRef {
        PageRef::Id(id.to_owned())
    }

    fn all() -> PageRequest {
        PageRequest::new(50, None).unwrap()
    }

    fn block(path: &[&str], index: Option<usize>, occurrence: Option<usize>) -> Spot {
        Spot::Block {
            block: Address::HeadingPath {
                heading_path: path.iter().map(ToString::to_string).collect(),
                index,
                occurrence,
            },
        }
    }

    fn query(text: &str) -> SearchRequest {
        SearchRequest {
            query: text.to_owned(),
            within: Vec::new(),
            modified_from: None,
            modified_before: None,
            per_page: 3,
            now: 0.0,
            paging: all(),
        }
    }

    fn found(listing: &Listing<PageHit>) -> Vec<&str> {
        listing
            .items()
            .iter()
            .map(|h| h.source.id.as_str())
            .collect()
    }

    #[test]
    fn an_address_reads_its_section_block_or_the_opening_and_is_cited_back() {
        let dir = TempDir::new("passages-extent");
        let vault = vault(&dir, &[("Plan.md", PLAN)]);
        let scope = Scope::agent();
        let view = scope.view(&vault);
        let page = Reader::new(&view).read(&id("plan")).unwrap();
        let due = Spot::Block {
            block: Address::BlockId {
                block_id: "due1".to_owned(),
            },
        };
        for (spot, text) in [
            (block(&[], None, None), "Opening words.\n\nMore opening."),
            (block(&[], Some(1), None), "More opening."),
            (
                block(&["결정"], None, None),
                "# 결정\n\n예산은 다음 회의에서 정한다.\n\n## Details\n\nBudget is due. ^due1",
            ),
            (
                block(&["결정", "Details"], None, None),
                "## Details\n\nBudget is due. ^due1",
            ),
            (due, "Budget is due. ^due1"),
            (block(&["Next"], None, Some(1)), "# Next\n\nSecond part."),
        ] {
            let extent = extent(&page, Some(&spot), 0).unwrap();
            assert_eq!(extent.text(&page), text);
            assert_eq!(extent.spot(&page), Some(spot));
            let sent: Extent = extent.to_string().parse().unwrap();
            assert_eq!(sent, extent);
            sent.check(&page).unwrap();
        }

        let whole = extent(&page, None, 0).unwrap();
        assert!(whole.text(&page).starts_with("Opening words."));
        assert_eq!(whole.spot(&page), None);
        for (spot, reason) in [
            (block(&["Next"], None, None), "ambiguous"),
            (block(&["None"], None, None), "block_not_found"),
            (block(&["결정"], Some(9), None), "block_not_found"),
        ] {
            assert_eq!(extent(&page, Some(&spot), 0).unwrap_err().reason, reason);
        }
    }

    #[test]
    fn a_made_up_extent_reaches_neither_the_frontmatter_nor_half_a_character() {
        let dir = TempDir::new("passages-check");
        let broken = "---\nowner: [someone\n---\nBody.\n";
        let vault = vault(&dir, &[("Plan.md", PLAN), ("Broken.md", broken)]);
        let scope = Scope::workspace();
        let view = scope.view(&vault);
        let reader = Reader::new(&view);
        let page = reader.read(&id("plan")).unwrap();
        let start = address::body_start(page.page);
        let hangul = PLAN.find('결').unwrap();
        for bad in [
            format!("b0-{}", PLAN.len()),
            format!("b{}-{}", start - 1, start + 4),
            format!("b{start}-{}", PLAN.len() + 1),
            format!("b{}-{}", hangul + 1, PLAN.len()),
            format!("b{start}-{}", hangul + 1),
            format!("b{start}-{start}"),
            format!("b{}-{start}", start + 4),
            "t0:0-1".to_owned(),
        ] {
            let error = bad.parse::<Extent>().unwrap().check(&page).unwrap_err();
            assert_eq!(error.detail["argument"], "extent", "{bad}");
        }
        for bad in [
            "", "b", "b1", "b1-", "b-1-2", "x1-2", "t1-2", "t1:2", "b1-2-3",
        ] {
            assert!(bad.parse::<Extent>().is_err(), "{bad}");
        }

        let broken = reader.read(&PageRef::Path("Broken.md".to_owned())).unwrap();
        assert_eq!(extent(&broken, None, 0).unwrap().text(&broken), "Body.");
        let forged: Extent = "b0-12".parse().unwrap();
        assert!(forged.check(&broken).is_err());
    }

    #[test]
    fn transcript_lines_keep_their_clock_and_merge() {
        let dir = TempDir::new("passages-transcript");
        let vault = vault(&dir, &[("Meeting.md", MEETING)]);
        let scope = Scope::agent();
        let view = scope.view(&vault);
        let reader = Reader::new(&view);
        let hits = search(&reader, &query("예산")).unwrap();
        let passage = &hits.items()[0].passages[0];
        assert_eq!(passage.text, "2:10 B 예산 승인 확인했습니다.");
        let Spot::Transcript { block, line, time } = &passage.spot else {
            panic!("{passage:?}");
        };
        assert_eq!((*line, time.as_deref()), (2, Some("2:10")));

        let page = reader.read(&id("meeting")).unwrap();
        let around = extent(&page, Some(&passage.spot), 1).unwrap();
        assert_eq!(
            around.text(&page),
            "1:05 A The budget was approved.\n2:10 B 예산 승인 확인했습니다.\n3:00 Goodbye."
        );
        let Some(Spot::Transcript { line, time, .. }) = around.spot(&page) else {
            panic!("{around}");
        };
        assert_eq!((line, time.as_deref()), (1, Some("1:05")));

        let at = |line| {
            let spot = Spot::Transcript {
                block: block.clone(),
                line,
                time: None,
            };
            extent(&page, Some(&spot), 0)
        };
        let first = at(0).unwrap();
        assert_eq!(first.union(&at(3).unwrap(), &page), None);
        let two = first.union(&at(1).unwrap(), &page).unwrap();
        assert_eq!(two.text(&page).lines().count(), 2);
        assert_eq!(at(4).unwrap_err().reason, "block_not_found");
        // a stretch of the file that holds the transcript holds its lines
        let whole = extent(&page, None, 0).unwrap();
        assert_eq!(two.union(&whole, &page), Some(whole.clone()));
        assert_eq!(whole.union(&two, &page), Some(whole));
        let summary = extent(&page, Some(&self::block(&["Summary"], None, None)), 0).unwrap();
        assert_eq!(summary.union(&two, &page), None);
    }

    #[test]
    fn a_huge_around_keeps_the_whole_transcript_without_overflow() {
        let dir = TempDir::new("passages-around-overflow");
        let vault = vault(&dir, &[("Meeting.md", MEETING)]);
        let scope = Scope::agent();
        let view = scope.view(&vault);
        let reader = Reader::new(&view);
        let hits = search(&reader, &query("예산")).unwrap();
        let passage = &hits.items()[0].passages[0];
        let page = reader.read(&id("meeting")).unwrap();
        let whole = extent(&page, Some(&passage.spot), usize::MAX).unwrap();
        assert_eq!(whole.text(&page).lines().count(), 4);
    }

    #[test]
    fn an_outline_tells_sections_and_only_the_fields_the_caller_may_see() {
        let dir = TempDir::new("passages-outline");
        let tracker = "---\nid: db\nkind: database\ndatabase:\n  properties:\n    - id: stage\n      name: Stage\n      \
type: select\n      options: []\n    - id: linked\n      name: Linked\n      type: relation\n  views: []\n---\n";
        let row = "---\nid: row\nStage: Open\nLinked: \"[[Plan]]\"\n---\nRow text.\n";
        let vault = vault(
            &dir,
            &[
                ("Plan.md", PLAN),
                ("Meeting.md", MEETING),
                ("Tracker.md", tracker),
                ("Tracker/Row.md", row),
            ],
        );
        let ask = |scope: &Scope, page: &str| {
            let view = scope.view(&vault);
            let request = OutlineRequest {
                page: id(page),
                paging: all(),
            };
            outline(&Reader::new(&view), &request).unwrap()
        };
        let keys = |outline: &PageOutline| outline.page.fields.keys().cloned().collect::<Vec<_>>();

        let plan = ask(&Scope::agent(), "plan");
        assert_eq!(keys(&plan), ["status", "owner"]);
        assert_eq!(plan.page.tags, ["launch"]);
        assert!(plan.sections.complete());
        let sections = serde_json::to_value(plan.sections.items()).unwrap();
        let paths: Vec<_> = sections
            .as_array()
            .unwrap()
            .iter()
            .map(|s| &s["block"])
            .collect();
        assert_eq!(
            json!(paths),
            json!([
                { "heading_path": [] },
                { "heading_path": ["결정"] },
                { "heading_path": ["결정", "Details"] },
                { "heading_path": ["Next"], "occurrence": 0 },
                { "heading_path": ["Next"], "occurrence": 1 },
            ])
        );
        assert_eq!(keys(&ask(&Scope::workspace(), "plan")), ["status"]);
        assert_eq!(ask(&Scope::workspace(), "plan").page.tags, ["launch"]);

        let mut included = Scope::default();
        included.open("row");
        let row = ask(&included, "row");
        assert_eq!(keys(&row), ["Stage"]);
        assert_eq!(row.page.source.path, None);
        assert_eq!(keys(&ask(&Scope::agent(), "row")), ["Stage", "Linked"]);
        let db = ask(&Scope::agent(), "db").page;
        assert_eq!(db.nested_fields, ["database"]);

        let meeting = ask(&Scope::agent(), "meeting").page.meeting.unwrap();
        assert_eq!(
            (meeting.lines, meeting.length.as_deref()),
            (4, Some("3:00"))
        );
        assert_eq!((meeting.actions, meeting.open_actions), (2, 1));
    }

    #[test]
    fn an_outline_tells_a_tag_once_in_its_first_spelling() {
        let dir = TempDir::new("passages-tags");
        let text =
            "---\nid: a\ntags: [Launch]\n---\nOn #launch and #Beta, then #beta/next and #BETA.\n";
        let vault = vault(&dir, &[("A.md", text)]);
        let scope = Scope::agent();
        let view = scope.view(&vault);
        let request = OutlineRequest {
            page: id("a"),
            paging: all(),
        };
        let page = outline(&Reader::new(&view), &request).unwrap().page;
        assert_eq!(page.tags, ["Launch", "Beta", "beta/next"]);
    }

    #[test]
    fn a_search_tells_and_counts_only_what_the_caller_may_read() {
        let dir = TempDir::new("passages-scope");
        let broken = "---\nstatus: [open\n---\nThe budget.\n";
        let vault = vault(
            &dir,
            &[
                ("Shared.md", "---\nid: shared\n---\nThe budget.\n"),
                (
                    "Shared/Child.md",
                    "---\nid: child\ntags: [money]\n---\nA budget.\n",
                ),
                ("Shared/Broken.md", broken),
                ("Private.md", "---\nid: private\n---\nSecret budget.\n"),
                ("Private/Broken.md", broken),
            ],
        );
        let mut scope = Scope::default();
        scope.connect("shared");
        let view = scope.view(&vault);
        let reader = Reader::new(&view);

        let hits = search(&reader, &query("budget")).unwrap();
        let mut ids = found(&hits);
        ids.sort_unstable();
        assert_eq!(ids, ["child", "shared"]);
        assert_eq!(hits.total(), 2);
        assert_eq!(hits.gaps(), [Gap::Scope, Gap::Unreadable { records: 1 }]);
        assert!(!hits.counts_complete());

        let within = |page: &str| {
            let mut request = query("budget");
            request.within = vec![id(page)];
            search(&reader, &request)
        };
        let error = within("private").unwrap_err();
        assert_eq!(error, RetrievalError::no_page("private"));
        assert_eq!(within("none").unwrap_err(), RetrievalError::no_page("none"));
        let child = within("child").unwrap();
        assert_eq!(found(&child), ["child"]);
        assert!(child.complete());
        // `within` a page granted alone does not reach the pages below it
        let mut alone = Scope::default();
        alone.open("shared");
        let view = alone.view(&vault);
        let mut request = query("budget");
        request.within = vec![id("shared")];
        let hits = search(&Reader::new(&view), &request).unwrap();
        assert_eq!(found(&hits), ["shared"]);
        assert_eq!(hits.gaps(), [Gap::Scope]);

        assert_eq!(
            found(&search(&reader, &query("#money")).unwrap()),
            ["child"]
        );
        assert_eq!(
            search(&reader, &query(" ")).unwrap_err().reason,
            "bad_argument"
        );

        fs::write(
            dir.path().join("vault/Shared/Child.md"),
            "A new budget text.\n",
        )
        .unwrap();
        let view = scope.view(&vault);
        let hits = search(&Reader::new(&view), &query("budget")).unwrap();
        assert_eq!(found(&hits), ["shared"]);
        assert!(hits.gaps().contains(&Gap::Stale { records: 1 }));
    }

    #[test]
    fn a_date_range_narrows_a_search_before_it_is_counted_and_paged() {
        const DAY: u64 = 86_400_000;
        let dir = TempDir::new("passages-dates");
        let pages = [
            ("Open/A.md", "a", 2 * DAY - 1),
            ("Open/B.md", "b", 2 * DAY),
            ("Open/C.md", "c", 3 * DAY - 1),
            ("Open/D.md", "d", 3 * DAY),
            ("Private.md", "hidden", 2 * DAY),
        ];
        let root = dir.path().join("vault");
        fs::create_dir_all(root.join("Open")).unwrap();
        fs::write(root.join("Open.md"), "---\nid: open\n---\n").unwrap();
        for (path, id, modified) in pages {
            fs::write(root.join(path), format!("---\nid: {id}\n---\nbudget\n")).unwrap();
            let file = fs::File::options()
                .write(true)
                .open(root.join(path))
                .unwrap();
            file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(modified))
                .unwrap();
        }
        // the folder `budget` matches by its name and has no page file
        let vault = vault(&dir, &[("Open/budget/E.md", "---\nid: e\n---\nother\n")]);
        let mut scope = Scope::default();
        scope.connect("open");
        let ask = |from: Option<u64>, before: Option<u64>, limit, cursor: Option<&str>| {
            let view = scope.view(&vault);
            let mut request = query("budget");
            request.modified_from = from.map(|ms| ms as f64);
            request.modified_before = before.map(|ms| ms as f64);
            request.paging = PageRequest::new(limit, cursor).unwrap();
            search(&Reader::new(&view), &request)
        };
        let ids = |from, before| {
            let hits = ask(from, before, 50, None).unwrap();
            let mut ids: Vec<_> = found(&hits).into_iter().map(str::to_owned).collect();
            ids.sort_unstable();
            assert_eq!(hits.total(), ids.len());
            assert_eq!(hits.gaps(), [Gap::Scope]);
            ids
        };
        assert_eq!(ids(Some(2 * DAY), Some(3 * DAY)), ["b", "c"]);
        assert_eq!(ids(Some(2 * DAY), None), ["b", "c", "d"]);
        assert_eq!(ids(None, Some(2 * DAY)), ["a"]);
        assert!(ids(Some(3 * DAY), Some(2 * DAY)).is_empty());
        assert_eq!(ids(None, None).len(), 5);
        assert_eq!(ids(Some(0), None), ["a", "b", "c", "d"]);
        assert_eq!(ids(None, Some(u64::MAX)), ["a", "b", "c", "d"]);

        let first = ask(Some(2 * DAY), Some(3 * DAY), 1, None).unwrap();
        let cursor = first.next_cursor().unwrap();
        let second = ask(Some(2 * DAY), Some(3 * DAY), 1, Some(&cursor)).unwrap();
        assert_ne!(found(&first), found(&second));
        assert_eq!(second.next_cursor(), None);
        // another range is another question, even when it holds the same pages
        let cursor = ask(Some(0), None, 1, None).unwrap().next_cursor().unwrap();
        for (from, before) in [(None, None), (Some(1), None), (Some(0), Some(9 * DAY))] {
            let error = ask(from, before, 1, Some(&cursor)).unwrap_err();
            assert_eq!(error.reason, "cursor_stale");
        }
        assert!(ask(Some(0), None, 1, Some(&cursor)).is_ok());

        // its date is no longer known, so it is reported even though the indexed one is out of the range
        fs::write(root.join("Open/A.md"), "A new budget text.\n").unwrap();
        let hits = ask(Some(2 * DAY), Some(3 * DAY), 50, None).unwrap();
        assert_eq!(hits.total(), 2);
        assert_eq!(hits.gaps(), [Gap::Scope, Gap::Stale { records: 1 }]);
    }

    #[test]
    fn passages_are_the_best_ones_and_the_rest_is_counted() {
        let dir = TempDir::new("passages-best");
        let long = format!(
            "{} 예산 승인 {}",
            "가나다 ".repeat(200),
            "라마바 ".repeat(200)
        );
        let text = format!(
            "---\nid: a\n---\nA budget.\n\nbudget approved\n\n# The approved budget\n\nbudget\n\n{long}\n"
        );
        let vault = vault(
            &dir,
            &[
                ("A.md", &text),
                ("B.md", "---\nid: b\n---\nbudget approved\n"),
            ],
        );
        let scope = Scope::agent();
        let view = scope.view(&vault);
        let reader = Reader::new(&view);

        let mut request = query("budget approved");
        request.per_page = 2;
        request.paging = PageRequest::new(1, None).unwrap();
        let first = search(&reader, &request).unwrap();
        request.paging = PageRequest::new(1, first.next_cursor().as_deref()).unwrap();
        // later the same day, the order and the cursor still hold
        request.now += 1000.0;
        let second = search(&reader, &request).unwrap();
        assert_eq!(second.next_cursor(), None);
        let mut hits = [first.items(), second.items()].concat();
        hits.sort_by(|a, b| a.source.id.cmp(&b.source.id));
        assert_eq!((hits.len(), hits[1].source.id.as_str()), (2, "b"));
        let texts: Vec<_> = hits[0].passages.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["budget approved", "The approved budget"]);
        assert_eq!(hits[0].more_passages, 2);

        let hits = search(&reader, &query("승인")).unwrap();
        let passage = &hits.items()[0].passages[0];
        assert!(passage.cut && passage.text.contains("예산 승인"));
        assert!(passage.text.chars().count() <= EXCERPT_CHARS + 2);
        let page = reader.read(&id("a")).unwrap();
        let full = extent(&page, Some(&passage.spot), 0).unwrap().text(&page);
        assert_eq!(full.trim(), long.trim());
    }
}
