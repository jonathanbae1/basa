//! Title-only matching includes token-boundary fuzzy search and Korean initial consonants
//! (AGENT-API §4.3). Both rules take already-folded text and query terms.
//!
//! * **Initial consonants.** A term made only of Hangul compatibility consonants (U+3131..=U+314E) matches
//!   when those consonants are, in order, the initial consonants (choseong) of consecutive Hangul syllables
//!   of the title: `ㅎㄷ` matches `현대자동차`; `ㄷㅎ` does not; `ㅎㅈ` does not (the syllables must be
//!   adjacent). A consonant that is a cluster (`ㄳ`, `ㄵ`, `ㄶ`, `ㄺ`..`ㅀ`, `ㅄ`) is never an initial, so a term that
//!   holds one matches no title. The fold decomposes syllables into conjoining jamo, so the term is mapped to
//!   the choseong block (U+1100..) and compared with the syllables' leading jamo, never with their finals.
//! * **Word-boundary fuzzy.** The term's characters, in order, are cut into chunks; every chunk is a run of
//!   consecutive title characters that begins at a word start, and the chunks follow each other in the title
//!   without overlapping. `jobapp` and `ja` match `job applications`, `25job` matches `25h2 job apps`; `jbs`
//!   does not match `job applications` (`b` is inside a word), nor does `obapp`. A word start is the first
//!   character of the title, a letter or digit after a character of another kind (space, punctuation, a digit
//!   after a letter, a letter after a digit, a letter after Hangul or CJK), every Han or kana character, and
//!   the first jamo of every Hangul syllable. In Hangul a chunk is measured in jamo, so `하자` matches `한자`
//!   (`하` is the start of `한`, `자` starts the next syllable). A term holding whitespace (a quoted phrase)
//!   is exact and never fuzzy. A punctuation character in a term can only continue a chunk, because it is not
//!   a word start.

/// True when `term` matches `title` (both folded) by initial consonants or by word-boundary fuzzy matching.
/// A substring match is the caller's business and takes precedence.
pub(crate) fn matches_title(title: &str, term: &str) -> bool {
    if term.is_empty() || term.contains(char::is_whitespace) {
        return false;
    }
    if term.chars().all(is_compat_consonant) {
        return initials_match(title, term);
    }
    boundary_match(title, term)
}

fn is_compat_consonant(c: char) -> bool {
    ('\u{3131}'..='\u{314E}').contains(&c)
}

/// Choseong (U+1100..=U+1112) for each compatibility consonant U+3131..=U+314E, indexed by the offset from
/// U+3131; 0 for the consonant clusters, which are never an initial.
const CHOSEONG: [u32; 30] = [
    0x1100, 0x1101, 0, 0x1102, 0, 0, 0x1103, 0x1104, 0x1105, 0, 0, 0, 0, 0, 0, 0, 0x1106, 0x1107,
    0x1108, 0, 0x1109, 0x110A, 0x110B, 0x110C, 0x110D, 0x110E, 0x110F, 0x1110, 0x1111, 0x1112,
];

fn choseong(c: char) -> Option<char> {
    match CHOSEONG[(c as u32 - 0x3131) as usize] {
        0 => None,
        jamo => char::from_u32(jamo),
    }
}

fn initials_match(title: &str, term: &str) -> bool {
    let Some(wanted) = term.chars().map(choseong).collect::<Option<String>>() else {
        return false;
    };
    // The title's initials, a NUL between runs of syllables that are not adjacent.
    let mut initials = String::new();
    for c in title.chars() {
        match kind(c) {
            Kind::HangulLead if !is_compat_jamo(c) => initials.push(c),
            Kind::HangulTail => {}
            _ => {
                if !initials.ends_with('\0') {
                    initials.push('\0');
                }
            }
        }
    }
    initials.contains(&wanted)
}

fn is_compat_jamo(c: char) -> bool {
    ('\u{3130}'..='\u{318F}').contains(&c) || ('\u{FFA0}'..='\u{FFDC}').contains(&c)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Whitespace, punctuation and anything else that is not part of a word.
    Sep,
    Digit,
    Letter,
    /// Han and kana: every character is a word of its own.
    Cjk,
    /// The first jamo of a Hangul syllable, or a lone compatibility jamo.
    HangulLead,
    /// A vowel or final jamo: it continues the syllable that began before it.
    HangulTail,
}

fn kind(c: char) -> Kind {
    match c {
        '\u{1100}'..='\u{115F}' | '\u{A960}'..='\u{A97C}' => Kind::HangulLead,
        '\u{1160}'..='\u{11FF}' | '\u{D7B0}'..='\u{D7FF}' => Kind::HangulTail,
        '\u{3130}'..='\u{318F}' | '\u{FFA0}'..='\u{FFDC}' => Kind::HangulLead,
        '\u{3040}'..='\u{30FF}'
        | '\u{31F0}'..='\u{31FF}'
        | '\u{3400}'..='\u{4DBF}'
        | '\u{4E00}'..='\u{9FFF}'
        | '\u{F900}'..='\u{FAFF}'
        | '\u{20000}'..='\u{2FFFF}' => Kind::Cjk,
        c if c.is_numeric() => Kind::Digit,
        c if c.is_alphabetic() => Kind::Letter,
        _ => Kind::Sep,
    }
}

fn is_word_start(prev: Option<Kind>, cur: Kind) -> bool {
    match cur {
        Kind::HangulTail => false,
        Kind::Cjk | Kind::HangulLead => true,
        Kind::Sep => prev.is_none(),
        Kind::Digit | Kind::Letter => prev != Some(cur),
    }
}

fn boundary_match(title: &str, term: &str) -> bool {
    let title: Vec<char> = title.chars().collect();
    let term: Vec<char> = term.chars().collect();
    let mut starts = Vec::with_capacity(title.len());
    let mut prev = None;
    for &c in &title {
        let cur = kind(c);
        starts.push(is_word_start(prev, cur));
        prev = Some(cur);
    }
    // best[i]: the lowest title index where the chunk after term[..i] may begin; lower is never worse.
    let mut best = vec![usize::MAX; term.len() + 1];
    best[0] = 0;
    for i in 0..term.len() {
        if best[i] == usize::MAX {
            continue;
        }
        for p in best[i]..title.len() {
            if !starts[p] || title[p] != term[i] {
                continue;
            }
            let mut len = 0;
            while i + len < term.len() && p + len < title.len() && title[p + len] == term[i + len] {
                len += 1;
                best[i + len] = best[i + len].min(p + len);
            }
        }
    }
    best[term.len()] != usize::MAX
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::fold_text;
    fn hit(title: &str, term: &str) -> bool {
        matches_title(&fold_text(title), &fold_text(term))
    }
    #[test]
    fn initial_consonants_match_adjacent_syllable_initials() {
        assert!(hit("현대자동차", "ㅎㄷ"));
        assert!(hit("현대자동차", "ㅎㄷㅈ"));
        assert!(hit("현대자동차", "ㅈㄷㅊ"));
        assert!(hit("24.4月 현대자동차 경력직", "ㅎㄷ"));
        assert!(hit("24.4月 현대자동차 경력직", "ㄱㄹㅈ"));
        assert!(hit("Notes 한글", "ㅎㄱ"));
        assert!(hit("까치", "ㄲㅊ"));
    }
    #[test]
    fn initial_consonants_reject_order_gaps_finals_and_clusters() {
        assert!(!hit("현대자동차", "ㄷㅎ"));
        assert!(!hit("현대자동차", "ㅎㅈ"), "syllables must be adjacent");
        assert!(!hit("현대자동차", "ㅎㄷㅈㄷㅊㅇ"));
        // 현 ends in ㄴ and 대 ends in nothing: finals are not initials
        assert!(!hit("현대", "ㄴ"));
        assert!(!hit("값", "ㅄ"), "a cluster is never an initial");
        assert!(!hit("앉다", "ㄵㄷ"));
        // a space, a digit or Latin text breaks the run of syllables
        assert!(!hit("현대 자동차", "ㅎㄷㅈ"));
        assert!(!hit("현a대", "ㅎㄷ"));
        assert!(!hit("Job Applications", "ㅎ"));
    }
    #[test]
    fn a_mixed_term_is_not_an_initial_consonant_term() {
        assert!(!hit("현대자동차", "ㅎ대"));
        assert!(
            hit("현대자동차", "현자"),
            "Hangul syllables are word-boundary fuzzy"
        );
    }
    #[test]
    fn word_boundary_chunks_match_at_word_starts() {
        assert!(hit("Job Applications", "jobapp"));
        assert!(hit("Job Applications", "ja"));
        assert!(hit("Job Applications", "joba"));
        assert!(hit("25H2 Job Apps", "25job"));
        assert!(hit("25H2 Job Apps", "25h2jobapps"));
        assert!(
            hit("25H2 Job Apps", "2jo"),
            "the 2 after h starts a word, jo is the next"
        );
        assert!(
            hit("25H2 Job Apps", "25hjob"),
            "h after a digit starts a word, but chunk 25h is one run"
        );
        assert!(hit("Résumé of Zoë", "rez"));
        assert!(hit("2025-job_apps", "20jobapps"));
    }
    #[test]
    fn word_boundary_rejects_scattered_subsequences() {
        assert!(!hit("Job Applications", "jbs"), "b is inside Job");
        assert!(!hit("Job Applications", "obapp"), "o is inside Job");
        assert!(!hit("Job Applications", "jpp"), "p is inside Applications");
        assert!(!hit("Job Applications", "japs"), "chunk app cannot skip l");
        assert!(
            !hit("Job Applications", "appjob"),
            "chunks keep the title's order"
        );
        assert!(
            !hit("Job Applications", "jj"),
            "chunks do not overlap or repeat"
        );
        assert!(!hit("Job Applications", "xyz"));
        assert!(!hit("25H2 Job Apps", "5job"), "5 is inside 25");
    }
    #[test]
    fn hangul_syllables_are_word_starts() {
        assert!(hit("현대자동차", "현차"));
        assert!(
            hit("한자", "하자"),
            "ha is a prefix of the first syllable, ja starts the next"
        );
        assert!(!hit("현대자동차", "대현"));
        assert!(hit("24.4月 경력직", "4月경"));
    }
    #[test]
    fn a_phrase_with_whitespace_is_never_fuzzy() {
        assert!(!hit("Job Applications", "job app"));
        assert!(!hit("", "a"));
    }
    #[test]
    fn a_chunk_can_start_after_the_previous_one_ends_exactly() {
        // the second chunk must start at a word start at or after the end of the first
        assert!(hit("aa bb", "aabb"));
        assert!(!hit("aab b", "abb"), "only the last b is a word start");
    }
}
