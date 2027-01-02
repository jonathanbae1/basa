//! What relevance search reads of a page, derived from its parsed body: kept in memory by the vault and, compressed,
//! in local state, so that the next process need not derive it again.
//!
//! Nothing here is a grant or a source of truth. An entry is used only for a page the caller was just allowed to read,
//! and only while the indexed revision and everything else it was derived from are the same; otherwise it is derived
//! again from the page the index holds. So a missing, stale, damaged or unwritable index costs time and never changes
//! an answer.
//!
//! On disk, `search/manifest.json` names immutable segments, each a zip of blocks. A block holds up to 32 pages and each
//! of their words once, which is what makes the index small, and only the blocks with pages a search lacks are read. A publisher writes a segment and then swaps the manifest, under an exclusive lock that
//! readers share, so a reader sees one whole generation and no segment goes away under it. Changed pages go into a new
//! segment; a removed page, too many segments or too much superseded data rewrite them all into one. The folder and
//! every file in it are private to this account from the moment they exist.

use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, MutexGuard, PoisonError};

use basa_core::model::PageMeta;
use basa_core::tags::tags_of;
use basa_core::vault_paths::is_in_trash;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::access::Scope;
use super::normalize;
use super::passages::{self, Body};
use super::reader::Reader;
use crate::ops::{private_file, write_private};
use crate::scan::BASA_TEMP;
use crate::session::Vault;

/// Changes with the entry layout or the normalizer. The package version stands for the parser, which decides blocks.
const VERSION: &str = concat!("3-", env!("CARGO_PKG_VERSION"));
const DIRECTORY: &str = "search";
const MANIFEST: &str = "manifest.zip";
/// The manifest of the layout before this one, removed when the index is next written.
const OLD_MANIFEST: &str = "manifest.json";
const MANIFEST_ENTRY: &str = "manifest";
const LOCK: &str = "lock";
const SEGMENT_PREFIX: &str = "seg-";
/// Entries kept in memory between calls, by their estimated size.
const RESIDENT_BYTES: usize = 4 << 20;
/// A larger index is not persisted.
const DISK_BYTES: u64 = 2 << 20;
const MAX_SEGMENTS: usize = 8;
/// Pages packed with one list of their words. More shares little more and costs more to read one page.
const BLOCK_PAGES: usize = 256;
/// A block that unpacks to more than this is not one this code wrote.
const UNPACKED_BYTES: u64 = 64 << 20;

pub(super) fn version() -> &'static str {
    VERSION
}

/// `(unit, how often the word is in it)`. Where it stands in the unit is read from the page when it is quoted.
pub(super) type Posting = (u32, u32);

/// One block or transcript line, in the order of `passages::units`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Unit {
    pub heading: bool,
    /// Its length in words.
    pub words: u32,
}

/// The distinct words of a page in order, each with where it stands, in three buffers rather than one allocation per
/// word.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Words {
    text: String,
    /// For each word, where it ends in `text` and where its postings end in `postings`.
    ends: Vec<(u32, u32)>,
    postings: Vec<Posting>,
}

impl Words {
    /// Add a word that sorts after those held.
    fn push(&mut self, word: &str, postings: impl IntoIterator<Item = Posting>) {
        self.text.push_str(word);
        self.postings.extend(postings);
        self.ends
            .push((self.text.len() as u32, self.postings.len() as u32));
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &[Posting])> {
        let mut from = (0, 0);
        self.ends.iter().map(move |&(text, postings)| {
            let to = (text as usize, postings as usize);
            let item = (&self.text[from.0..to.0], &self.postings[from.1..to.1]);
            from = to;
            item
        })
    }

    fn shrink(&mut self) {
        self.text.shrink_to_fit();
        self.ends.shrink_to_fit();
        self.postings.shrink_to_fit();
    }
}

/// One page as searched. An entry read from disk has no `revision`, `title` or `tags` until they are filled from the
/// page, which `derived_from` shows to be the one it was derived from.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct PageEntry {
    revision: String,
    /// A hash of the title, tags and parsed body the entry was derived from: resolving links can change them while
    /// the file stays the same.
    derived_from: [u8; 8],
    /// Normalized, one space between words.
    pub title: String,
    pub tags: Vec<String>,
    pub units: Vec<Unit>,
    /// Normalized.
    pub words: Words,
    /// Made from `words` when the entry is derived or loaded.
    pub grams: Grams,
}

/// One block of a segment as stored, before compression: each page's hash and unit lengths, then the words of all of
/// them once, in order with the prefix each shares with the last left out, and then for each word the pages that hold
/// it and where. The words of many pages come before the rare ones there, which keeps like numbers together. Page ids
/// are not in it: the manifest says which position is which page. Numbers are LEB128; every gap is from the one before.
///
/// ```text
/// pages; per page: derived_from (8 bytes), units, per unit (words << 1 | heading)
/// words; per word: shared prefix bytes, suffix bytes, the suffix
/// four streams, each after its length:
///   per word, in order: how many pages hold it
///   per word, most held first, and page: the gap to its position
///   per word, page and unit: (unit gap << 2 | another unit follows << 1 | more than once)
///   per unit counted more than once: count - 2
/// ```
fn pack(pages: &[&PageEntry]) -> Vec<u8> {
    let mut block = Vec::new();
    put(&mut block, pages.len());
    let mut held: BTreeMap<&str, Vec<(usize, &[Posting])>> = BTreeMap::new();
    for (position, entry) in pages.iter().enumerate() {
        block.extend_from_slice(&entry.derived_from);
        put(&mut block, entry.units.len());
        for unit in &entry.units {
            put(
                &mut block,
                (unit.words as usize) << 1 | usize::from(unit.heading),
            );
        }
        for (word, postings) in entry.words.iter() {
            held.entry(word).or_default().push((position, postings));
        }
    }
    put(&mut block, held.len());
    let mut last = "";
    let mut holders = Vec::new();
    for (&word, entries) in &held {
        put(&mut holders, entries.len());
        let shared = word
            .bytes()
            .zip(last.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        put(&mut block, shared);
        put(&mut block, word.len() - shared);
        block.extend_from_slice(&word.as_bytes()[shared..]);
        last = word;
    }
    let [mut positions, mut units, mut counts] = [Vec::new(), Vec::new(), Vec::new()];
    let mut by_holders: Vec<_> = held.into_values().collect();
    by_holders.sort_by_key(|entries| Reverse(entries.len()));
    for entries in &by_holders {
        let mut next_position = 0;
        for &(position, postings) in entries {
            put(&mut positions, position - next_position);
            next_position = position + 1;
            let mut next_unit = 0;
            for (at, &(unit, count)) in postings.iter().enumerate() {
                let more = usize::from(at + 1 < postings.len());
                let repeated = usize::from(count > 1);
                put(
                    &mut units,
                    ((unit - next_unit) as usize) << 2 | more << 1 | repeated,
                );
                if count > 1 {
                    put(&mut counts, count as usize - 2);
                }
                next_unit = unit + 1;
            }
        }
    }
    for stream in [holders, positions, units, counts] {
        put(&mut block, stream.len());
        block.extend_from_slice(&stream);
    }
    block
}

fn put(out: &mut Vec<u8>, mut number: usize) {
    while number >= 0x80 {
        out.push(number as u8 | 0x80);
        number >>= 7;
    }
    out.push(number as u8);
}

/// What is left of a stored block.
struct Packed<'b>(&'b [u8]);

impl<'b> Packed<'b> {
    fn number(&mut self) -> Option<usize> {
        let mut number = 0_usize;
        for shift in (0..35).step_by(7) {
            let (&byte, rest) = self.0.split_first()?;
            self.0 = rest;
            number |= usize::from(byte & 0x7F) << shift;
            if byte < 0x80 {
                return Some(number);
            }
        }
        None
    }

    fn narrow(&mut self) -> Option<u32> {
        u32::try_from(self.number()?).ok()
    }

    fn bytes(&mut self, length: usize) -> Option<&'b [u8]> {
        let (taken, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(taken)
    }

    fn stream(&mut self) -> Option<Self> {
        let length = self.number()?;
        self.bytes(length).map(Self)
    }
}

/// The entries at the positions `wanted` of a block, in that order and as `PageEntry` says one read from disk is,
/// without `grams`; `None` when the block does not hold what it says.
fn unpack(block: &[u8], wanted: &[usize]) -> Option<Vec<PageEntry>> {
    let mut block = Packed(block);
    let pages = block.number()?;
    // each page takes at least its hash, so a count past that is damage and nothing is set aside for it
    if pages > block.0.len() / 8 {
        return None;
    }
    let mut slot = vec![None; pages];
    for (at, &position) in wanted.iter().enumerate() {
        *slot.get_mut(position)? = Some(at);
    }
    let mut entries = vec![PageEntry::default(); wanted.len()];
    for &held in &slot {
        let derived_from = block.bytes(8)?.try_into().ok()?;
        let mut units = Vec::new();
        for _ in 0..block.number()? {
            let unit = block.narrow()?;
            units.push(Unit {
                heading: unit & 1 == 1,
                words: unit >> 1,
            });
        }
        if let Some(at) = held {
            entries[at].derived_from = derived_from;
            entries[at].units = units;
        }
    }
    let mut words: Vec<String> = Vec::new();
    for _ in 0..block.number()? {
        let shared = block.number()?;
        let length = block.number()?;
        let mut word = words
            .last()
            .map_or("", String::as_str)
            .get(..shared)?
            .to_owned();
        word.push_str(std::str::from_utf8(block.bytes(length)?).ok()?);
        words.push(word);
    }
    let (mut holders, mut positions, mut units, mut counts) = (
        block.stream()?,
        block.stream()?,
        block.stream()?,
        block.stream()?,
    );
    let mut by_holders = Vec::with_capacity(words.len());
    for word in 0..words.len() {
        by_holders.push((holders.number()?, word));
    }
    by_holders.sort_by_key(|&(held, _)| Reverse(held));
    // the postings of the wanted pages, and for each of them which words they are, to be put back in order
    let mut postings: Vec<Posting> = Vec::new();
    let mut found: Vec<Vec<(usize, usize, usize)>> = vec![Vec::new(); wanted.len()];
    for (holding, word) in by_holders {
        let mut next_position = 0_usize;
        for _ in 0..holding {
            let position = next_position.checked_add(positions.number()?)?;
            next_position = position + 1;
            let held = *slot.get(position)?;
            let from = postings.len();
            let mut next_unit = 0_u32;
            loop {
                let step = units.number()?;
                let unit = next_unit.checked_add(u32::try_from(step >> 2).ok()?)?;
                let count = if step & 1 == 1 {
                    counts.narrow()?.checked_add(2)?
                } else {
                    1
                };
                postings.push((unit, count));
                next_unit = unit.checked_add(1)?;
                if step & 2 == 0 {
                    break;
                }
            }
            match held {
                Some(at) => found[at].push((word, from, postings.len())),
                None => postings.truncate(from),
            }
        }
    }
    for (entry, mut found) in entries.iter_mut().zip(found) {
        found.sort_unstable();
        for (word, from, to) in found {
            entry
                .words
                .push(&words[word], postings[from..to].iter().copied());
        }
        entry.words.shrink();
    }
    Some(entries)
}

/// Which characters, and which pairs of neighbouring characters, the words of a page hold, hashed into bits. A word
/// holds a term only if it holds every pair of the term, so a page whose bits miss one need not have its words read. A
/// collision only costs that read.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Grams(Box<[u64]>);

impl Grams {
    fn of(words: &Words) -> Self {
        let length = words.text.len();
        let size = (length * 4).next_power_of_two().clamp(64, 1 << 16);
        let mask = size - 1;
        let mut bits = vec![0_u64; size / 64];
        let mut set = |bit: usize| bits[bit / 64] |= 1 << (bit % 64);
        for (word, _) in words.iter() {
            let mut previous = None;
            for c in word.chars() {
                set(gram_bit(c, None, mask));
                if let Some(first) = previous {
                    set(gram_bit(first, Some(c), mask));
                }
                previous = Some(c);
            }
        }
        Self(bits.into_boxed_slice())
    }

    /// `false` only when no word of the page holds `needle`, which has no space.
    pub fn may_hold(&self, needle: &str) -> bool {
        if self.0.is_empty() {
            return true;
        }
        let mask = self.0.len() * 64 - 1;
        let has = |bit: usize| self.0[bit / 64] & (1 << (bit % 64)) != 0;
        let mut chars = needle.chars();
        let Some(mut previous) = chars.next() else {
            return true;
        };
        if !has(gram_bit(previous, None, mask)) {
            return false;
        }
        chars.all(|c| {
            let found = has(gram_bit(previous, Some(c), mask));
            previous = c;
            found
        })
    }
}

fn gram_bit(first: char, second: Option<char>, mask: usize) -> usize {
    let key = (u64::from(first) << 22) | second.map_or(0, |c| u64::from(c) + 1);
    (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) as usize & mask
}

impl PageEntry {
    /// An estimate of what the entry holds in memory.
    fn size(&self) -> usize {
        let words = self.words.text.len()
            + self.words.ends.len() * size_of::<(u32, u32)>()
            + self.words.postings.len() * size_of::<Posting>();
        let tags: usize = self.tags.iter().map(|tag| tag.len() + 24).sum();
        let grams = self.grams.0.len() * 8;
        words + grams + tags + self.title.len() + self.units.len() * size_of::<Unit>() + 160
    }
}

/// Where the persisted index stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IndexState {
    /// No relevance search has needed it in this process.
    #[default]
    NotBuilt,
    Ready,
    /// The persisted index could not be read or written; searches derive what they need.
    Degraded,
    /// The index is over its size limit and is not persisted.
    OverCapacity,
    /// The vault could not be scanned at its last refresh, so relevance search refuses to answer.
    Stale,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexStatus {
    pub state: IndexState,
    /// Why it is `Degraded`, for a diagnostic. It may name a file of the state folder.
    pub problem: Option<String>,
    pub resident_bytes: usize,
    pub disk_bytes: u64,
}

struct Resident {
    entry: Arc<PageEntry>,
    /// The refresh this entry was last compared with the index after.
    checked: u64,
    used: u64,
    bytes: usize,
}

pub(crate) struct SearchCache {
    /// Counts the refreshes that swapped the index.
    epoch: u64,
    /// The last refresh could not scan the vault, so the index may miss changes.
    stale: bool,
    state: IndexState,
    problem: Option<String>,
    resident: HashMap<String, Resident>,
    resident_bytes: usize,
    calls: u64,
    /// Pages left the vault since the last publication, so their persisted words must go.
    removals: bool,
    resident_cap: usize,
    disk_cap: u64,
    /// The epoch in which the index did not fit, so that it is not packed again for nothing.
    over_cap: Option<u64>,
}

impl Default for SearchCache {
    fn default() -> Self {
        Self {
            epoch: 0,
            stale: false,
            state: IndexState::NotBuilt,
            problem: None,
            resident: HashMap::new(),
            resident_bytes: 0,
            calls: 0,
            removals: false,
            resident_cap: RESIDENT_BYTES,
            disk_cap: DISK_BYTES,
            over_cap: None,
        }
    }
}

impl SearchCache {
    /// A refresh swapped the index; `removed` when pages were deleted or trashed by it.
    pub(crate) fn refreshed(&mut self, removed: bool) {
        self.epoch += 1;
        self.stale = false;
        self.removals |= removed;
    }

    /// A refresh could not scan the vault, so its empty change lists prove nothing.
    pub(crate) fn scan_failed(&mut self) {
        self.stale = true;
        self.epoch += 1;
        self.resident.clear();
        self.resident_bytes = 0;
    }

    /// The persisted index could not be `read` or `written`.
    fn degraded(&mut self, done: &str, error: &io::Error) {
        self.state = IndexState::Degraded;
        self.problem = Some(format!("the index could not be {done}: {error}"));
    }

    fn resident(&mut self, reader: &Reader, meta: &PageMeta) -> Option<Arc<PageEntry>> {
        let held = self.resident.get_mut(&meta.id)?;
        let same = held.entry.revision == revision(reader, meta)
            && (held.checked == self.epoch
                || held.entry.derived_from == derived_from(reader, meta));
        if !same {
            self.resident_bytes -= held.bytes;
            self.resident.remove(&meta.id);
            return None;
        }
        held.checked = self.epoch;
        held.used = self.calls;
        Some(held.entry.clone())
    }

    fn keep(&mut self, id: &str, entry: Arc<PageEntry>) {
        let bytes = entry.size();
        let held = Resident {
            entry,
            checked: self.epoch,
            used: self.calls,
            bytes,
        };
        self.resident_bytes += bytes;
        if let Some(old) = self.resident.insert(id.to_owned(), held) {
            self.resident_bytes -= old.bytes;
        }
    }

    /// Drop the least recently used entries until the rest fit.
    fn evict(&mut self) {
        if self.resident_bytes <= self.resident_cap {
            return;
        }
        let mut order: Vec<_> = self
            .resident
            .iter()
            .map(|(id, held)| (held.used, id.clone()))
            .collect();
        order.sort_unstable();
        for (_, id) in order {
            if self.resident_bytes <= self.resident_cap {
                break;
            }
            if let Some(held) = self.resident.remove(&id) {
                self.resident_bytes -= held.bytes;
            }
        }
    }
}

fn lock(vault: &Vault) -> MutexGuard<'_, SearchCache> {
    vault.search.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the vault could not be scanned at its last refresh.
pub(super) fn is_stale(reader: &Reader) -> bool {
    lock(reader.view().vault).stale
}

fn revision<'v>(reader: &Reader<'_, 'v>, meta: &PageMeta) -> &'v str {
    reader.revision(meta).map_or("", String::as_str)
}

struct Hashing<'h>(&'h mut Sha256);

impl Write for Hashing<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn derived_from(reader: &Reader, meta: &PageMeta) -> [u8; 8] {
    let mut hash = Sha256::new();
    let doc = reader.unchecked_state().docs.get(&meta.id);
    // writing into a hasher cannot fail
    let _ = serde_json::to_writer(Hashing(&mut hash), &(meta.display_title(), &meta.tags, doc));
    let mut short = [0; 8];
    short.copy_from_slice(&hash.finalize()[..8]);
    short
}

/// The parts of an entry that are read from the page as it is, not stored.
fn fill(reader: &Reader, meta: &PageMeta, entry: &mut PageEntry) {
    revision(reader, meta).clone_into(&mut entry.revision);
    entry.title = normalize::phrase_text(meta.display_title());
    entry.tags = tags_of(meta, reader.unchecked_state().docs.get(&meta.id))
        .iter()
        .map(|tag| normalize::normalize(tag))
        .collect();
}

/// Derive the entry of a page that the caller just checked.
fn derive(reader: &Reader, meta: &PageMeta) -> PageEntry {
    let doc = reader.unchecked_state().docs.get(&meta.id);
    let body = Body::of_doc(doc);
    let mut units = Vec::new();
    let mut found: BTreeMap<String, Vec<Posting>> = BTreeMap::new();
    passages::units(&body, |block, line, text| {
        let unit = units.len() as u32;
        let mut count = 0;
        for (_, word) in normalize::words(&text) {
            count += 1;
            let at = found.entry(word).or_default();
            match at.last_mut() {
                Some(last) if last.0 == unit => last.1 += 1,
                _ => at.push((unit, 1)),
            }
        }
        units.push(Unit {
            heading: line.is_none() && body.blocks[block].kind == "heading",
            words: count,
        });
    });
    let mut words = Words::default();
    for (word, postings) in found {
        words.push(&word, postings);
    }
    words.shrink();
    let mut entry = PageEntry {
        grams: Grams::of(&words),
        derived_from: derived_from(reader, meta),
        units,
        words,
        ..PageEntry::default()
    };
    fill(reader, meta, &mut entry);
    entry
}

/// The entries of `pages`, which the caller has just checked, in their order: from memory, from the persisted index or
/// derived, and then published when the persisted index lacks something or holds what it must not.
pub(super) fn entries(reader: &Reader, pages: &[&PageMeta]) -> Vec<Arc<PageEntry>> {
    let vault = reader.view().vault;
    let directory = vault.state_dir().join(DIRECTORY);
    let cache = &mut *lock(vault);
    cache.calls += 1;
    let mut found: Vec<_> = pages
        .iter()
        .map(|meta| cache.resident(reader, meta))
        .collect();

    let mut fresh: Vec<(String, Arc<PageEntry>)> = Vec::new();
    let mut damaged = false;
    let mut leftover = false;
    let missing: HashSet<&str> = pages
        .iter()
        .zip(&found)
        .filter(|(_, entry)| entry.is_none())
        .map(|(meta, _)| meta.id.as_str())
        .collect();
    if !missing.is_empty() {
        let mut stored = HashMap::new();
        if cache.over_cap != Some(cache.epoch) {
            match load(
                &directory,
                cache.disk_cap,
                |id| missing.contains(id),
                |id| is_live(vault, id),
            ) {
                Ok((entries, old)) => {
                    if !entries.is_empty() && cache.state == IndexState::NotBuilt {
                        cache.state = IndexState::Ready;
                    }
                    stored = entries;
                    leftover = old;
                }
                Err(error) => {
                    damaged = true;
                    cache.degraded("read", &error);
                }
            }
        }
        for (slot, meta) in found.iter_mut().zip(pages) {
            if slot.is_some() {
                continue;
            }
            let entry = stored
                .remove(&meta.id)
                .filter(|entry| entry.derived_from == derived_from(reader, meta));
            let entry = if let Some(mut entry) = entry {
                fill(reader, meta, &mut entry);
                Arc::new(entry)
            } else {
                let entry = Arc::new(derive(reader, meta));
                fresh.push((meta.id.clone(), entry.clone()));
                entry
            };
            cache.keep(&meta.id, entry.clone());
            *slot = Some(entry);
        }
    }

    let due = !fresh.is_empty() || cache.removals || damaged || leftover;
    if due && cache.over_cap != Some(cache.epoch) {
        match publish(
            &directory,
            &fresh,
            damaged,
            |id| is_live(vault, id),
            cache.disk_cap,
        ) {
            Ok(Published::Written) => {
                cache.state = IndexState::Ready;
                cache.problem = None;
                cache.removals = false;
            }
            Ok(Published::OverCapacity) => {
                cache.state = IndexState::OverCapacity;
                cache.problem = None;
                cache.over_cap = Some(cache.epoch);
                cache.removals = false;
            }
            // another process is publishing; what it lacks is derived again later
            Ok(Published::Busy) => {}
            Err(error) => cache.degraded("written", &error),
        }
    }
    cache.evict();
    found.into_iter().flatten().collect()
}

fn is_live(vault: &Vault, id: &str) -> bool {
    vault
        .index()
        .state
        .pages
        .get(id)
        .is_some_and(|page| page.trashed_at.is_none() && !is_in_trash(&page.path))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Manifest {
    version: String,
    generation: u64,
    segments: Vec<Segment>,
    /// Page id to the position of its segment in `segments`, of its block in that segment and of the page in that
    /// block.
    pages: BTreeMap<String, (usize, usize, usize)>,
}

impl Manifest {
    /// The manifest as its file holds it, compressed.
    fn encode(&self) -> io::Result<Vec<u8>> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(MANIFEST_ENTRY, deflated())?;
        zip.write_all(&serde_json::to_vec(self)?)?;
        Ok(zip.finish()?.into_inner())
    }

    fn decode(file: &[u8]) -> io::Result<Self> {
        let mut bytes = Vec::new();
        ZipArchive::new(Cursor::new(file))?
            .by_name(MANIFEST_ENTRY)?
            .take(UNPACKED_BYTES)
            .read_to_end(&mut bytes)?;
        Ok(serde_json::from_slice(&bytes)?)
    }
}

fn deflated() -> SimpleFileOptions {
    SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(9))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Segment {
    name: String,
    bytes: u64,
    /// Entries written into it, superseded ones included.
    entries: usize,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}

/// `None` when nothing was published yet. A manifest or a segment that is not as long as it was written is an error.
fn read_manifest(directory: &Path, cap: u64) -> io::Result<Option<Manifest>> {
    let path = directory.join(MANIFEST);
    match fs::metadata(&path) {
        Ok(meta) if meta.len() > cap => {
            return Err(invalid("the search index manifest is over the size limit"));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    let manifest = Manifest::decode(&fs::read(path)?)?;
    if manifest.version != VERSION {
        return Err(invalid("another version wrote the search index"));
    }
    for segment in &manifest.segments {
        if !segment.name.starts_with(SEGMENT_PREFIX) || segment.name.contains(['/', '\\']) {
            return Err(invalid("not a segment of the search index"));
        }
        if fs::metadata(directory.join(&segment.name))?.len() != segment.bytes {
            return Err(invalid("a segment of the search index is damaged"));
        }
    }
    Ok(Some(manifest))
}

/// Hand `take` the stored entry of each page of `manifest` that `wanted` picks. Only the blocks that hold one are
/// read; a block's checksum tells damage.
fn read_entries(
    directory: &Path,
    manifest: &Manifest,
    wanted: impl Fn(&str) -> bool,
    mut take: impl FnMut(&str, PageEntry),
) -> io::Result<()> {
    // each wanted page as (segment, block, position in the block, id), so that a block's pages follow each other
    let mut pages: Vec<_> = manifest
        .pages
        .iter()
        .filter(|(id, _)| wanted(id))
        .map(|(id, &(segment, block, position))| (segment, block, position, id.as_str()))
        .collect();
    pages.sort_unstable();
    let mut open = None;
    for held in pages.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
        let (segment, block) = (held[0].0, held[0].1);
        let positions: Vec<usize> = held.iter().map(|page| page.2).collect();
        if open.as_ref().is_none_or(|(held, _)| *held != segment) {
            let name = &manifest
                .segments
                .get(segment)
                .ok_or_else(|| invalid("the search index names no such segment"))?
                .name;
            let file = File::open(directory.join(name))?;
            open = Some((segment, ZipArchive::new(io::BufReader::new(file))?));
        }
        let Some((_, archive)) = &mut open else {
            continue;
        };
        let mut bytes = Vec::new();
        archive
            .by_name(&block.to_string())?
            .take(UNPACKED_BYTES)
            .read_to_end(&mut bytes)?;
        let entries = unpack(&bytes, &positions)
            .ok_or_else(|| invalid("a block of the search index is damaged"))?;
        for (page, entry) in held.iter().zip(entries) {
            take(page.3, entry);
        }
    }
    Ok(())
}

/// The persisted entries of the `wanted` pages, and whether the index still holds a page that is not `live`. Empty
/// while there is none, while another process is publishing and when it is over `cap`.
fn load(
    directory: &Path,
    cap: u64,
    wanted: impl Fn(&str) -> bool,
    live: impl Fn(&str) -> bool,
) -> io::Result<(HashMap<String, PageEntry>, bool)> {
    let mut entries = HashMap::new();
    let guard = match File::open(directory.join(LOCK)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok((entries, false)),
        Err(error) => return Err(error),
    };
    if guard.try_lock_shared().is_err() {
        return Ok((entries, false));
    }
    let Some(manifest) = read_manifest(directory, cap)? else {
        return Ok((entries, false));
    };
    let leftover = manifest.pages.keys().any(|id| !live(id));
    if manifest.segments.iter().map(|s| s.bytes).sum::<u64>() <= cap {
        read_entries(directory, &manifest, wanted, |id, mut entry| {
            entry.grams = Grams::of(&entry.words);
            entries.insert(id.to_owned(), entry);
        })?;
    }
    Ok((entries, leftover))
}

enum Published {
    Written,
    OverCapacity,
    Busy,
}

/// A segment in the making, which records how long it is so far.
struct Counted {
    bytes: Cursor<Vec<u8>>,
    length: Rc<Cell<u64>>,
}

impl Write for Counted {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.bytes.write(bytes)?;
        self.length
            .set(self.length.get().max(self.bytes.position()));
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Counted {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.bytes.seek(to)
    }
}

/// Each page written to a segment, with its block and its position in it.
type Placed = Vec<(String, usize, usize)>;

struct SegmentWriter {
    zip: ZipWriter<Counted>,
    length: Rc<Cell<u64>>,
    pages: Placed,
    blocks: usize,
}

impl SegmentWriter {
    fn new() -> Self {
        let length = Rc::new(Cell::new(0));
        let counted = Counted {
            bytes: Cursor::new(Vec::new()),
            length: length.clone(),
        };
        Self {
            zip: ZipWriter::new(counted),
            length,
            pages: Vec::new(),
            blocks: 0,
        }
    }

    /// `false` once the segment is longer than `cap`, when adding more is pointless.
    fn add(&mut self, pages: &[(&str, &PageEntry)], cap: u64) -> io::Result<bool> {
        self.zip.start_file(self.blocks.to_string(), deflated())?;
        let entries: Vec<&PageEntry> = pages.iter().map(|&(_, entry)| entry).collect();
        self.zip.write_all(&pack(&entries))?;
        self.pages.extend(
            pages
                .iter()
                .enumerate()
                .map(|(position, (id, _))| ((*id).to_owned(), self.blocks, position)),
        );
        self.blocks += 1;
        Ok(self.length.get() <= cap)
    }

    fn finish(self) -> io::Result<(Vec<u8>, Placed)> {
        Ok((self.zip.finish()?.bytes.into_inner(), self.pages))
    }
}

/// Delete the segments that `keep` does not name, what an interrupted write left and the manifest of the layout before.
/// Only under the exclusive lock.
fn reclaim(directory: &Path, keep: &[Segment]) -> io::Result<()> {
    for file in fs::read_dir(directory)? {
        let file = file?;
        let name = file.file_name();
        let Some(name) = name.to_str() else { continue };
        let orphan =
            name.starts_with(SEGMENT_PREFIX) && keep.iter().all(|segment| segment.name != name);
        if orphan || name.starts_with(BASA_TEMP) || name == OLD_MANIFEST {
            fs::remove_file(file.path())?;
        }
    }
    Ok(())
}

/// Add `fresh` to the persisted index and drop the pages that are not `live`. `rebuild` when what is there is damaged.
fn publish(
    directory: &Path,
    fresh: &[(String, Arc<PageEntry>)],
    rebuild: bool,
    live: impl Fn(&str) -> bool,
    cap: u64,
) -> io::Result<Published> {
    let guard = private_file(&directory.join(LOCK))?;
    if guard.try_lock().is_err() {
        return Ok(Published::Busy);
    }
    let current = if rebuild {
        None
    } else {
        read_manifest(directory, cap).unwrap_or(None)
    };
    let existed = current.is_some();
    let mut current = current.unwrap_or_default();
    VERSION.clone_into(&mut current.version);
    current.generation += 1;

    let added = fresh
        .iter()
        .filter(|(id, _)| !current.pages.contains_key(id))
        .count();
    let written: usize = current.segments.iter().map(|s| s.entries).sum::<usize>() + fresh.len();
    let held = current.pages.len() + added;
    let mut compact = !existed
        || current.segments.len() >= MAX_SEGMENTS
        || written > held + held / 2
        || current.pages.keys().any(|id| !live(id));
    if !compact && fresh.is_empty() {
        return Ok(Published::Written);
    }

    let (manifest, segment, encoded) = loop {
        let mut survivors = HashMap::new();
        if compact && existed {
            let replaced: HashSet<&str> = fresh.iter().map(|(id, _)| id.as_str()).collect();
            // a damaged block loses only entries that a later search derives again
            let _ = read_entries(
                directory,
                &current,
                |id| live(id) && !replaced.contains(id),
                |id, entry| {
                    survivors.insert(id.to_owned(), entry);
                },
            );
        }
        let mut pages: BTreeMap<&str, &PageEntry> = survivors
            .iter()
            .map(|(id, entry)| (id.as_str(), entry))
            .collect();
        pages.extend(
            fresh
                .iter()
                .map(|(id, entry)| (id.as_str(), entry.as_ref())),
        );
        // pages that hold the same words stand together, so that the gaps between them are small and alike
        let mut pages: Vec<_> = pages.into_iter().collect();
        pages.sort_by(|a, b| a.1.words.text.cmp(&b.1.words.text));
        let mut writer = SegmentWriter::new();
        let mut fits = true;
        for block in pages.chunks(BLOCK_PAGES) {
            fits = writer.add(block, cap)?;
            if !fits {
                break;
            }
        }
        let (bytes, written) = writer.finish()?;
        let mut manifest = current.clone();
        if compact {
            manifest.segments.clear();
            manifest.pages.clear();
        }
        let position = manifest.segments.len();
        manifest.segments.push(Segment {
            name: format!("{SEGMENT_PREFIX}{}.zip", manifest.generation),
            bytes: bytes.len() as u64,
            entries: written.len(),
        });
        manifest.pages.extend(
            written
                .into_iter()
                .map(|(id, block, at)| (id, (position, block, at))),
        );
        let encoded = manifest.encode()?;
        let size = manifest.segments.iter().map(|s| s.bytes).sum::<u64>() + encoded.len() as u64;
        if fits && size <= cap {
            break (manifest, bytes, encoded);
        }
        if compact {
            remove(directory)?;
            return Ok(Published::OverCapacity);
        }
        compact = true;
    };
    if let Some(added) = manifest.segments.last() {
        write_private(&directory.join(&added.name), &segment)?;
    }
    write_private(&directory.join(MANIFEST), &encoded)?;
    reclaim(directory, &manifest.segments)?;
    Ok(Published::Written)
}

/// Remove the manifest and then the segments. Only under the exclusive lock.
fn remove(directory: &Path) -> io::Result<()> {
    match fs::remove_file(directory.join(MANIFEST)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    reclaim(directory, &[])
}

/// The size of the persisted segments, checked without reading them; `None` while another process is publishing.
fn inspect(directory: &Path, cap: u64) -> io::Result<Option<u64>> {
    let guard = match File::open(directory.join(LOCK)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Some(0)),
        Err(error) => return Err(error),
    };
    if guard.try_lock_shared().is_err() {
        return Ok(None);
    }
    Ok(Some(read_manifest(directory, cap)?.map_or(0, |manifest| {
        manifest.segments.iter().map(|s| s.bytes).sum()
    })))
}

impl Vault {
    /// The state of the local index of relevance search as it is now: a persisted index that can no longer be read is
    /// `Degraded` even while this process still answers from memory.
    pub fn search_index_status(&self) -> IndexStatus {
        let cache = lock(self);
        let (mut state, mut problem) = (cache.state, cache.problem.clone());
        let disk_bytes = match inspect(&self.state_dir().join(DIRECTORY), cache.disk_cap) {
            Ok(bytes) => bytes.unwrap_or(0),
            Err(error) => {
                state = IndexState::Degraded;
                problem = Some(format!("the index could not be read: {error}"));
                0
            }
        };
        if cache.stale {
            state = IndexState::Stale;
        }
        IndexStatus {
            state,
            problem,
            resident_bytes: cache.resident_bytes,
            disk_bytes,
        }
    }

    /// Drop the local search index, in memory and on disk. The next relevance search derives what it needs.
    pub fn clear_search_index(&self) -> io::Result<()> {
        let mut cache = lock(self);
        cache.resident.clear();
        cache.resident_bytes = 0;
        cache.over_cap = None;
        cache.state = IndexState::NotBuilt;
        cache.problem = None;
        let directory = self.state_dir().join(DIRECTORY);
        match fs::symlink_metadata(&directory) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
            Ok(_) => {}
        }
        let guard = private_file(&directory.join(LOCK))?;
        guard.lock()?;
        remove(&directory)
    }

    /// Derive the index of every readable page now and publish it. The status says whether it was persisted; nothing
    /// is rebuilt from a vault that could not be scanned.
    pub fn rebuild_search_index(&self) -> io::Result<IndexStatus> {
        if lock(self).stale {
            return Ok(self.search_index_status());
        }
        self.clear_search_index()?;
        let scope = Scope::agent();
        let view = scope.view(self);
        let reader = Reader::new(&view);
        let pages: Vec<&PageMeta> = reader
            .pages()
            .filter_map(|page| reader.check(&page.id).ok())
            .collect();
        entries(&reader, &pages);
        Ok(self.search_index_status())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::session::OpenOptions as VaultOptions;

    struct Fixture {
        root: tempfile::TempDir,
        vault: Vault,
    }

    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            fs::create_dir_all(root.path().join("vault")).unwrap();
            for (name, body) in [("a", "alpha block"), ("b", "beta block")] {
                fs::write(
                    root.path().join(format!("vault/{name}.md")),
                    format!("---\nid: {name}\n---\n{body}\n"),
                )
                .unwrap();
            }
            let vault = open(root.path());
            Self { root, vault }
        }

        fn directory(&self) -> PathBuf {
            self.vault.state_dir().join(DIRECTORY)
        }

        /// The words of each page, as a search by this process would see them.
        fn words(&self) -> BTreeMap<String, Vec<String>> {
            let scope = Scope::agent();
            let view = scope.view(&self.vault);
            let reader = Reader::new(&view);
            let mut pages: Vec<&PageMeta> = reader
                .pages()
                .filter_map(|page| reader.check(&page.id).ok())
                .collect();
            pages.sort_by(|a, b| a.id.cmp(&b.id));
            let found = entries(&reader, &pages);
            pages
                .iter()
                .zip(found)
                .map(|(page, entry)| (page.id.clone(), owned(&entry)))
                .collect()
        }

        fn stored(&self) -> BTreeMap<String, Vec<String>> {
            load(&self.directory(), DISK_BYTES, |_| true, |_| true)
                .unwrap()
                .0
                .into_iter()
                .map(|(id, entry)| (id, owned(&entry)))
                .collect()
        }

        fn write(&mut self, name: &str, text: &str) {
            fs::write(self.root.path().join("vault").join(name), text).unwrap();
            self.vault.refresh(&[], &[]);
        }

        fn reopen(&mut self) {
            self.vault = open(self.root.path());
        }
    }

    fn owned(entry: &PageEntry) -> Vec<String> {
        entry
            .words
            .iter()
            .map(|(word, _)| word.to_owned())
            .collect()
    }

    fn open(root: &Path) -> Vault {
        let options = VaultOptions {
            state_root: Some(root.join("state")),
        };
        Vault::open(&root.join("vault"), options).unwrap()
    }

    #[test]
    fn an_edit_and_a_delete_change_only_their_entries_and_a_rebuild_agrees() {
        let mut f = Fixture::new();
        f.words();
        assert_eq!(f.stored()["a"], ["alpha", "block"]);

        f.write("a.md", "---\nid: a\n---\ngamma block\n");
        f.words();
        assert_eq!(f.stored()["a"], ["block", "gamma"]);
        assert_eq!(f.stored()["b"], ["beta", "block"]);

        fs::remove_file(f.root.path().join("vault/b.md")).unwrap();
        f.vault.refresh(&[], &[]);
        let incremental = f.words();
        assert_eq!(f.stored().keys().collect::<Vec<_>>(), ["a"]);
        // nothing on disk still holds the removed page
        let segments = fs::read_dir(f.directory())
            .unwrap()
            .filter(|file| {
                let name = file.as_ref().unwrap().file_name();
                name.to_string_lossy().starts_with(SEGMENT_PREFIX)
            })
            .count();
        assert_eq!(segments, 1);

        f.write("b.md", "---\nid: b\n---\nbeta block\n");
        assert_eq!(f.words()["b"], ["beta", "block"]);
        f.vault.rebuild_search_index().unwrap();
        f.reopen();
        let rebuilt = f.words();
        assert_eq!(rebuilt["a"], incremental["a"]);
        assert_eq!(f.vault.search_index_status().state, IndexState::Ready);
    }

    #[test]
    fn a_damaged_or_interrupted_index_is_rebuilt_from_the_pages() {
        let mut f = Fixture::new();
        let whole = f.words();
        let manifest = read_manifest(&f.directory(), DISK_BYTES).unwrap().unwrap();
        fs::write(f.directory().join(&manifest.segments[0].name), b"not a zip").unwrap();
        // memory still answers, and the status says what is on disk
        assert_eq!(f.words(), whole);
        let status = f.vault.search_index_status();
        assert_eq!(status.state, IndexState::Degraded);
        assert!(status.problem.is_some());
        f.reopen();
        assert_eq!(f.words(), whole);
        assert_eq!(f.stored(), whole);

        // a segment written by a publisher that stopped before the manifest swap
        fs::write(f.directory().join("seg-99.zip"), b"half").unwrap();
        fs::remove_file(f.directory().join(MANIFEST)).unwrap();
        f.reopen();
        assert_eq!(f.words(), whole);
        assert_eq!(f.stored(), whole);
        assert!(!f.directory().join("seg-99.zip").exists());
    }

    #[test]
    fn an_unwritable_or_oversized_index_changes_nothing_read() {
        let f = Fixture::new();
        fs::write(f.directory(), b"a file where the directory goes").unwrap();
        let words = f.words();
        assert_eq!(words["a"], ["alpha", "block"]);
        assert_eq!(f.vault.search_index_status().state, IndexState::Degraded);

        let f = Fixture::new();
        lock(&f.vault).disk_cap = 1;
        lock(&f.vault).resident_cap = 1;
        assert_eq!(f.words(), words);
        assert_eq!(f.words(), words);
        assert!(!f.directory().join(MANIFEST).exists());
        let status = f.vault.search_index_status();
        assert_eq!(status.state, IndexState::OverCapacity);
        assert_eq!((status.disk_bytes, status.resident_bytes), (0, 0));
    }

    #[test]
    fn a_search_reads_only_the_entries_it_lacks() {
        let mut f = Fixture::new();
        f.words();
        let (read, leftover) =
            load(&f.directory(), DISK_BYTES, |id| id == "b", |id| id == "b").unwrap();
        assert_eq!(read.keys().collect::<Vec<_>>(), ["b"]);
        assert!(leftover);
        // over the limit nothing is unpacked
        assert!(load(&f.directory(), 1, |_| true, |_| true).is_err());

        f.reopen();
        assert_eq!(f.words(), f.stored());
    }

    #[cfg(unix)]
    #[test]
    fn the_index_is_private_from_the_start() {
        use std::os::unix::fs::PermissionsExt;

        let mut f = Fixture::new();
        f.words();
        f.write("a.md", "---\nid: a\n---\ngamma\n");
        f.words();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&f.directory()), 0o700);
        for file in fs::read_dir(f.directory()).unwrap() {
            let path = file.unwrap().path();
            assert_eq!(mode(&path), 0o600, "{}", path.display());
        }
    }

    /// Pages of twelve blocks of eight words, drawn from 5,000 words by frequency as text is (a few in most blocks,
    /// most in few), with ids and hashes of the lengths the vault gives them.
    fn corpus(pages: usize) -> Vec<(String, Arc<PageEntry>)> {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        (0..pages)
            .map(|_| {
                let id = format!("{:016x}", next());
                let mut found: BTreeMap<String, Vec<Posting>> = BTreeMap::new();
                let units = (0..12_u32)
                    .map(|unit| {
                        for _ in 0..8 {
                            // uniform on a logarithmic scale, so the n-th word is about n times rarer than the first
                            let rank = 5000_f64.powf((next() % 1_000_000) as f64 / 1e6) as u32;
                            let at = found.entry(format!("word{rank}")).or_default();
                            match at.last_mut() {
                                Some(last) if last.0 == unit => last.1 += 1,
                                _ => at.push((unit, 1)),
                            }
                        }
                        Unit {
                            heading: unit == 0,
                            words: 8,
                        }
                    })
                    .collect();
                let mut words = Words::default();
                for (word, postings) in found {
                    words.push(&word, postings);
                }
                words.shrink();
                let entry = PageEntry {
                    derived_from: next().to_le_bytes(),
                    units,
                    words,
                    ..PageEntry::default()
                };
                (id, Arc::new(entry))
            })
            .collect()
    }

    #[test]
    fn ten_thousand_pages_fit_the_size_limit_and_are_read_back_as_written() {
        let root = tempfile::tempdir().unwrap();
        let pages = corpus(10_000);
        let published = publish(root.path(), &pages, false, |_| true, DISK_BYTES).unwrap();
        assert!(matches!(published, Published::Written));
        let size: u64 = fs::read_dir(root.path())
            .unwrap()
            .map(|file| file.unwrap().metadata().unwrap().len())
            .sum();
        assert!(size <= DISK_BYTES, "{size} bytes");

        let wanted: HashSet<&str> = pages
            .iter()
            .step_by(997)
            .map(|(id, _)| id.as_str())
            .collect();
        let (read, _) = load(root.path(), DISK_BYTES, |id| wanted.contains(id), |_| true).unwrap();
        assert_eq!(read.len(), wanted.len());
        for (id, written) in pages.iter().step_by(997) {
            let stored = &read[id];
            assert_eq!(stored.derived_from, written.derived_from);
            assert_eq!(stored.units, written.units);
            assert_eq!(stored.words, written.words);
        }
    }

    #[test]
    fn a_damaged_block_is_refused_rather_than_read_as_something_else() {
        let pages = corpus(3);
        let entries: Vec<&PageEntry> = pages.iter().map(|(_, entry)| entry.as_ref()).collect();
        let block = pack(&entries);
        assert_eq!(unpack(&block, &[2]).unwrap()[0].words, entries[2].words);
        assert!(unpack(&block, &[3]).is_none());
        for length in 0..block.len() {
            assert!(
                unpack(&block[..length], &[0, 1, 2]).is_none(),
                "cut at {length}"
            );
        }
    }

    #[test]
    fn the_bits_of_a_page_never_rule_out_a_word_it_holds() {
        let mut words = Words::default();
        for word in ["cafe", "v0.3.2-rc1", "예산은"] {
            words.push(word, []);
        }
        let grams = Grams::of(&words);
        for (word, _) in words.iter() {
            let marks: Vec<_> = word.char_indices().map(|(at, _)| at).collect();
            for &from in &marks {
                for to in marks
                    .iter()
                    .copied()
                    .chain([word.len()])
                    .filter(|&to| to > from)
                {
                    assert!(grams.may_hold(&word[from..to]), "{}", &word[from..to]);
                }
            }
        }
    }

    #[test]
    fn blocks_give_back_every_page_and_a_search_reads_the_ones_it_needs() {
        let mut f = Fixture::new();
        for n in 0..(BLOCK_PAGES * 2) {
            fs::write(
                f.root.path().join(format!("vault/p{n:03}.md")),
                format!("---\nid: p{n:03}\n---\n# Heading\n\nshared shared word{n}\n"),
            )
            .unwrap();
        }
        f.vault.refresh(&[], &[]);
        let entries_of = |f: &Fixture| {
            let scope = Scope::agent();
            let view = scope.view(&f.vault);
            let reader = Reader::new(&view);
            let mut pages: Vec<&PageMeta> = reader
                .pages()
                .filter_map(|page| reader.check(&page.id).ok())
                .collect();
            pages.sort_by(|a, b| a.id.cmp(&b.id));
            entries(&reader, &pages)
        };
        let derived = entries_of(&f);
        let manifest = read_manifest(&f.directory(), DISK_BYTES).unwrap().unwrap();
        assert!(manifest.pages.values().any(|&(_, block, _)| block == 2));
        f.reopen();
        assert_eq!(entries_of(&f), derived);

        let (read, _) = load(&f.directory(), DISK_BYTES, |id| id == "p050", |_| true).unwrap();
        assert_eq!(read.len(), 1);
    }
}
