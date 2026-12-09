//! Three-way merge of page files over block spans. A pure function
//! of three byte strings and their parsed envelopes; it reads no file.
//!
//! The pieces, in the order the algorithm uses them:
//!
//! 1. `View` reads the units of a version: byte-order mark, frontmatter, and one unit per
//!    `Block` or `Group` span. A unit's *content* is its span without the tail (the trailing run
//!    of `\r` and `\n`), with CRLF read as LF; contents are interned to `u32` for alignment.
//! 2. `align` pairs the units of the base with those of a side: persistent `^id` anchors first,
//!    then the leftmost and the rightmost longest common subsequence (`lcs_extremes`) between the
//!    anchors. Where the two extremes disagree, the stretch is replaced as a whole.
//! 3. `build_hunks` turns an alignment into hunks `(a, b, replacement)` by comparing full span
//!    bytes. Hunks of the two sides that interact form clusters, which are applied or reported as
//!    conflict regions.
//! 4. `assemble` emits the blocks, each with the bytes of the side that owns it, and repairs the
//!    line breaks where two blocks that were not neighbours would fuse.

use crate::envelope::{Page, SpanKind};
use crate::ops::Region;
use std::collections::HashMap;
use std::ops::Range;

/// One of the three inputs: the file's bytes and the envelope `parse_page` produced for them.
#[derive(Debug, Clone, Copy)]
pub struct Version<'a> {
    pub bytes: &'a [u8],
    pub page: &'a Page,
}

/// The outcome of a merge. A conflict never carries partial bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeResult {
    Clean { bytes: Vec<u8> },
    Conflict { regions: Vec<Region> },
}

/// A matrix with more cells than this is not built; the whole undecided stretch is replaced
/// instead, which is the conservative answer (it can only turn a clean merge into a conflict).
const MAX_LCS_CELLS: usize = 4_000_000;

use crate::frontmatter_patch::split_frontmatter_keys;

type Splitter<'s> = dyn Fn(&str) -> Option<Vec<(String, Range<usize>)>> + 's;

/// Three-way merge of `ours` (the file on disk) and `theirs` (the incoming change applied to the
/// base by write-back) against `base`.
pub fn merge(base: &Version, ours: &Version, theirs: &Version) -> MergeResult {
    merge_impl(base, ours, theirs, &split_frontmatter_keys, true)
}

fn merge_impl(
    base: &Version,
    ours: &Version,
    theirs: &Version,
    split: &Splitter,
    shortcuts: bool,
) -> MergeResult {
    if shortcuts {
        if ours.bytes == theirs.bytes || theirs.bytes == base.bytes {
            return MergeResult::Clean {
                bytes: ours.bytes.to_vec(),
            };
        }
        if ours.bytes == base.bytes {
            return MergeResult::Clean {
                bytes: theirs.bytes.to_vec(),
            };
        }
    }

    let mut interner = Interner::default();
    let b = View::new(base, &mut interner);
    let o = View::new(ours, &mut interner);
    let t = View::new(theirs, &mut interner);

    let mut regions = Vec::new();
    let mut out = Vec::new();

    out.extend_from_slice(&merge_bom(&b, &o, &t, &mut regions));
    let frontmatter = merge_frontmatter(&b, &o, &t, split, &mut regions);
    out.extend_from_slice(&frontmatter);
    let blocks = merge_blocks(&b, &o, &t, MAX_LCS_CELLS);
    match blocks {
        Ok(bytes) => {
            // A frontmatter that ends without a line break cannot be followed by a block.
            if !bytes.is_empty() && !frontmatter.is_empty() && !ends_with_break(&frontmatter) {
                out.extend_from_slice(line_break_of(&frontmatter));
            }
            out.extend_from_slice(&bytes);
        }
        Err(mut r) => regions.append(&mut r),
    }
    if regions.is_empty() {
        MergeResult::Clean { bytes: out }
    } else {
        MergeResult::Conflict { regions }
    }
}

// ---------------------------------------------------------------------------------------------
// Views and units
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct Interner {
    ids: HashMap<Vec<u8>, u32>,
    scratch: Vec<u8>,
}

impl Interner {
    /// The id of a unit's content: its bytes without the tail, CRLF read as LF.
    fn content_id(&mut self, span: &[u8]) -> u32 {
        let mut end = span.len();
        while end > 0 && matches!(span[end - 1], b'\r' | b'\n') {
            end -= 1;
        }
        self.scratch.clear();
        let mut k = 0;
        while k < end {
            if span[k] == b'\r' && k + 1 < end && span[k + 1] == b'\n' {
                k += 1;
                continue;
            }
            self.scratch.push(span[k]);
            k += 1;
        }
        if let Some(&id) = self.ids.get(self.scratch.as_slice()) {
            return id;
        }
        let id = self.ids.len() as u32;
        self.ids.insert(self.scratch.clone(), id);
        id
    }
}

struct Unit {
    range: Range<usize>,
    /// The persistent `^id` of the block, or of the first block of a group that has one.
    id: Option<String>,
    cid: u32,
}

struct View<'a> {
    bytes: &'a [u8],
    bom: Option<Range<usize>>,
    frontmatter: Option<Range<usize>>,
    /// The frontmatter parsed as YAML (`Page::frontmatter`); a block that did not parse is one
    /// unit.
    frontmatter_parsed: bool,
    units: Vec<Unit>,
}

impl<'a> View<'a> {
    fn new(v: &Version<'a>, interner: &mut Interner) -> Self {
        let children = v
            .page
            .doc
            .as_ref()
            .map_or(&[][..], super::model::DocNode::children);
        let block_id = |i: usize| {
            children
                .get(i)
                .and_then(|n| n.attr("blockId"))
                .and_then(|x| x.as_str())
                .map(str::to_owned)
        };
        let mut view = View {
            bytes: v.bytes,
            bom: None,
            frontmatter: None,
            frontmatter_parsed: v.page.frontmatter.is_some(),
            units: Vec::new(),
        };
        for span in &v.page.spans {
            let id = match &span.kind {
                SpanKind::Bom => {
                    view.bom = Some(span.range.clone());
                    continue;
                }
                SpanKind::Frontmatter => {
                    view.frontmatter = Some(span.range.clone());
                    continue;
                }
                SpanKind::Block(i) => block_id(*i),
                SpanKind::Group(members) => members.iter().find_map(|i| block_id(*i)),
                // Only the over-limit shape (ENV-9) has one; such a page is read-only and the
                // caller does not merge it. Treated as one block so that nothing panics.
                SpanKind::Opaque => None,
            };
            let cid = interner.content_id(&v.bytes[span.range.clone()]);
            view.units.push(Unit {
                range: span.range.clone(),
                id,
                cid,
            });
        }
        view
    }

    fn unit_bytes(&self, i: usize) -> &'a [u8] {
        &self.bytes[self.units[i].range.clone()]
    }

    fn bom_bytes(&self) -> Option<&'a [u8]> {
        self.bom.clone().map(|r| &self.bytes[r])
    }

    fn fm_bytes(&self) -> Option<&'a [u8]> {
        self.frontmatter.clone().map(|r| &self.bytes[r])
    }

    /// Where the frontmatter is, or would be, as a byte range (for a region).
    fn fm_range(&self) -> (usize, usize) {
        if let Some(r) = &self.frontmatter {
            (r.start, r.end)
        } else {
            let at = self.bom.as_ref().map_or(0, |r| r.end);
            (at, at)
        }
    }
}

enum Pick {
    Ours,
    Theirs,
}

/// The three-way rule for one unit: equal in both sides keeps it, a side equal to the base takes
/// the other side, anything else is a conflict (`None`).
fn pick<T: PartialEq + ?Sized>(base: &T, ours: &T, theirs: &T) -> Option<Pick> {
    if ours == theirs || theirs == base {
        Some(Pick::Ours)
    } else if ours == base {
        Some(Pick::Theirs)
    } else {
        None
    }
}

fn ends_with_break(bytes: &[u8]) -> bool {
    matches!(bytes.last(), Some(b'\n' | b'\r'))
}

/// The line break a byte string uses: its last one, LF if it has none.
fn line_break_of(bytes: &[u8]) -> &'static [u8] {
    for k in (0..bytes.len()).rev() {
        match bytes[k] {
            b'\n' => {
                return if k > 0 && bytes[k - 1] == b'\r' {
                    b"\r\n"
                } else {
                    b"\n"
                };
            }
            b'\r' => return b"\r",
            _ => {}
        }
    }
    b"\n"
}

// ---------------------------------------------------------------------------------------------
// Byte-order mark and frontmatter
// ---------------------------------------------------------------------------------------------

fn merge_bom<'a>(b: &View<'a>, o: &View<'a>, t: &View<'a>, regions: &mut Vec<Region>) -> Vec<u8> {
    let (bb, ob, tb) = (b.bom_bytes(), o.bom_bytes(), t.bom_bytes());
    match pick(&bb, &ob, &tb) {
        Some(Pick::Ours) => ob.unwrap_or_default().to_vec(),
        Some(Pick::Theirs) => tb.unwrap_or_default().to_vec(),
        None => {
            let r = |v: &View| v.bom.as_ref().map_or((0, 0), |r| (r.start, r.end));
            regions.push(Region {
                unit: "bom".into(),
                base: r(b),
                ours: r(o),
                theirs: r(t),
            });
            Vec::new()
        }
    }
}

/// The frontmatter block cut into the pieces the key rule works on. Ranges are relative to the
/// frontmatter block's bytes.
struct FmSplit<'a> {
    bytes: &'a [u8],
    /// Offset of the block in the file.
    start: usize,
    opener: Range<usize>,
    /// Bytes between the opener and the first key (a leading comment), possibly empty.
    preamble: Range<usize>,
    entries: Vec<(String, Range<usize>)>,
    closer: Range<usize>,
}

impl<'a> FmSplit<'a> {
    /// `None` when the version has no frontmatter, it did not parse as YAML, or the splitter
    /// declines, duplicates a key, or returns entries that overlap or leave more than a line
    /// terminator between them. The splitter's spans stop before each entry's line terminator and
    /// the comments after the last entry lie outside every span (`split_frontmatter_keys`), so
    /// each entry is extended to the next entry's start and the last to the end of the YAML:
    /// every entry then owns its terminator, and the entries tile the YAML.
    fn new(v: &View<'a>, split: &Splitter) -> Option<Self> {
        let range = v.frontmatter.clone()?;
        if !v.frontmatter_parsed {
            return None;
        }
        let bytes = &v.bytes[range.clone()];
        let opener_end = bytes.iter().position(|&c| c == b'\n')? + 1;
        let mut end = bytes.len();
        while end > 0 && matches!(bytes[end - 1], b'\r' | b'\n') {
            end -= 1;
        }
        let closer_start = bytes[..end].iter().rposition(|&c| c == b'\n')? + 1;
        if closer_start < opener_end {
            return None;
        }
        let yaml = std::str::from_utf8(&bytes[opener_end..closer_start]).ok()?;
        let entries = split(yaml)?;
        let mut at = entries.first().map_or(yaml.len(), |e| e.1.start);
        let preamble = opener_end..opener_end + at;
        let mut shifted: Vec<(String, Range<usize>)> = Vec::with_capacity(entries.len());
        let starts: Vec<usize> = entries
            .iter()
            .map(|e| e.1.start)
            .skip(1)
            .chain(std::iter::once(yaml.len()))
            .collect();
        for ((key, r), next) in entries.into_iter().zip(starts) {
            let gap = yaml.as_bytes().get(r.end..next);
            let only_breaks = gap.is_some_and(|g| g.iter().all(|c| matches!(c, b'\r' | b'\n')));
            if r.start != at || r.end < r.start || next < r.end || next > yaml.len() {
                return None;
            }
            // the last entry also takes the comments after it, which no span owns
            if !only_breaks && next != yaml.len() {
                return None;
            }
            at = next;
            if shifted.iter().any(|(k, _)| *k == key) {
                return None;
            }
            shifted.push((key, r.start + opener_end..next + opener_end));
        }
        if at != yaml.len() {
            return None;
        }
        Some(FmSplit {
            bytes,
            start: range.start,
            opener: 0..opener_end,
            preamble,
            entries: shifted,
            closer: closer_start..bytes.len(),
        })
    }

    fn entry(&self, key: &str) -> Option<&'a [u8]> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, r)| &self.bytes[r.clone()])
    }

    /// The byte range of an entry in the file, or the place where it would be.
    fn entry_range(&self, key: &str) -> (usize, usize) {
        match self.entries.iter().find(|(k, _)| k == key) {
            Some((_, r)) => (self.start + r.start, self.start + r.end),
            None => (
                self.start + self.closer.start,
                self.start + self.closer.start,
            ),
        }
    }
}

fn merge_frontmatter<'a>(
    b: &View<'a>,
    o: &View<'a>,
    t: &View<'a>,
    split: &Splitter,
    regions: &mut Vec<Region>,
) -> Vec<u8> {
    if let (Some(sb), Some(so), Some(st)) = (
        FmSplit::new(b, split),
        FmSplit::new(o, split),
        FmSplit::new(t, split),
    ) {
        return merge_keys(b, o, t, &sb, &so, &st, regions);
    }
    // One unit compared by bytes: nothing is merged inside it.
    let (bb, ob, tb) = (b.fm_bytes(), o.fm_bytes(), t.fm_bytes());
    match pick(&bb, &ob, &tb) {
        Some(Pick::Ours) => ob.unwrap_or_default().to_vec(),
        Some(Pick::Theirs) => tb.unwrap_or_default().to_vec(),
        None => {
            regions.push(Region {
                unit: "frontmatter".into(),
                base: b.fm_range(),
                ours: o.fm_range(),
                theirs: t.fm_range(),
            });
            Vec::new()
        }
    }
}

const ID_KEY: &str = "id";

/// Key-by-key merge. The opener, the preamble and the closer are units too, so that a change of
/// theirs to them is not lost; a conflict there is a `frontmatter` region.
fn merge_keys(
    b: &View,
    o: &View,
    t: &View,
    sb: &FmSplit,
    so: &FmSplit,
    st: &FmSplit,
    regions: &mut Vec<Region>,
) -> Vec<u8> {
    let mut parts: Vec<&[u8]> = Vec::new();
    let mut frame_conflict = false;

    macro_rules! frame_piece {
        ($f:ident) => {{
            let pb = &sb.bytes[sb.$f.clone()];
            let po = &so.bytes[so.$f.clone()];
            let pt = &st.bytes[st.$f.clone()];
            match pick(pb, po, pt) {
                Some(Pick::Ours) => parts.push(po),
                Some(Pick::Theirs) => parts.push(pt),
                None => frame_conflict = true,
            }
        }};
    }

    frame_piece!(opener);
    frame_piece!(preamble);

    // Ours' keys in ours' order, then the keys only theirs has in theirs' order.
    let key_rule = |key: &str, regions: &mut Vec<Region>| -> Option<&[u8]> {
        let (kb, ko, kt) = (sb.entry(key), so.entry(key), st.entry(key));
        match pick(&kb, &ko, &kt) {
            Some(Pick::Ours) => ko,
            Some(Pick::Theirs) => kt,
            None => {
                regions.push(Region {
                    unit: format!("frontmatter:{key}"),
                    base: sb.entry_range(key),
                    ours: so.entry_range(key),
                    theirs: st.entry_range(key),
                });
                None
            }
        }
    };
    let ours_has_id = so.entry(ID_KEY).is_some();
    for (key, _) in &so.entries {
        if key == ID_KEY {
            // `id` never conflicts: ours' is kept.
            parts.extend(so.entry(ID_KEY));
        } else {
            parts.extend(key_rule(key, regions));
        }
    }
    for (key, _) in &st.entries {
        if so.entry(key).is_some() {
            continue;
        }
        if key == ID_KEY {
            if !ours_has_id {
                parts.extend(st.entry(ID_KEY));
            }
        } else {
            parts.extend(key_rule(key, regions));
        }
    }

    frame_piece!(closer);
    if frame_conflict {
        regions.push(Region {
            unit: "frontmatter".into(),
            base: b.fm_range(),
            ours: o.fm_range(),
            theirs: t.fm_range(),
        });
    }

    let mut out: Vec<u8> = Vec::new();
    for (k, part) in parts.iter().enumerate() {
        // An entry that ends without a line break would fuse with what follows.
        if k > 0 && !part.is_empty() && !ends_with_break(&out) && !out.is_empty() {
            out.extend_from_slice(line_break_of(&out));
        }
        out.extend_from_slice(part);
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Alignment
// ---------------------------------------------------------------------------------------------

type Pair = (usize, usize);

/// A base range and the matching side range that are replaced as a whole because the leftmost
/// and the rightmost alignment disagree about them (or the matrix was too large).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stretch {
    a: usize,
    b: usize,
    c: usize,
    d: usize,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Alignment {
    /// Corresponding units, ascending in both coordinates.
    pairs: Vec<Pair>,
    /// Ranges between pairs that are replaced as a whole, ascending.
    stretches: Vec<Stretch>,
}

struct Fenwick(Vec<usize>);

impl Fenwick {
    fn new(n: usize) -> Self {
        Fenwick(vec![0; n + 1])
    }
    fn add(&mut self, i: usize) {
        let mut i = i + 1;
        while i < self.0.len() {
            self.0[i] += 1;
            i += i.isolate_lowest_one();
        }
    }
    /// How many added indices are below `i`.
    fn below(&self, mut i: usize) -> usize {
        let mut sum = 0;
        while i > 0 {
            sum += self.0[i];
            i -= i.isolate_lowest_one();
        }
        sum
    }
}

/// Pairs the units that carry the same `^id` in base and in the side, ascending in the base. An
/// id that occurs twice in either version pairs nothing. A pair that crosses another is dropped
/// (the pairs crossing the most others first; ties are dropped together).
fn anchor_pairs(base: &[Unit], side: &[Unit]) -> Vec<Pair> {
    fn index(units: &[Unit]) -> HashMap<&str, Option<usize>> {
        let mut map: HashMap<&str, Option<usize>> = HashMap::new();
        for (i, u) in units.iter().enumerate() {
            if let Some(id) = &u.id {
                map.entry(id).and_modify(|e| *e = None).or_insert(Some(i));
            }
        }
        map
    }
    let in_base = index(base);
    let in_side = index(side);
    let mut pairs: Vec<Pair> = Vec::new();
    for (i, u) in base.iter().enumerate() {
        let Some(id) = &u.id else { continue };
        if let (Some(Some(_)), Some(Some(j))) = (in_base.get(id.as_str()), in_side.get(id.as_str()))
        {
            pairs.push((i, *j));
        }
    }
    loop {
        if pairs.windows(2).all(|w| w[0].1 < w[1].1) {
            return pairs;
        }
        let mut sorted: Vec<usize> = pairs.iter().map(|p| p.1).collect();
        sorted.sort_unstable();
        let rank = |v: usize| sorted.binary_search(&v).unwrap_or(0);
        let n = pairs.len();
        let mut crossings = vec![0usize; n];
        let mut tree = Fenwick::new(n);
        for (k, p) in pairs.iter().enumerate() {
            let r = rank(p.1);
            crossings[k] += k - tree.below(r + 1);
            tree.add(r);
        }
        let mut tree = Fenwick::new(n);
        for (k, p) in pairs.iter().enumerate().rev() {
            let r = rank(p.1);
            crossings[k] += tree.below(r);
            tree.add(r);
        }
        let max = crossings.iter().copied().max().unwrap_or(0);
        let mut k = 0;
        pairs.retain(|_| {
            k += 1;
            crossings[k - 1] < max
        });
    }
}

struct Extremes {
    left: Vec<Pair>,
    right: Vec<Pair>,
    /// The ranges, in the two slices, that were left undecided because the matrix would exceed
    /// the cap. `left` and `right` hold only the pairs that every alignment has.
    undecided: Option<(Range<usize>, Range<usize>)>,
}

/// The leftmost (lexicographically smallest from the front) and the rightmost (largest from the
/// back) longest common subsequence of `a` and `b`, as index pairs.
///
/// Blocks that open or close both windows, equal, and occur once on each side are in every
/// longest common subsequence, so they are paired without a matrix; the matrices cover the rest.
fn lcs_extremes(a: &[u32], b: &[u32], max_cells: usize) -> Extremes {
    let mut count_a: HashMap<u32, usize> = HashMap::new();
    let mut count_b: HashMap<u32, usize> = HashMap::new();
    for &c in a {
        *count_a.entry(c).or_default() += 1;
    }
    for &c in b {
        *count_b.entry(c).or_default() += 1;
    }
    let unique = |c: u32| count_a[&c] == 1 && count_b.get(&c) == Some(&1);

    let (mut lo_a, mut hi_a, mut lo_b, mut hi_b) = (0, a.len(), 0, b.len());
    let mut front: Vec<Pair> = Vec::new();
    while lo_a < hi_a && lo_b < hi_b && a[lo_a] == b[lo_b] && unique(a[lo_a]) {
        front.push((lo_a, lo_b));
        lo_a += 1;
        lo_b += 1;
    }
    let mut back: Vec<Pair> = Vec::new();
    while lo_a < hi_a && lo_b < hi_b && a[hi_a - 1] == b[hi_b - 1] && unique(a[hi_a - 1]) {
        hi_a -= 1;
        hi_b -= 1;
        back.push((hi_a, hi_b));
    }
    back.reverse();

    let (ca, cb) = (&a[lo_a..hi_a], &b[lo_b..hi_b]);
    let (na, nb) = (ca.len(), cb.len());
    let assemble = |core: Vec<Pair>| -> Vec<Pair> {
        let mut all = front.clone();
        all.extend(core.into_iter().map(|(i, j)| (i + lo_a, j + lo_b)));
        all.extend(back.iter().copied());
        all
    };
    if na == 0 || nb == 0 {
        return Extremes {
            left: assemble(Vec::new()),
            right: assemble(Vec::new()),
            undecided: None,
        };
    }
    if na.saturating_mul(nb) > max_cells {
        return Extremes {
            left: assemble(Vec::new()),
            right: assemble(Vec::new()),
            undecided: Some((lo_a..hi_a, lo_b..hi_b)),
        };
    }

    let w = nb + 1;
    // suf[i][j]: LCS length of ca[i..] and cb[j..]; pre[i][j]: of ca[..i] and cb[..j].
    let mut suf = vec![0u32; (na + 1) * w];
    for i in (0..na).rev() {
        for j in (0..nb).rev() {
            suf[i * w + j] = if ca[i] == cb[j] {
                suf[(i + 1) * w + j + 1] + 1
            } else {
                suf[(i + 1) * w + j].max(suf[i * w + j + 1])
            };
        }
    }
    let mut pre = vec![0u32; (na + 1) * w];
    for i in 1..=na {
        for j in 1..=nb {
            pre[i * w + j] = if ca[i - 1] == cb[j - 1] {
                pre[(i - 1) * w + j - 1] + 1
            } else {
                pre[(i - 1) * w + j].max(pre[i * w + j - 1])
            };
        }
    }

    let mut left = Vec::new();
    let (mut i, mut j, mut need) = (0, 0, suf[0]);
    while need > 0 {
        let found = (i..na).find_map(|ii| {
            (j..nb)
                .find(|&jj| ca[ii] == cb[jj] && 1 + suf[(ii + 1) * w + jj + 1] == need)
                .map(|jj| (ii, jj))
        });
        let Some((ii, jj)) = found else {
            unreachable!("the suffix table always holds a next pair while need > 0")
        };
        left.push((ii, jj));
        i = ii + 1;
        j = jj + 1;
        need -= 1;
    }

    let mut right = Vec::new();
    let (mut i, mut j, mut need) = (na, nb, pre[na * w + nb]);
    while need > 0 {
        let found = (0..i).rev().find_map(|ii| {
            (0..j)
                .rev()
                .find(|&jj| ca[ii] == cb[jj] && 1 + pre[ii * w + jj] == need)
                .map(|jj| (ii, jj))
        });
        let Some((ii, jj)) = found else {
            unreachable!("the prefix table always holds a previous pair while need > 0")
        };
        right.push((ii, jj));
        i = ii;
        j = jj;
        need -= 1;
    }
    right.reverse();

    Extremes {
        left: assemble(left),
        right: assemble(right),
        undecided: None,
    }
}

/// Aligns the base units with the units of one side.
fn align(base: &[Unit], side: &[Unit], max_cells: usize) -> Alignment {
    let mut out = Alignment::default();
    let anchors = anchor_pairs(base, side);
    let (mut bx, mut sx) = (0, 0);
    let ends = [(base.len(), side.len())];
    for (k, &(i, j)) in anchors.iter().chain(ends.iter()).enumerate() {
        align_gap(base, side, bx..i, sx..j, max_cells, &mut out);
        if k < anchors.len() {
            out.pairs.push((i, j));
        }
        bx = i + 1;
        sx = j + 1;
    }
    out
}

/// Aligns `base[br]` with `side[sr]` (the units between two anchors) and appends the common
/// pairs and the ambiguous stretches to `out`.
fn align_gap(
    base: &[Unit],
    side: &[Unit],
    br: Range<usize>,
    sr: Range<usize>,
    max_cells: usize,
    out: &mut Alignment,
) {
    if br.is_empty() && sr.is_empty() {
        return;
    }
    let a: Vec<u32> = base[br.clone()].iter().map(|u| u.cid).collect();
    let b: Vec<u32> = side[sr.clone()].iter().map(|u| u.cid).collect();
    let ext = lcs_extremes(&a, &b, max_cells);
    let shift = |p: &Pair| (p.0 + br.start, p.1 + sr.start);

    let mut common: Vec<Pair> = Vec::new();
    let mut differing: Vec<Pair> = Vec::new();
    let (mut x, mut y) = (0, 0);
    while x < ext.left.len() || y < ext.right.len() {
        match (ext.left.get(x), ext.right.get(y)) {
            (Some(l), Some(r)) if l == r => {
                common.push(shift(l));
                x += 1;
                y += 1;
            }
            (Some(l), Some(r)) if l < r => {
                differing.push(shift(l));
                x += 1;
            }
            (Some(_), Some(r)) => {
                differing.push(shift(r));
                y += 1;
            }
            (Some(l), None) => {
                differing.push(shift(l));
                x += 1;
            }
            (None, Some(r)) => {
                differing.push(shift(r));
                y += 1;
            }
            (None, None) => break,
        }
    }
    out.pairs.extend(common.iter().copied());

    // The pairs on which the extremes differ, grouped by the common pairs around them: each
    // group is one ambiguous stretch, the smallest ranges that contain what differs.
    differing.sort_unstable();
    let group_of = |p: &Pair| common.partition_point(|c| c.0 < p.0);
    let mut k = 0;
    while k < differing.len() {
        let g = group_of(&differing[k]);
        let mut s = Stretch {
            a: usize::MAX,
            b: 0,
            c: usize::MAX,
            d: 0,
        };
        while k < differing.len() && group_of(&differing[k]) == g {
            let (i, j) = differing[k];
            s.a = s.a.min(i);
            s.b = s.b.max(i + 1);
            s.c = s.c.min(j);
            s.d = s.d.max(j + 1);
            k += 1;
        }
        out.stretches.push(s);
    }
    if let Some((ra, rb)) = ext.undecided {
        out.stretches.push(Stretch {
            a: ra.start + br.start,
            b: ra.end + br.start,
            c: rb.start + sr.start,
            d: rb.end + sr.start,
        });
    }
}

// ---------------------------------------------------------------------------------------------
// Hunks
// ---------------------------------------------------------------------------------------------

/// Base units `[a, b)` replaced by side units `[c, d)`. `a == b` is an insertion; `c == d` is a
/// deletion, and `c` is then where in the side the deletion happened.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Hunk {
    a: usize,
    b: usize,
    c: usize,
    d: usize,
}

impl Hunk {
    fn is_insertion(&self) -> bool {
        self.a == self.b
    }
}

enum Item {
    Pair(usize, usize),
    Stretch(Stretch),
}

/// Hunks of one side against the base, ascending. A gap between pairs whose base and side units
/// are both unpaired is one replacement (an edit of a block changes its content, so it pairs
/// with nothing); unpaired base units alone are deleted one by one; unpaired side units alone are
/// one insertion (a block inserted above an edited block sits at the edge of the edit). A paired
/// unit whose span bytes differ is replaced, and a stretch is one replacement.
fn build_hunks(base: &View, side: &View, aln: &Alignment) -> Vec<Hunk> {
    let mut items: Vec<(Pair, Item)> = Vec::new();
    for &(i, j) in &aln.pairs {
        items.push(((i, j), Item::Pair(i, j)));
    }
    for s in &aln.stretches {
        items.push(((s.a, s.c), Item::Stretch(s.clone())));
    }
    items.sort_by_key(|(k, _)| *k);

    let mut hunks = Vec::new();
    let (mut bx, mut sx) = (0, 0);
    let gap = |hunks: &mut Vec<Hunk>, bx: usize, sx: usize, a: usize, c: usize| {
        if bx < a && sx < c {
            // Units of both sides that nothing pairs: the side replaced them (an edit).
            hunks.push(Hunk {
                a: bx,
                b: a,
                c: sx,
                d: c,
            });
            return;
        }
        for i in bx..a {
            hunks.push(Hunk {
                a: i,
                b: i + 1,
                c: sx,
                d: sx,
            });
        }
        if c > sx {
            hunks.push(Hunk {
                a,
                b: a,
                c: sx,
                d: c,
            });
        }
    };
    for (_, item) in items {
        match item {
            Item::Pair(i, j) => {
                gap(&mut hunks, bx, sx, i, j);
                if base.unit_bytes(i) != side.unit_bytes(j) {
                    hunks.push(Hunk {
                        a: i,
                        b: i + 1,
                        c: j,
                        d: j + 1,
                    });
                }
                bx = i + 1;
                sx = j + 1;
            }
            Item::Stretch(s) => {
                gap(&mut hunks, bx, sx, s.a, s.c);
                let same = s.b - s.a == s.d - s.c
                    && (0..s.b - s.a).all(|k| base.unit_bytes(s.a + k) == side.unit_bytes(s.c + k));
                if !same {
                    hunks.push(Hunk {
                        a: s.a,
                        b: s.b,
                        c: s.c,
                        d: s.d,
                    });
                }
                bx = s.b;
                sx = s.d;
            }
        }
    }
    gap(&mut hunks, bx, sx, base.units.len(), side.units.len());
    hunks
}

/// For each base unit, the side unit paired with it.
fn pair_map(aln: &Alignment, base_len: usize) -> Vec<Option<usize>> {
    let mut map = vec![None; base_len];
    for &(i, j) in &aln.pairs {
        map[i] = Some(j);
    }
    map
}

/// Both ranges are non-empty and intersecting; an insertion strictly inside the
/// other range; two insertions at one position. An insertion at the edge of another hunk does
/// not interact with it.
fn interacts(h: &Hunk, k: &Hunk) -> bool {
    match (h.is_insertion(), k.is_insertion()) {
        (false, false) => h.a < k.b && k.a < h.b,
        (true, true) => h.a == k.a,
        (true, false) => k.a < h.a && h.a < k.b,
        (false, true) => h.a < k.a && k.a < h.b,
    }
}

struct Dsu(Vec<usize>);

impl Dsu {
    fn find(&mut self, mut x: usize) -> usize {
        while self.0[x] != x {
            self.0[x] = self.0[self.0[x]];
            x = self.0[x];
        }
        x
    }
    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[b] = a;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Blocks
// ---------------------------------------------------------------------------------------------

/// An emitted block with its bytes and where it stands in ours and in theirs, if anywhere.
struct Blk<'a> {
    bytes: &'a [u8],
    o: Option<usize>,
    t: Option<usize>,
}

struct Piece<'a> {
    a: usize,
    b: usize,
    blocks: Vec<Blk<'a>>,
}

/// The side range matching the base range `[a, b)` in a cluster: the replacements of the side's
/// hunks, widened over the side's units paired with base units inside the range.
fn side_span(hunks: &[&Hunk], pm: &[Option<usize>], a: usize, b: usize) -> (usize, usize) {
    let mut lo = hunks.iter().map(|h| h.c).min().unwrap_or(0);
    let mut hi = hunks.iter().map(|h| h.d).max().unwrap_or(0);
    for j in pm[a..b].iter().flatten() {
        lo = lo.min(*j);
        hi = hi.max(*j + 1);
    }
    (lo, hi)
}

fn blocks_of<'a>(v: &View<'a>, h: &Hunk, ours: bool, other: Option<&Hunk>) -> Vec<Blk<'a>> {
    (h.c..h.d)
        .map(|j| {
            let twin = other.map(|x| x.c + (j - h.c));
            Blk {
                bytes: v.unit_bytes(j),
                o: if ours { Some(j) } else { twin },
                t: if ours { twin } else { Some(j) },
            }
        })
        .collect()
}

fn replacement_equal(o: &View, ho: &Hunk, t: &View, ht: &Hunk) -> bool {
    ho.d - ho.c == ht.d - ht.c
        && (0..ho.d - ho.c).all(|k| o.unit_bytes(ho.c + k) == t.unit_bytes(ht.c + k))
}

/// Merges the block units. `Ok(bytes)` is the file after the byte-order mark and frontmatter.
fn merge_blocks(b: &View, o: &View, t: &View, max_cells: usize) -> Result<Vec<u8>, Vec<Region>> {
    let aln_o = align(&b.units, &o.units, max_cells);
    let aln_t = align(&b.units, &t.units, max_cells);
    let ho = build_hunks(b, o, &aln_o);
    let ht = build_hunks(b, t, &aln_t);
    let pm_o = pair_map(&aln_o, b.units.len());
    let pm_t = pair_map(&aln_t, b.units.len());

    // Clusters of interacting hunks; theirs are numbered after ours.
    let mut dsu = Dsu((0..ho.len() + ht.len()).collect());
    for (x, h) in ho.iter().enumerate() {
        let first = ht.partition_point(|k| k.b < h.a);
        for (y, k) in ht.iter().enumerate().skip(first) {
            if k.a > h.b {
                break;
            }
            if interacts(h, k) {
                dsu.union(x, ho.len() + y);
            }
        }
    }
    let mut clusters: Vec<(Vec<usize>, Vec<usize>)> = Vec::new();
    let mut slot: HashMap<usize, usize> = HashMap::new();
    for n in 0..ho.len() + ht.len() {
        let root = dsu.find(n);
        let s = *slot.entry(root).or_insert_with(|| {
            clusters.push((Vec::new(), Vec::new()));
            clusters.len() - 1
        });
        if n < ho.len() {
            clusters[s].0.push(n);
        } else {
            clusters[s].1.push(n - ho.len());
        }
    }

    let mut regions = Vec::new();
    let mut pieces: Vec<Piece> = Vec::new();
    for (xs, ys) in &clusters {
        let (co, ct): (Vec<&Hunk>, Vec<&Hunk>) = (
            xs.iter().map(|&x| &ho[x]).collect(),
            ys.iter().map(|&y| &ht[y]).collect(),
        );
        if ct.is_empty() {
            for h in &co {
                pieces.push(Piece {
                    a: h.a,
                    b: h.b,
                    blocks: blocks_of(o, h, true, None),
                });
            }
        } else if co.is_empty() {
            for h in &ct {
                pieces.push(Piece {
                    a: h.a,
                    b: h.b,
                    blocks: blocks_of(t, h, false, None),
                });
            }
        } else if co.len() == 1
            && ct.len() == 1
            && (co[0].a, co[0].b) == (ct[0].a, ct[0].b)
            && replacement_equal(o, co[0], t, ct[0])
        {
            pieces.push(Piece {
                a: co[0].a,
                b: co[0].b,
                blocks: blocks_of(o, co[0], true, Some(ct[0])),
            });
        } else if co.iter().chain(ct.iter()).all(|h| h.is_insertion()) {
            // Insertions at one position: ours first, then theirs.
            for h in &co {
                pieces.push(Piece {
                    a: h.a,
                    b: h.b,
                    blocks: blocks_of(o, h, true, None),
                });
            }
            for h in &ct {
                pieces.push(Piece {
                    a: h.a,
                    b: h.b,
                    blocks: blocks_of(t, h, false, None),
                });
            }
        } else {
            let a = co.iter().chain(ct.iter()).map(|h| h.a).min().unwrap_or(0);
            let z = co.iter().chain(ct.iter()).map(|h| h.b).max().unwrap_or(0);
            regions.push(Region {
                unit: "blocks".into(),
                base: (a, z),
                ours: side_span(&co, &pm_o, a, z),
                theirs: side_span(&ct, &pm_t, a, z),
            });
        }
    }

    if regions.is_empty() {
        regions = duplicated_moves(b, o, t, &aln_o, &aln_t, &ho, &ht);
    }
    if !regions.is_empty() {
        regions.sort_by_key(|r| r.base);
        return Err(regions);
    }

    // Insertions first at a position, then the hunk that starts there.
    pieces.sort_by_key(|p| (p.a, u8::from(p.a != p.b)));
    let n = b.units.len();
    let mut emitted: Vec<Blk> = Vec::new();
    let mut next = 0;
    let mut p = 0;
    loop {
        while next < pieces.len() && pieces[next].a == p && pieces[next].a == pieces[next].b {
            emitted.append(&mut pieces[next].blocks);
            next += 1;
        }
        if p >= n {
            break;
        }
        if next < pieces.len() && pieces[next].a == p {
            let end = pieces[next].b;
            emitted.append(&mut pieces[next].blocks);
            next += 1;
            p = end;
            continue;
        }
        let (Some(i), Some(j)) = (pm_o[p], pm_t[p]) else {
            unreachable!("a base unit that no hunk touches is paired in both sides")
        };
        emitted.push(Blk {
            bytes: o.unit_bytes(i),
            o: Some(i),
            t: Some(j),
        });
        p += 1;
    }
    Ok(join_blocks(&emitted))
}

/// After the clusters: a base unit that both sides deleted, with a block of equal content
/// inserted by each side in different places, would be duplicated by applying both.
fn duplicated_moves(
    b: &View,
    o: &View,
    t: &View,
    aln_o: &Alignment,
    aln_t: &Alignment,
    ho: &[Hunk],
    ht: &[Hunk],
) -> Vec<Region> {
    // Unpaired side units inside a hunk, by content, with the position of the hunk.
    fn inserted(v: &View, aln: &Alignment, hunks: &[Hunk]) -> HashMap<u32, Vec<(usize, usize)>> {
        let mut paired = vec![false; v.units.len()];
        for &(_, j) in &aln.pairs {
            paired[j] = true;
        }
        let mut map: HashMap<u32, Vec<(usize, usize)>> = HashMap::new();
        for h in hunks {
            for j in (h.c..h.d).filter(|&j| !paired[j]) {
                map.entry(v.units[j].cid).or_default().push((j, h.a));
            }
        }
        map
    }
    let (pm_o, pm_t) = (
        pair_map(aln_o, b.units.len()),
        pair_map(aln_t, b.units.len()),
    );
    let (ins_o, ins_t) = (inserted(o, aln_o, ho), inserted(t, aln_t, ht));
    let mut regions = Vec::new();
    for i in 0..b.units.len() {
        if pm_o[i].is_some() || pm_t[i].is_some() {
            continue;
        }
        let cid = b.units[i].cid;
        let (Some(xs), Some(ys)) = (ins_o.get(&cid), ins_t.get(&cid)) else {
            continue;
        };
        // An insertion that both sides made at the same place is not a second copy.
        let lone_o = xs.iter().find(|x| !ys.iter().any(|y| y.1 == x.1));
        let lone_t = ys.iter().find(|y| !xs.iter().any(|x| x.1 == y.1));
        if let (Some(&(j, _)), Some(&(k, _))) = (lone_o, lone_t) {
            regions.push(Region {
                unit: "blocks".into(),
                base: (i, i + 1),
                ours: (j, j + 1),
                theirs: (k, k + 1),
            });
        }
    }
    regions
}

/// The number of line breaks (LF, CRLF, lone CR) in the trailing `\r`/`\n` run of a span.
fn tail_breaks(span: &[u8]) -> usize {
    let mut start = span.len();
    while start > 0 && matches!(span[start - 1], b'\r' | b'\n') {
        start -= 1;
    }
    let tail = &span[start..];
    let mut count = 0;
    let mut k = 0;
    while k < tail.len() {
        if tail[k] == b'\r' && tail.get(k + 1) == Some(&b'\n') {
            k += 1;
        }
        count += 1;
        k += 1;
    }
    count
}

/// Concatenates the blocks, each with its own bytes. Where a block `P` precedes a block `N` that
/// did not follow it in ours or in theirs and `P`'s tail has fewer than two line breaks, `P` gets
/// line breaks, in its own style, until it has two.
fn join_blocks(blocks: &[Blk]) -> Vec<u8> {
    let mut out = Vec::with_capacity(blocks.iter().map(|b| b.bytes.len() + 2).sum());
    for (k, p) in blocks.iter().enumerate() {
        out.extend_from_slice(p.bytes);
        let Some(n) = blocks.get(k + 1) else { break };
        let follows =
            |x: Option<usize>, y: Option<usize>| matches!((x, y), (Some(x), Some(y)) if y == x + 1);
        if follows(p.o, n.o) || follows(p.t, n.t) {
            continue;
        }
        let have = tail_breaks(p.bytes);
        if have < 2 {
            let style = line_break_of(p.bytes);
            for _ in have..2 {
                out.extend_from_slice(style);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::{GroupConstruct, Span};
    use crate::model::DocNode;
    use serde_json::{Map, Value, json};

    struct Built {
        bytes: Vec<u8>,
        page: Page,
    }

    impl Built {
        fn version(&self) -> Version<'_> {
            Version {
                bytes: &self.bytes,
                page: &self.page,
            }
        }
    }

    /// The `^id` a piece ends with, as the mapping would set `attrs.blockId` (BID-1).
    fn trailing_id(piece: &str) -> Option<String> {
        let last = piece.trim_end().rsplit([' ', '\t']).next()?;
        let id = last.strip_prefix('^')?;
        (!id.is_empty() && piece.trim_end().len() > last.len()).then(|| id.to_owned())
    }

    /// Builds a page by hand: `units` are span texts including their tails. A text that starts
    /// with `- ` and has two or more such lines is a `Group`; any other is a `Block`.
    fn build(bom: bool, fm: Option<&str>, units: &[&str]) -> Built {
        let mut bytes = Vec::new();
        let mut spans = Vec::new();
        if bom {
            bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            spans.push(Span {
                range: 0..3,
                kind: SpanKind::Bom,
            });
        }
        if let Some(f) = fm {
            let start = bytes.len();
            bytes.extend_from_slice(f.as_bytes());
            spans.push(Span {
                range: start..bytes.len(),
                kind: SpanKind::Frontmatter,
            });
        }
        let mut nodes = Vec::new();
        let mut groups = Vec::new();
        for text in units {
            let start = bytes.len();
            bytes.extend_from_slice(text.as_bytes());
            let members = if text.starts_with("- ") {
                text.lines().filter(|l| l.starts_with("- ")).count()
            } else {
                1
            };
            let first = nodes.len();
            for m in 0..members {
                let mut node = DocNode::new("paragraph");
                if let (0, Some(id)) = (m, trailing_id(text)) {
                    node = node.with_attrs(json!({ "blockId": id }).as_object().unwrap().clone());
                }
                nodes.push(node);
            }
            let kind = if members >= 2 {
                groups.push(GroupConstruct::List);
                SpanKind::Group((first..first + members).collect())
            } else {
                SpanKind::Block(first)
            };
            spans.push(Span {
                range: start..bytes.len(),
                kind,
            });
        }
        let page = Page {
            spans,
            doc: Some(DocNode::new("doc").with_content(nodes)),
            frontmatter: fm.map(|_| Map::<String, Value>::new()),
            read_only: None,
            groups,
        };
        Built { bytes, page }
    }

    fn blocks(units: &[&str]) -> Built {
        build(false, None, units)
    }

    /// Test-only splitter for simple frontmatter (`key: value` lines, indented or `#` lines
    /// belonging to the key above). The real splitter is `FPPatch`'s.
    fn test_split(yaml: &str) -> Option<Vec<(String, Range<usize>)>> {
        let mut entries: Vec<(String, Range<usize>)> = Vec::new();
        let mut at = 0;
        for line in yaml.split_inclusive('\n') {
            let first = line.chars().next()?;
            if first.is_alphabetic() || first == '_' {
                let key = line.split(':').next()?.to_owned();
                entries.push((key, at..at + line.len()));
            } else {
                entries.last_mut()?.1.end = at + line.len();
            }
            at += line.len();
        }
        Some(entries)
    }

    fn run(b: &Built, o: &Built, t: &Built) -> MergeResult {
        merge_impl(&b.version(), &o.version(), &t.version(), &test_split, true)
    }

    fn clean(r: MergeResult) -> String {
        match r {
            MergeResult::Clean { bytes } => String::from_utf8(bytes).unwrap(),
            MergeResult::Conflict { regions } => panic!("expected clean, got {regions:?}"),
        }
    }

    fn conflict(r: MergeResult) -> Vec<Region> {
        match r {
            MergeResult::Conflict { regions } => regions,
            MergeResult::Clean { bytes } => {
                panic!(
                    "expected conflict, got {:?}",
                    String::from_utf8_lossy(&bytes)
                )
            }
        }
    }

    fn region(unit: &str, base: Pair, ours: Pair, theirs: Pair) -> Region {
        Region {
            unit: unit.into(),
            base,
            ours,
            theirs,
        }
    }

    #[test]
    fn insert_above_an_edited_block_merges_cleanly() {
        let b = blocks(&["a\n\n", "b\n\n", "c\n"]);
        let o = blocks(&["a\n\n", "z\n\n", "b\n\n", "c\n"]);
        let t = blocks(&["a\n\n", "B\n\n", "c\n"]);
        assert_eq!(clean(run(&b, &o, &t)), "a\n\nz\n\nB\n\nc\n");
        assert_eq!(clean(run(&b, &t, &o)), "a\n\nz\n\nB\n\nc\n");
    }

    #[test]
    fn both_sides_edit_the_same_block_conflict() {
        let b = blocks(&["a\n\n", "b\n\n", "c\n"]);
        let o = blocks(&["a\n\n", "b1\n\n", "c\n"]);
        let t = blocks(&["a\n\n", "b2\n\n", "c\n"]);
        assert_eq!(
            conflict(run(&b, &o, &t)),
            vec![region("blocks", (1, 2), (1, 2), (1, 2))]
        );
    }

    #[test]
    fn edits_of_different_blocks_merge() {
        let b = blocks(&["a\n\n", "b\n\n", "c\n"]);
        let o = blocks(&["a1\n\n", "b\n\n", "c\n"]);
        let t = blocks(&["a\n\n", "b\n\n", "c1\n"]);
        assert_eq!(clean(run(&b, &o, &t)), "a1\n\nb\n\nc1\n");
    }

    #[test]
    fn both_sides_delete_the_same_block() {
        let b = blocks(&["a\n\n", "b\n\n", "c\n\n", "d\n"]);
        let o = blocks(&["a1\n\n", "b\n\n", "d\n"]);
        let t = blocks(&["a\n\n", "b\n\n", "d\n"]);
        assert_eq!(clean(run(&b, &o, &t)), "a1\n\nb\n\nd\n");
        // theirs also changes the tail of c, which ours left alone
        let t2 = blocks(&["a\n\n", "c\n\n", "d\n"]);
        let o2 = blocks(&["a\n\n", "c\n"]);
        let b2 = blocks(&["a\n\n", "b\n\n", "c\n"]);
        assert_eq!(clean(run(&b2, &o2, &t2)), "a\n\nc\n\nd\n");
    }

    #[test]
    fn delete_against_edit_conflicts() {
        let b = blocks(&["a\n\n", "b\n\n", "c\n"]);
        let o = blocks(&["a\n\n", "c\n"]);
        let t = blocks(&["a\n\n", "b2\n\n", "c\n"]);
        assert_eq!(
            conflict(run(&b, &o, &t)),
            vec![region("blocks", (1, 2), (1, 1), (1, 2))]
        );
        assert_eq!(
            conflict(run(&b, &t, &o)),
            vec![region("blocks", (1, 2), (1, 2), (1, 1))]
        );
    }

    #[test]
    fn appends_on_both_sides_survive_ours_first() {
        let b = blocks(&["a\n"]);
        let o = blocks(&["a\n\n", "o\n"]);
        let t = blocks(&["a\n\n", "t"]);
        // ours' block ends with one line break and is followed by a block that was not its
        // neighbour in ours, so it gets a second one
        assert_eq!(clean(run(&b, &o, &t)), "a\n\no\n\nt");
        assert_eq!(clean(run(&b, &t, &o)), "a\n\nt\n\no\n");
    }

    #[test]
    fn identical_appends_are_applied_once() {
        let b = blocks(&["a\n\n"]);
        let o = blocks(&["a\n\n", "x\n"]);
        let t = blocks(&["a\n\n", "x\n\n", "y\n"]);
        // not the same hunk: theirs inserts [x, y] where ours inserts [x]
        assert_eq!(clean(run(&b, &o, &t)), "a\n\nx\n\nx\n\ny\n");
        // the same insertion on both sides is applied once; theirs also changes a tail
        let b2 = blocks(&["a\n\n", "m\n"]);
        let o2 = blocks(&["a\n\n", "x\n\n", "m\n"]);
        let t2 = blocks(&["a\n\n", "x\n\n", "m\n\n"]);
        assert_eq!(clean(run(&b2, &o2, &t2)), "a\n\nx\n\nm\n\n");
    }

    #[test]
    fn repeated_identical_paragraph_inserted_amid_twins_conflicts() {
        let b = blocks(&["p\n\n", "p\n\n", "q\n"]);
        let o = blocks(&["p\n\n", "p\n\n", "p\n\n", "q\n"]);
        let t = blocks(&["p\n\n", "p2\n\n", "q\n"]);
        let r = conflict(run(&b, &o, &t));
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].unit, "blocks");
        assert_eq!(r[0].base, (0, 2));
        // the other side editing a block outside the ambiguous stretch is no conflict
        let t2 = blocks(&["p\n\n", "p\n\n", "q2\n"]);
        assert_eq!(clean(run(&b, &o, &t2)), "p\n\np\n\np\n\nq2\n");
    }

    #[test]
    fn tail_only_changes_are_changes() {
        let b = blocks(&["a\n\n", "b\n\n", "c\n"]);
        let o = blocks(&["a\n\n\n", "b\n\n", "c\n"]);
        let t = blocks(&["a\n\n", "b\n\n", "c2\n"]);
        assert_eq!(clean(run(&b, &o, &t)), "a\n\n\nb\n\nc2\n");
        // the same block changed in tail by one side and in text by the other
        let t2 = blocks(&["a2\n\n", "b\n\n", "c\n"]);
        assert_eq!(
            conflict(run(&b, &o, &t2)),
            vec![region("blocks", (0, 1), (0, 1), (0, 1))]
        );
    }

    #[test]
    fn crlf_and_lf_blocks_keep_their_own_bytes() {
        let b = blocks(&["a\n\n", "b\n\n", "c\n"]);
        let o = blocks(&["a\r\n\r\n", "b\n\n", "c\n"]);
        let t = blocks(&["a\n\n", "b2\n\n", "c\n"]);
        assert_eq!(clean(run(&b, &o, &t)), "a\r\n\r\nb2\n\nc\n");
        // a CRLF-only change of a block still corresponds to its base block, so an edit of the
        // neighbour merges, and the CRLF block is a change of ours
        let o2 = blocks(&["a\r\n\r\n", "b\r\n\r\n", "c\r\n"]);
        let t2 = blocks(&["a\n\n", "b\n\n", "c2\n"]);
        assert_eq!(
            conflict(run(&b, &o2, &t2)),
            vec![region("blocks", (2, 3), (2, 3), (2, 3))]
        );
    }

    #[test]
    fn final_newline_follows_the_block_that_owns_it() {
        let b = blocks(&["a\n\n", "b\n"]);
        let o = blocks(&["a\n\n", "b"]);
        let t = blocks(&["a2\n\n", "b\n"]);
        assert_eq!(clean(run(&b, &o, &t)), "a2\n\nb");
        assert_eq!(clean(run(&b, &t, &o)), "a2\n\nb");
    }

    #[test]
    fn anchored_block_edited_by_one_side_pairs_by_id() {
        let b = blocks(&["intro\n\n", "goal ^g1\n\n", "end\n"]);
        let o = blocks(&["intro\n\n", "an entirely new text ^g1\n\n", "end\n"]);
        let t = blocks(&["intro\n\n", "goal ^g1\n\n", "end\n\n", "more\n"]);
        assert_eq!(
            clean(run(&b, &o, &t)),
            "intro\n\nan entirely new text ^g1\n\nend\n\nmore\n"
        );
        // without the id the two blocks are unpaired: delete plus insert, still one conflict
        // against an edit of the same block
        let t2 = blocks(&["intro\n\n", "goal 2 ^g1\n\n", "end\n"]);
        assert_eq!(
            conflict(run(&b, &o, &t2)),
            vec![region("blocks", (1, 2), (1, 2), (1, 2))]
        );
    }

    #[test]
    fn crossing_anchor_pairs_are_dropped() {
        let b = blocks(&["a ^a\n\n", "b ^b\n\n", "c ^c\n\n", "d ^d\n"]);
        let moved = blocks(&["b ^b\n\n", "c ^c\n\n", "d ^d\n\n", "a ^a\n"]);
        let (vb, vm) = (&b, &moved);
        let mut i = Interner::default();
        let (ub, um) = (
            View::new(&vb.version(), &mut i),
            View::new(&vm.version(), &mut i),
        );
        // only `a` crosses the others, so only `a` is dropped
        assert_eq!(
            anchor_pairs(&ub.units, &um.units),
            vec![(1, 0), (2, 1), (3, 2)]
        );
        // a swap crosses symmetrically: both are dropped
        let swap = blocks(&["b ^b\n\n", "a ^a\n\n", "c ^c\n\n", "d ^d\n"]);
        let us = View::new(&swap.version(), &mut i);
        assert_eq!(anchor_pairs(&ub.units, &us.units), vec![(2, 2), (3, 3)]);
        // a duplicated id pairs nothing
        let dup = blocks(&["a ^a\n\n", "a ^a\n\n", "c ^c\n"]);
        let ud = View::new(&dup.version(), &mut i);
        assert_eq!(anchor_pairs(&ub.units, &ud.units), vec![(2, 2)]);
    }

    #[test]
    fn groups_are_one_unit() {
        let b = blocks(&["intro\n\n", "- a\n- b\n\n", "end\n"]);
        let o = blocks(&["intro\n\n", "- a1\n- b\n\n", "end\n"]);
        let t = blocks(&["intro\n\n", "- a\n- b2\n\n", "end\n"]);
        assert_eq!(
            conflict(run(&b, &o, &t)),
            vec![region("blocks", (1, 2), (1, 2), (1, 2))]
        );
    }

    #[test]
    fn move_deleted_by_both_and_reinserted_in_two_places_conflicts() {
        let b = blocks(&["w\n\n", "x\n\n", "m\n\n", "y\n\n", "z\n"]);
        let o = blocks(&["w\n\n", "x\n\n", "y\n\n", "z\n\n", "m\n"]);
        let t = blocks(&["m\n\n", "w\n\n", "x\n\n", "y\n\n", "z\n"]);
        let r = conflict(run(&b, &o, &t));
        assert_eq!(r, vec![region("blocks", (2, 3), (4, 5), (0, 1))]);
    }

    #[test]
    fn fuse_repair_uses_the_blocks_own_line_ending() {
        let b = blocks(&["a\r\n\r\n", "b\r\n"]);
        let o = blocks(&["a\r\n\r\n", "b\r\n\r\n", "o\r\n"]);
        let t = blocks(&["a\r\n\r\n", "b\r\n\r\n", "t"]);
        assert_eq!(clean(run(&b, &o, &t)), "a\r\n\r\nb\r\n\r\no\r\n\r\nt");
    }

    // ---- byte-order mark and frontmatter ----

    #[test]
    fn bom_follows_the_three_way_rule() {
        let b = build(true, None, &["a\n\n", "b\n"]);
        let o = build(false, None, &["a\n\n", "b\n"]);
        let t = build(true, None, &["a\n\n", "b2\n"]);
        assert_eq!(clean(run(&b, &o, &t)), "a\n\nb2\n");
        // both flip the other way round than the base: equal, kept
        let o2 = build(false, None, &["a1\n\n", "b\n"]);
        let t2 = build(false, None, &["a\n\n", "b2\n"]);
        assert_eq!(clean(run(&b, &o2, &t2)), "a1\n\nb2\n");
        // base has no mark; ours adds one; theirs edits
        let b3 = build(false, None, &["a\n"]);
        let o3 = build(true, None, &["a\n"]);
        let t3 = build(false, None, &["a2\n"]);
        assert_eq!(
            clean(run(&b3, &o3, &t3)).as_bytes(),
            "\u{FEFF}a2\n".as_bytes()
        );
    }

    #[test]
    fn frontmatter_keys_merge_one_by_one() {
        let b = build(false, Some("---\ntitle: A\ntags: [x]\n---\n"), &["a\n"]);
        let o = build(false, Some("---\ntitle: B\ntags: [x]\n---\n"), &["a\n"]);
        let t = build(
            false,
            Some("---\ntitle: A\ntags: [x, y]\nstatus: new\n---\n"),
            &["a\n"],
        );
        assert_eq!(
            clean(run(&b, &o, &t)),
            "---\ntitle: B\ntags: [x, y]\nstatus: new\n---\na\n"
        );
    }

    #[test]
    fn frontmatter_same_key_on_both_sides_conflicts_by_key() {
        let b = build(false, Some("---\ntags: [x]\n---\n"), &["a\n"]);
        let o = build(false, Some("---\ntags: [x, y]\n---\n"), &["a\n"]);
        let t = build(false, Some("---\ntags: [x, z]\n---\n"), &["a\n"]);
        let r = conflict(run(&b, &o, &t));
        assert_eq!(
            r,
            vec![region("frontmatter:tags", (4, 14), (4, 17), (4, 17))]
        );
        // a delete against an edit conflicts too
        let o2 = build(false, Some("---\n---\n"), &["a\n"]);
        let r2 = conflict(run(&b, &o2, &t));
        assert_eq!(r2.len(), 1);
        assert_eq!(r2[0].unit, "frontmatter:tags");
    }

    /// The shipped `merge` with the real splitter (`split_frontmatter_keys`), whose spans stop
    /// before each line terminator: keys still merge one by one.
    #[test]
    fn real_splitter_merges_new_keys_added_on_both_sides() {
        let b = build(false, Some("---\ntitle: A\n---\n"), &["a\n"]);
        let o = build(false, Some("---\ntitle: A\nicon: x\n---\n"), &["a\n"]);
        let t = build(false, Some("---\ntitle: A\nstatus: i\n---\n"), &["a\n"]);
        assert_eq!(
            clean(shortcut(&b, &o, &t)),
            "---\ntitle: A\nicon: x\nstatus: i\n---\na\n"
        );
        // a star on one device and an icon on the other, next to an `id:`
        let b = build(false, Some("---\nid: \"p\"\n---\n"), &["a\n"]);
        let o = build(false, Some("---\nid: \"p\"\nicon: x\n---\n"), &["a\n"]);
        let t = build(
            false,
            Some("---\nid: \"p\"\nfavorite: \"i\"\n---\n"),
            &["a\n"],
        );
        assert_eq!(
            clean(shortcut(&b, &o, &t)),
            "---\nid: \"p\"\nicon: x\nfavorite: \"i\"\n---\na\n"
        );
        // an edit on one side and a new key on the other, with CRLF
        let b = build(
            false,
            Some("---\r\ntitle: A\r\ntags: [x]\r\n---\r\n"),
            &["a\r\n"],
        );
        let o = build(
            false,
            Some("---\r\ntitle: B\r\ntags: [x]\r\n---\r\n"),
            &["a\r\n"],
        );
        let t = build(
            false,
            Some("---\r\ntitle: A\r\ntags: [x]\r\nstatus: i\r\n---\r\n"),
            &["a\r\n"],
        );
        assert_eq!(
            clean(shortcut(&b, &o, &t)),
            "---\r\ntitle: B\r\ntags: [x]\r\nstatus: i\r\n---\r\na\r\n"
        );
    }

    #[test]
    fn real_splitter_still_conflicts_on_the_same_key() {
        let b = build(false, Some("---\ntitle: A\ntags: [x]\n---\n"), &["a\n"]);
        let o = build(false, Some("---\ntitle: A\ntags: [x, y]\n---\n"), &["a\n"]);
        let t = build(false, Some("---\ntitle: A\ntags: [x, z]\n---\n"), &["a\n"]);
        let regions = conflict(shortcut(&b, &o, &t));
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].unit, "frontmatter:tags");
        // the same new key with two values
        let b = build(false, Some("---\ntitle: A\n---\n"), &["a\n"]);
        let o = build(
            false,
            Some("---\ntitle: A\nfavorite: \"i\"\n---\n"),
            &["a\n"],
        );
        let t = build(
            false,
            Some("---\ntitle: A\nfavorite: \"j\"\n---\n"),
            &["a\n"],
        );
        let regions = conflict(shortcut(&b, &o, &t));
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].unit, "frontmatter:favorite");
    }

    #[test]
    fn frontmatter_id_never_conflicts() {
        let b = build(false, Some("---\nid: p1\ntitle: A\n---\n"), &["a\n"]);
        let o = build(false, Some("---\nid: p2\ntitle: A\n---\n"), &["a1\n"]);
        let t = build(false, Some("---\nid: p3\ntitle: A\n---\n"), &["a\n"]);
        assert_eq!(clean(run(&b, &o, &t)), "---\nid: p2\ntitle: A\n---\na1\n");
        // ours has none: theirs' is taken
        let o2 = build(false, Some("---\ntitle: A\n---\n"), &["a1\n"]);
        assert_eq!(clean(run(&b, &o2, &t)), "---\ntitle: A\nid: p3\n---\na1\n");
    }

    #[test]
    fn frontmatter_that_cannot_be_split_is_one_unit() {
        // a flow-style mapping is a layout the splitter declines (`split_frontmatter_keys`)
        let b = build(false, Some("---\n{title: A}\n---\n"), &["a\n\n", "b\n"]);
        let o = build(false, Some("---\n{title: B}\n---\n"), &["a\n\n", "b\n"]);
        let t = build(
            false,
            Some("---\n{title: A, tags: x}\n---\n"),
            &["a2\n\n", "b\n"],
        );
        let r = merge(&b.version(), &o.version(), &t.version());
        assert_eq!(
            conflict(r),
            vec![region("frontmatter", (0, 19), (0, 19), (0, 28))]
        );
        // changed by one side only: that side's block is taken whole
        let o2 = build(false, Some("---\n{title: A}\n---\n"), &["a\n\n", "b1\n"]);
        let r2 = merge(&b.version(), &o2.version(), &t.version());
        assert_eq!(clean(r2), "---\n{title: A, tags: x}\n---\na2\n\nb1\n");
    }

    // ---- alignment ----

    /// Every maximum common subsequence of `a` and `b` as a set of pairs.
    fn all_max_matchings(a: &[u32], b: &[u32]) -> Vec<Vec<Pair>> {
        fn go(
            a: &[u32],
            b: &[u32],
            i: usize,
            j: usize,
            cur: &mut Vec<Pair>,
            out: &mut Vec<Vec<Pair>>,
        ) {
            out.push(cur.clone());
            for ii in i..a.len() {
                for jj in j..b.len() {
                    if a[ii] == b[jj] {
                        cur.push((ii, jj));
                        go(a, b, ii + 1, jj + 1, cur, out);
                        cur.pop();
                    }
                }
            }
        }
        let mut all = Vec::new();
        go(a, b, 0, 0, &mut Vec::new(), &mut all);
        let max = all.iter().map(Vec::len).max().unwrap_or(0);
        all.retain(|m| m.len() == max);
        all.sort();
        all.dedup();
        all
    }

    fn sequences(len: usize, alphabet: u32) -> Vec<Vec<u32>> {
        let mut all = vec![Vec::new()];
        for _ in 0..len {
            all = all
                .into_iter()
                .flat_map(|s| {
                    (0..alphabet).map(move |c| {
                        let mut t = s.clone();
                        t.push(c);
                        t
                    })
                })
                .collect();
        }
        all
    }

    #[test]
    fn extremes_agree_exactly_when_the_alignment_is_unique() {
        for la in 0..=5 {
            for lb in 0..=5 {
                for a in sequences(la, 3) {
                    for b in sequences(lb, 3) {
                        let all = all_max_matchings(&a, &b);
                        let e = lcs_extremes(&a, &b, usize::MAX);
                        assert!(e.undecided.is_none());
                        assert!(
                            all.contains(&e.left),
                            "left is a longest subsequence {a:?} {b:?}"
                        );
                        assert!(all.contains(&e.right), "right is one {a:?} {b:?}");
                        assert_eq!(
                            e.left == e.right,
                            all.len() == 1,
                            "uniqueness {a:?} {b:?}: {all:?} vs {:?} {:?}",
                            e.left,
                            e.right
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn ambiguous_stretch_covers_the_twins() {
        let mut i = Interner::default();
        let b = blocks(&["p\n\n", "p\n\n", "q\n"]);
        let s = blocks(&["p\n\n", "p\n\n", "p\n\n", "q\n"]);
        let (ub, us) = (
            View::new(&b.version(), &mut i),
            View::new(&s.version(), &mut i),
        );
        let aln = align(&ub.units, &us.units, usize::MAX);
        assert_eq!(aln.pairs, vec![(2, 3)]);
        assert_eq!(
            aln.stretches,
            vec![Stretch {
                a: 0,
                b: 2,
                c: 0,
                d: 3
            }]
        );
    }

    #[test]
    fn oversized_matrix_becomes_one_stretch() {
        let mut i = Interner::default();
        let b = blocks(&["a\n\n", "b\n\n", "c\n\n", "d\n"]);
        let s = blocks(&["d\n\n", "c\n\n", "b\n\n", "a\n"]);
        let (ub, us) = (
            View::new(&b.version(), &mut i),
            View::new(&s.version(), &mut i),
        );
        let aln = align(&ub.units, &us.units, 1);
        assert!(aln.pairs.is_empty());
        assert_eq!(
            aln.stretches,
            vec![Stretch {
                a: 0,
                b: 4,
                c: 0,
                d: 4
            }]
        );
    }

    // ---- properties over generated block lists ----

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    #[derive(Clone)]
    struct Doc {
        bom: bool,
        fm: Option<&'static str>,
        /// Span texts including their tails.
        blocks: Vec<String>,
    }

    const TAILS: [&str; 4] = ["\n\n", "\r\n\r\n", "\n\n", "\n"];
    const LAST_TAILS: [&str; 4] = ["", "\n", "\r\n", "\n\n"];
    const WORDS: [&str; 5] = ["a", "b", "c", "d", "a\r\nx"];

    fn fresh_block(rng: &mut Rng, serial: &mut usize) -> String {
        let body = if rng.below(4) == 0 {
            *serial += 1;
            format!("n{serial} ^id{serial}")
        } else {
            WORDS[rng.below(WORDS.len())].to_owned()
        };
        format!("{body}{}", TAILS[rng.below(TAILS.len())])
    }

    fn fix_last(doc: &mut Doc, rng: &mut Rng) {
        if let Some(last) = doc.blocks.last_mut() {
            let trimmed = last.trim_end_matches(['\r', '\n']).to_owned();
            *last = format!("{trimmed}{}", LAST_TAILS[rng.below(LAST_TAILS.len())]);
        }
    }

    fn generate(rng: &mut Rng, serial: &mut usize) -> Doc {
        let mut doc = Doc {
            bom: rng.below(4) == 0,
            fm: [None, Some("---\na: 1\n---\n"), Some("---\n---\n")][rng.below(3)],
            blocks: (0..rng.below(8))
                .map(|_| fresh_block(rng, serial))
                .collect(),
        };
        fix_last(&mut doc, rng);
        doc
    }

    fn mutate(rng: &mut Rng, base: &Doc, serial: &mut usize) -> Doc {
        let mut d = base.clone();
        for _ in 0..rng.below(4) {
            let n = d.blocks.len();
            match rng.below(6) {
                0 if n > 0 => {
                    d.blocks.remove(rng.below(n));
                }
                1 => {
                    let at = rng.below(n + 1);
                    d.blocks.insert(at, fresh_block(rng, serial));
                }
                2 if n > 0 => {
                    let at = rng.below(n);
                    d.blocks[at] = fresh_block(rng, serial);
                }
                3 if n > 0 => {
                    let at = rng.below(n);
                    let body = d.blocks[at].trim_end_matches(['\r', '\n']).to_owned();
                    d.blocks[at] = format!("{body}{}", TAILS[rng.below(TAILS.len())]);
                }
                4 if n > 1 => {
                    let (x, y) = (rng.below(n), rng.below(n));
                    d.blocks.swap(x, y);
                }
                5 => d.bom = !d.bom,
                _ => {}
            }
        }
        fix_last(&mut d, rng);
        d
    }

    fn render(d: &Doc) -> Built {
        let refs: Vec<&str> = d.blocks.iter().map(String::as_str).collect();
        build(d.bom, d.fm, &refs)
    }

    fn general(b: &Built, o: &Built, t: &Built) -> MergeResult {
        merge_impl(
            &b.version(),
            &o.version(),
            &t.version(),
            &split_frontmatter_keys,
            false,
        )
    }

    fn shortcut(b: &Built, o: &Built, t: &Built) -> MergeResult {
        merge(&b.version(), &o.version(), &t.version())
    }

    fn bytes_of(r: &MergeResult) -> Option<&[u8]> {
        match r {
            MergeResult::Clean { bytes } => Some(bytes),
            MergeResult::Conflict { .. } => None,
        }
    }

    /// `merge(b, x, x) = x`, `merge(b, b, x) = x`, `merge(b, x, b) = x`, byte for byte, with and
    /// without the shortcuts (the general path has to satisfy them on its own).
    #[test]
    fn the_three_byte_laws_hold() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let mut serial = 0;
        for round in 0..4000 {
            let base = generate(&mut rng, &mut serial);
            let x = mutate(&mut rng, &base, &mut serial);
            let (b, x) = (render(&base), render(&x));
            for (name, f) in [
                (
                    "shortcut",
                    shortcut as fn(&Built, &Built, &Built) -> MergeResult,
                ),
                ("general", general),
            ] {
                assert_eq!(
                    bytes_of(&f(&b, &x, &x)),
                    Some(&x.bytes[..]),
                    "{name} (b,x,x) round {round}"
                );
                assert_eq!(
                    bytes_of(&f(&b, &b, &x)),
                    Some(&x.bytes[..]),
                    "{name} (b,b,x) round {round}"
                );
                assert_eq!(
                    bytes_of(&f(&b, &x, &b)),
                    Some(&x.bytes[..]),
                    "{name} (b,x,b) round {round}"
                );
            }
        }
    }

    fn insertion_positions(b: &Built, s: &Built) -> Vec<usize> {
        let mut i = Interner::default();
        let (vb, vs) = (
            View::new(&b.version(), &mut i),
            View::new(&s.version(), &mut i),
        );
        let aln = align(&vb.units, &vs.units, MAX_LCS_CELLS);
        build_hunks(&vb, &vs, &aln)
            .iter()
            .filter(|h| h.is_insertion())
            .map(|h| h.a)
            .collect()
    }

    /// Swapping ours and theirs gives the same bytes when no two insertions share a position; a
    /// conflict always has a region; a clean result keeps every block either side inserted or
    /// replaced.
    #[test]
    fn swap_symmetry_conflict_regions_and_no_dropped_blocks() {
        let mut rng = Rng(0xD1B5_4A32_D192_ED03);
        let mut serial = 0;
        let (mut cleans, mut conflicts) = (0, 0);
        for round in 0..4000 {
            let base = generate(&mut rng, &mut serial);
            let (ours, theirs) = (
                mutate(&mut rng, &base, &mut serial),
                mutate(&mut rng, &base, &mut serial),
            );
            let (b, o, t) = (render(&base), render(&ours), render(&theirs));
            let forward = general(&b, &o, &t);
            let backward = general(&b, &t, &o);
            match &forward {
                MergeResult::Conflict { regions } => {
                    conflicts += 1;
                    assert!(!regions.is_empty(), "round {round}");
                }
                MergeResult::Clean { bytes } => {
                    cleans += 1;
                    let text = String::from_utf8_lossy(bytes);
                    for (side, other_blocks) in [(&ours, &theirs.blocks), (&theirs, &ours.blocks)] {
                        for blk in &side.blocks {
                            let body = blk.trim_end_matches(['\r', '\n']);
                            // a block that is not in the base (by content) was inserted or
                            // replaced by that side and must survive
                            let in_base = base
                                .blocks
                                .iter()
                                .any(|x| x.trim_end_matches(['\r', '\n']) == body);
                            let _ = other_blocks;
                            if !in_base {
                                assert!(
                                    text.contains(body),
                                    "round {round}: lost {body:?} in {text:?}"
                                );
                            }
                        }
                    }
                }
            }
            let shared = insertion_positions(&b, &o)
                .iter()
                .any(|p| insertion_positions(&b, &t).contains(p));
            if !shared {
                let key = |r: &Region| (r.unit.clone(), r.base, r.ours, r.theirs);
                let canonical = |r: MergeResult, swap: bool| match r {
                    MergeResult::Conflict { regions } => {
                        let mut v: Vec<Region> = regions
                            .into_iter()
                            .map(|r| {
                                if swap {
                                    Region {
                                        ours: r.theirs,
                                        theirs: r.ours,
                                        ..r
                                    }
                                } else {
                                    r
                                }
                            })
                            .collect();
                        v.sort_by_key(key);
                        MergeResult::Conflict { regions: v }
                    }
                    clean @ MergeResult::Clean { .. } => clean,
                };
                assert_eq!(
                    canonical(forward.clone(), false),
                    canonical(backward, true),
                    "round {round}"
                );
            }
        }
        assert!(
            cleans > 200 && conflicts > 200,
            "{cleans} clean, {conflicts} conflict"
        );
    }
}
