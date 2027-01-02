//! Relevance ranking: BM25 over the pages the caller may read, with exact titles, phrases and headings first, and a
//! bounded tie break by relations to the pages the caller named.
//!
//! Every statistic (how many pages and blocks there are, how long they are, how many hold a term) is taken over the
//! pages passed in, which the caller has checked, so no page outside its scope changes a score or the order.

use std::cell::OnceCell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use basa_core::database::find_database_of;
use basa_core::links::links_in_doc;
use basa_core::model::{PageMeta, PropType, PropValue};
use basa_core::search::{ParsedQuery, fold_text};
use basa_core::tags::tag_matches;
use basa_core::title_match::matches_title;

use super::index::PageEntry;
use super::normalize::{cjk_pairs, normalize, phrase_text, words};
use super::passages::{self, Body};
use super::reader::Reader;

const K1: f64 = 1.2;
const B: f64 = 0.75;
/// Repeating a term more often than this adds nothing.
const TF_MAX: f64 = 5.0;
/// A match by character pairs counts for less than the term itself.
const PARTIAL: f64 = 0.5;
const DAY_MS: f64 = 86_400_000.0;

struct Term {
    /// Normalized; a quoted phrase keeps one space between its words.
    text: String,
    /// The legacy fold, which the title's initial-consonant and word-start matching reads.
    folded: String,
}

pub(super) struct Query {
    terms: Vec<Term>,
    excluded: Vec<String>,
    tags: Vec<String>,
    /// All terms in order.
    phrase: String,
}

impl Query {
    pub fn new(parsed: &ParsedQuery) -> Self {
        let normalized = |words: &[String]| -> Vec<String> {
            words.iter().map(|word| normalize(word)).collect()
        };
        let terms: Vec<_> = parsed
            .terms
            .iter()
            .map(|term| Term {
                text: normalize(term),
                folded: fold_text(term),
            })
            .collect();
        Self {
            phrase: terms
                .iter()
                .map(|term| term.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
            terms,
            excluded: normalized(&parsed.excluded),
            tags: normalized(&parsed.tags),
        }
    }
}

/// A matching page, with its matching blocks and transcript lines.
pub(super) struct Hit<'a> {
    pub page: &'a PageMeta,
    pub title_match: bool,
    /// The matching units, best first.
    pub units: Vec<u32>,
    found: BTreeMap<u32, Vec<Found>>,
}

impl Hit<'_> {
    /// The byte of `text`, the text of unit `unit`, where its first word that holds a term of `query` starts.
    pub fn match_start(&self, query: &Query, unit: u32, text: &str) -> usize {
        let Some(found) = self.found.get(&unit) else {
            return 0;
        };
        let mut needles = Vec::new();
        for (term, found) in query.terms.iter().zip(found) {
            if found.tf > 0.0 {
                if found.exact {
                    needles.extend(term.text.split(' ').next());
                } else {
                    needles.append(&mut cjk_pairs(&term.text));
                }
            }
        }
        words(text)
            .find(|(_, word)| needles.iter().any(|needle| word.contains(needle)))
            .map_or(0, |(start, _)| start)
    }
}

/// How a term stands in one unit.
#[derive(Clone, Copy, Default)]
struct Found {
    /// Occurrences, or less than one for a match by pairs.
    tf: f64,
    exact: bool,
}

/// What one page holds of the query, before anything is scored.
struct Scan {
    /// Unit to how each term stands in it.
    units: BTreeMap<u32, Vec<Found>>,
    /// For each term, `Some(exact)` when the title holds it.
    title: Vec<Option<bool>>,
    length: f64,
    excluded: bool,
}

/// The units that hold `needle`, which has no space, with how often.
fn holding(entry: &PageEntry, needle: &str) -> BTreeMap<u32, u32> {
    let mut found = BTreeMap::new();
    if !entry.grams.may_hold(needle) {
        return found;
    }
    for (word, at) in entry.words.iter() {
        let times = word.matches(needle).count() as u32;
        if times == 0 {
            continue;
        }
        for &(unit, count) in at {
            *found.entry(unit).or_insert(0) += count * times;
        }
    }
    found
}

/// The normalized text of every unit of a page, made only when a phrase has to be looked for.
struct Texts<'r, 'v> {
    reader: Reader<'r, 'v>,
    id: &'r str,
    made: OnceCell<Vec<String>>,
}

impl Texts<'_, '_> {
    fn get(&self, unit: u32) -> &str {
        let texts = self.made.get_or_init(|| {
            let body = Body::of_doc(self.reader.doc(self.id));
            let mut texts = Vec::new();
            passages::units(&body, |_, _, text| texts.push(phrase_text(&text)));
            texts
        });
        texts.get(unit as usize).map_or("", String::as_str)
    }
}

/// How `term` stands in every unit that holds it, itself or, for a long CJK term, by at least half of its pairs.
fn find(entry: &PageEntry, term: &str, texts: &Texts) -> BTreeMap<u32, Found> {
    let mut words = term.split(' ');
    let first = words.next().unwrap_or_default();
    let mut held = holding(entry, first);
    let phrase = term.contains(' ');
    for word in words {
        let other = holding(entry, word);
        held.retain(|unit, _| other.contains_key(unit));
    }
    let mut found: BTreeMap<u32, Found> = held
        .into_iter()
        .filter_map(|(unit, times)| {
            let times = if phrase {
                texts.get(unit).matches(term).count() as u32
            } else {
                times
            };
            (times > 0).then_some((
                unit,
                Found {
                    tf: f64::from(times),
                    exact: true,
                },
            ))
        })
        .collect();

    let pairs = if phrase { Vec::new() } else { cjk_pairs(term) };
    if !pairs.is_empty() {
        let mut partial: BTreeMap<u32, usize> = BTreeMap::new();
        for pair in &pairs {
            for unit in holding(entry, pair).into_keys() {
                *partial.entry(unit).or_insert(0) += 1;
            }
        }
        for (unit, present) in partial {
            if present * 2 >= pairs.len() {
                found.entry(unit).or_insert(Found {
                    tf: PARTIAL * present as f64 / pairs.len() as f64,
                    exact: false,
                });
            }
        }
    }
    found
}

fn title_holds(entry: &PageEntry, title: &str, term: &Term) -> Option<bool> {
    if entry.title.contains(&term.text) {
        return Some(true);
    }
    let pairs = cjk_pairs(&term.text);
    let partial = !pairs.is_empty()
        && pairs
            .iter()
            .filter(|pair| entry.title.contains(**pair))
            .count()
            * 2
            >= pairs.len();
    (partial || matches_title(title, &term.folded)).then_some(false)
}

fn scan(reader: &Reader, query: &Query, page: &PageMeta, entry: &PageEntry) -> Scan {
    let texts = Texts {
        reader: *reader,
        id: &page.id,
        made: OnceCell::new(),
    };
    let terms = query.terms.len();
    let mut units: BTreeMap<u32, Vec<Found>> = BTreeMap::new();
    for (position, term) in query.terms.iter().enumerate() {
        for (unit, found) in find(entry, &term.text, &texts) {
            units
                .entry(unit)
                .or_insert_with(|| vec![Found::default(); terms])[position] = found;
        }
    }
    let title = fold_text(page.display_title());
    let excluded = query.excluded.iter().any(|term| {
        entry.title.contains(term.as_str())
            || if term.contains(' ') {
                (0..entry.units.len() as u32).any(|unit| texts.get(unit).contains(term.as_str()))
            } else {
                entry.grams.may_hold(term)
                    && entry
                        .words
                        .iter()
                        .any(|(word, _)| word.contains(term.as_str()))
            }
    });
    Scan {
        title: query
            .terms
            .iter()
            .map(|term| title_holds(entry, &title, term))
            .collect(),
        length: (entry.title.split(' ').count()
            + entry.units.iter().map(|u| u.words as usize).sum::<usize>()) as f64,
        excluded,
        units,
    }
}

impl Scan {
    fn matches(&self) -> bool {
        !self.excluded
            && self.title.iter().enumerate().all(|(term, title)| {
                title.is_some() || self.units.values().any(|unit| unit[term].tf > 0.0)
            })
    }
}

fn idf(total: usize, holding: usize) -> f64 {
    let (total, holding) = (total as f64, holding as f64);
    (1.0 + (total - holding + 0.5) / (holding + 0.5)).ln()
}

fn saturated(tf: f64, length: f64, average: f64) -> f64 {
    let tf = tf.min(TF_MAX);
    let norm = 1.0 - B + B * length / average.max(1.0);
    tf * (K1 + 1.0) / (tf + K1 * norm)
}

/// What a relation to a named page is looked for in.
struct Anchor<'a> {
    page: &'a PageMeta,
    links: HashSet<String>,
    /// The page it is under, when the caller may read that one.
    parent: Option<&'a str>,
}

fn links(reader: &Reader, id: &str) -> HashSet<String> {
    reader.doc(id).map_or_else(HashSet::new, |doc| {
        links_in_doc(doc)
            .into_iter()
            .map(|link| link.target_id)
            .collect()
    })
}

/// Whether `from` names `to` in a relation column that the caller is told of.
fn relates(reader: &Reader, from: &PageMeta, to: &str) -> bool {
    let database = find_database_of(reader.unchecked_state(), from)
        .filter(|database| reader.check(&database.id).is_ok());
    database
        .and_then(|database| database.database.as_ref())
        .is_some_and(|schema| {
            schema
                .properties
                .iter()
                .filter(|column| {
                    column.kind == PropType::Relation && reader.view().shows_property(column)
                })
                .any(|column| match from.properties.get(&column.id) {
                    Some(PropValue::List(ids)) => ids.iter().any(|id| id == to),
                    Some(PropValue::Text(id)) => id == to,
                    _ => false,
                })
        })
}

/// How many visible relations a page has to the named pages: a link either way, the same page above both, a relation
/// column either way. At most 3.
fn related(reader: &Reader, page: &PageMeta, anchors: &[Anchor]) -> u8 {
    let mut own = None;
    let count: usize = anchors
        .iter()
        .filter(|anchor| anchor.page.id != page.id)
        .map(|anchor| {
            let linked = anchor.links.contains(&page.id)
                || own
                    .get_or_insert_with(|| links(reader, &page.id))
                    .contains(&anchor.page.id);
            let beside = anchor
                .parent
                .is_some_and(|parent| page.parent_id.as_deref() == Some(parent));
            let column =
                relates(reader, page, &anchor.page.id) || relates(reader, anchor.page, &page.id);
            usize::from(linked) + usize::from(beside) + usize::from(column)
        })
        .sum();
    count.min(3) as u8
}

/// Newer pages come first among equals, in steps coarse enough to hold while a caller pages through.
fn age_step(now: f64, updated_at: f64) -> u8 {
    let days = (now - updated_at) / DAY_MS;
    match days {
        d if d <= 7.0 => 0,
        d if d <= 30.0 => 1,
        d if d <= 365.0 => 2,
        _ => 3,
    }
}

/// The order of pages, larger first: exact title, phrase, every term itself rather than by pairs, terms together in one
/// block, score, relations, age.
type PageKey<'a> = (
    bool,
    bool,
    bool,
    usize,
    i64,
    u8,
    Reverse<u8>,
    Reverse<&'a str>,
);

/// Every page of `corpus` that matches, best first. `entries` are those of `corpus`, `anchors` the pages the caller
/// named and may read, and `now` the start of today in milliseconds since 1970.
pub(super) fn rank<'a>(
    reader: &Reader,
    query: &Query,
    corpus: &[&'a PageMeta],
    entries: &[Arc<PageEntry>],
    anchors: &[&'a PageMeta],
    now: f64,
) -> Vec<Hit<'a>> {
    let scans: Vec<_> = corpus
        .iter()
        .zip(entries)
        .map(|(page, entry)| scan(reader, query, page, entry))
        .collect();

    let pages = scans.len();
    let blocks: usize = entries.iter().map(|entry| entry.units.len()).sum();
    let page_average = scans.iter().map(|s| s.length).sum::<f64>() / pages.max(1) as f64;
    let block_average = entries
        .iter()
        .flat_map(|entry| &entry.units)
        .map(|unit| f64::from(unit.words))
        .sum::<f64>()
        / blocks.max(1) as f64;
    let (page_idf, block_idf): (Vec<_>, Vec<_>) = (0..query.terms.len())
        .map(|term| {
            let in_pages = scans
                .iter()
                .filter(|s| s.title[term].is_some() || s.units.values().any(|u| u[term].tf > 0.0))
                .count();
            let in_blocks = scans
                .iter()
                .flat_map(|s| s.units.values())
                .filter(|u| u[term].tf > 0.0)
                .count();
            (idf(pages, in_pages), idf(blocks, in_blocks))
        })
        .unzip();

    let anchors: Vec<_> = anchors
        .iter()
        .map(|&page| Anchor {
            page,
            links: links(reader, &page.id),
            parent: page
                .parent_id
                .as_deref()
                .filter(|parent| reader.check(parent).is_ok()),
        })
        .collect();

    let several = query.terms.len() > 1;
    let mut hits: Vec<(PageKey<'a>, Hit<'a>)> = Vec::new();
    for ((&page, entry), scan) in corpus.iter().zip(entries).zip(scans) {
        let tagged = query
            .tags
            .iter()
            .all(|wanted| entry.tags.iter().any(|tag| tag_matches(tag, wanted)));
        if !tagged || !scan.matches() {
            continue;
        }
        let texts = Texts {
            reader: *reader,
            id: &page.id,
            made: OnceCell::new(),
        };

        let mut blocks = Vec::new();
        let mut phrase_found = several && entry.title.contains(&query.phrase);
        for (&unit, found) in &scan.units {
            let Some(&held) = entry.units.get(unit as usize) else {
                continue;
            };
            let covered = found.iter().filter(|f| f.tf > 0.0).count();
            let phrase =
                several && found.iter().all(|f| f.exact) && texts.get(unit).contains(&query.phrase);
            phrase_found |= phrase;
            let weight = if held.heading { 1.5 } else { 1.0 };
            let score: f64 = found
                .iter()
                .zip(&block_idf)
                .filter(|(f, _)| f.tf > 0.0)
                .map(|(f, idf)| {
                    weight * idf * saturated(f.tf, f64::from(held.words), block_average)
                })
                .sum();
            blocks.push((phrase, covered, score, unit));
        }
        blocks.sort_by(|a, b| {
            (b.0, b.1)
                .cmp(&(a.0, a.1))
                .then_with(|| b.2.total_cmp(&a.2))
                .then_with(|| a.3.cmp(&b.3))
        });

        let mut score = blocks.first().map_or(0.0, |best| best.2);
        let mut exact = true;
        for (term, idf) in page_idf.iter().enumerate() {
            let tf: f64 = scan.units.values().map(|u| u[term].tf).sum();
            if tf > 0.0 {
                score += idf * saturated(tf, scan.length, page_average);
            }
            let title = scan.title[term];
            score += match title {
                Some(true) => 2.0 * idf,
                Some(false) => *idf,
                None => 0.0,
            };
            let in_heading = scan.units.iter().any(|(&unit, found)| {
                found[term].tf > 0.0 && entry.units.get(unit as usize).is_some_and(|u| u.heading)
            });
            if in_heading {
                score += idf;
            }
            exact &= title == Some(true) || scan.units.values().any(|u| u[term].exact);
        }

        let key = (
            !query.phrase.is_empty() && entry.title == query.phrase,
            phrase_found,
            exact,
            blocks.first().map_or(0, |best| best.1),
            // hundredths, so that scores that differ by noise are tied and the relations decide
            (score * 100.0).round() as i64,
            related(reader, page, &anchors),
            Reverse(age_step(now, page.updated_at)),
            Reverse(page.id.as_str()),
        );
        hits.push((
            key,
            Hit {
                page,
                title_match: scan.title.iter().any(Option::is_some),
                units: blocks.into_iter().map(|b| b.3).collect(),
                found: scan.units,
            },
        ));
    }
    hits.sort_by(|a, b| b.0.cmp(&a.0));
    hits.into_iter().map(|(_, hit)| hit).collect()
}
