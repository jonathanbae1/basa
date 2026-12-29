//! The normalizer of relevance search, one for indexing and for querying.
//!
//! Text is decomposed, Latin combining marks are dropped, the rest is lower-cased and composed again, so that
//! composed and decomposed Hangul and accented letters compare equal. Words are the runs between whitespace, so a
//! word that holds a query term is exactly a place where the raw text holds it, with its punctuation kept. Each word
//! is normalized on its own and keeps where it starts in the original, which is all a citation needs.

use unicode_normalization::UnicodeNormalization;

pub(super) fn normalize(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.nfd()
        .filter(|c| !('\u{0300}'..='\u{036F}').contains(c))
        .flat_map(char::to_lowercase)
        .nfc()
        .collect()
}

/// The words of `text`, normalized, each with the byte of `text` where it starts.
pub(super) fn words(text: &str) -> impl Iterator<Item = (usize, String)> + '_ {
    text.split_whitespace().filter_map(|word| {
        let start = word.as_ptr() as usize - text.as_ptr() as usize;
        let normalized = normalize(word);
        (!normalized.is_empty()).then_some((start, normalized))
    })
}

/// The normalized words of `text` with one space between, which is what a quoted phrase is looked for in.
pub(super) fn phrase_text(text: &str) -> String {
    let mut joined = String::with_capacity(text.len());
    for (_, word) in words(text) {
        if !joined.is_empty() {
            joined.push(' ');
        }
        joined.push_str(&word);
    }
    joined
}

/// Hangul, kana and Han: scripts where a word carries particles and compounds, so a long term is also looked for by
/// its pairs of neighbouring characters.
fn is_cjk(c: char) -> bool {
    matches!(
        c,
        '\u{1100}'..='\u{11FF}'
            | '\u{3040}'..='\u{30FF}'
            | '\u{3130}'..='\u{318F}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{20000}'..='\u{2FA1F}'
    )
}

/// The distinct overlapping pairs of CJK characters of a normalized term of three characters or more. A shorter term
/// is found as it stands, a single character included.
pub(super) fn cjk_pairs(term: &str) -> Vec<&str> {
    let mut pairs = Vec::new();
    if term.chars().nth(2).is_none() {
        return pairs;
    }
    let mut previous: Option<(usize, char)> = None;
    for (at, c) in term.char_indices() {
        if let Some((start, first)) = previous
            && is_cjk(first)
            && is_cjk(c)
        {
            let pair = &term[start..at + c.len_utf8()];
            if !pairs.contains(&pair) {
                pairs.push(pair);
            }
        }
        previous = Some((at, c));
    }
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composed_and_decomposed_text_is_one_and_words_keep_their_place() {
        let decomposed: String = "예산은 Café".nfd().collect();
        assert_eq!(phrase_text(&decomposed), "예산은 cafe");
        assert_eq!(phrase_text("예산은 Café"), "예산은 cafe");

        let found: Vec<_> = words(&decomposed).collect();
        assert_eq!(&decomposed[found[1].0..], "Cafe\u{301}");
        assert_eq!(cjk_pairs("예산회의"), ["예산", "산회", "회의"]);
        assert!(cjk_pairs("예산").is_empty() && cjk_pairs("v0.3.2").is_empty());
    }
}
