//! Page ids: validation (ID-1), generation (ID-2) and the keeper rule for duplicates (DUP step 2).
//! IDs live with pages. The caller provides random bytes for ID generation.

use crate::model::PageId;

/// `MAX_ID_LEN` of ID-1.
pub const MAX_ID_LEN: usize = 64;
/// Bytes of randomness in a generated id (ID-2).
pub const ID_BYTES: usize = 12;
/// Characters of a generated id (ID-2): `ID_BYTES` in base64url without padding.
pub const GENERATED_ID_LEN: usize = ID_BYTES / 3 * 4;

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// ID-1 allows 1–64 case-sensitive ASCII letters, digits, `_` or `-`.
pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_LEN
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

/// ID-2: the base64url encoding (RFC 4648 section 5, no padding) of 12 random bytes. Always
/// `GENERATED_ID_LEN` characters, always valid under ID-1.
pub fn encode_id(bytes: &[u8; ID_BYTES]) -> PageId {
    let mut id = String::with_capacity(GENERATED_ID_LEN);
    for group in bytes.as_chunks::<3>().0 {
        let n = u32::from(group[0]) << 16 | u32::from(group[1]) << 8 | u32::from(group[2]);
        for shift in [18, 12, 6, 0] {
            id.push(ALPHABET[(n >> shift & 63) as usize] as char);
        }
    }
    id
}

/// ID-2: a new id from `fill`, which writes `ID_BYTES` bytes of randomness (the operating
/// system's CSPRNG in the app, a counter in tests).
pub fn generate_id(fill: &mut dyn FnMut(&mut [u8; ID_BYTES])) -> PageId {
    let mut bytes = [0u8; ID_BYTES];
    fill(&mut bytes);
    encode_id(&bytes)
}

/// ID-2, last sentence: asks `next` for ids until one is not `taken`. `next` must eventually give
/// an id that is not taken; 96 random bits do.
pub fn unused_id(next: &mut dyn FnMut() -> PageId, taken: &dyn Fn(&str) -> bool) -> PageId {
    loop {
        let id = next();
        if !taken(&id) {
            return id;
        }
    }
}

/// One page file that claims an id (DUP step 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Claimant<'a> {
    pub path: &'a str,
    pub mtime_ms: i64,
}

/// DUP step 2: which of the `claimants` of one id keeps it. `indexed` says whether the index
/// records the id at that claimant's path in state `file`. If any claimant is indexed, the keeper
/// is among those; otherwise among all. The keeper is the one with the earliest modification
/// time, and on equal times the one whose path is first in byte order. Returns an index into
/// `claimants`, which must not be empty.
pub fn choose_keeper(claimants: &[Claimant<'_>], indexed: &dyn Fn(&Claimant<'_>) -> bool) -> usize {
    let any_indexed = claimants.iter().any(indexed);
    claimants
        .iter()
        .enumerate()
        .filter(|(_, c)| !any_indexed || indexed(c))
        .min_by(|(_, a), (_, b)| {
            a.mtime_ms
                .cmp(&b.mtime_ms)
                .then_with(|| a.path.as_bytes().cmp(b.path.as_bytes()))
        })
        .map(|(i, _)| i)
        .expect("choose_keeper needs at least one claimant")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_1_alphabet_and_length() {
        for good in [
            "a",
            "A-z_9",
            "Qk3_x9Lm-0aBcD2e",
            &"x".repeat(64),
            "12345678",
        ] {
            assert!(is_valid_id(good), "{good}");
        }
        for bad in ["", &"x".repeat(65), "has space", "a.b", "é", "a/b", "a\n"] {
            assert!(!is_valid_id(bad), "{bad:?}");
        }
    }

    #[test]
    fn id_2_is_base64url_without_padding() {
        // RFC 4648 section 10 vectors, widened to 12 bytes
        assert_eq!(encode_id(&[0; 12]), "AAAAAAAAAAAAAAAA");
        assert_eq!(encode_id(&[0xFF; 12]), "________________");
        assert_eq!(
            encode_id(b"Many hands mak"[..12].try_into().unwrap()),
            "TWFueSBoYW5kcyBt"
        );
        // '+' and '/' of the standard alphabet are '-' and '_'
        let mut bytes = [0u8; 12];
        bytes[..6].copy_from_slice(&[0xFB, 0xEF, 0xBE, 0xFF, 0xFF, 0xFF]);
        assert_eq!(encode_id(&bytes), "----____AAAAAAAA");
    }

    #[test]
    fn id_2_generated_ids_are_16_valid_characters() {
        let mut n = 0u8;
        let mut fill = |bytes: &mut [u8; ID_BYTES]| {
            for b in bytes.iter_mut() {
                n = n.wrapping_mul(31).wrapping_add(7);
                *b = n;
            }
        };
        let (a, b) = (generate_id(&mut fill), generate_id(&mut fill));
        assert_ne!(a, b);
        for id in [a, b] {
            assert_eq!(id.len(), GENERATED_ID_LEN);
            assert!(is_valid_id(&id));
        }
    }

    #[test]
    fn id_2_regenerates_a_taken_id() {
        let mut calls = ["dup", "dup", "fresh"].into_iter();
        let id = unused_id(&mut || calls.next().unwrap().to_string(), &|id| id == "dup");
        assert_eq!(id, "fresh");
    }

    fn claimant(path: &str, mtime_ms: i64) -> Claimant<'_> {
        Claimant { path, mtime_ms }
    }

    #[test]
    fn dup_keeper_is_the_indexed_path_whatever_the_times() {
        let claimants = [claimant("A.md", 2000), claimant("A copy.md", 1000)];
        assert_eq!(choose_keeper(&claimants, &|c| c.path == "A.md"), 0);
        assert_eq!(choose_keeper(&claimants, &|c| c.path == "A copy.md"), 1);
    }

    #[test]
    fn dup_keeper_without_an_indexed_path_is_the_earliest_then_first_in_bytes() {
        let older = [claimant("A.md", 1000), claimant("A copy.md", 2000)];
        assert_eq!(choose_keeper(&older, &|_| false), 0);
        // equal times: 0x20 is below 0x2E, so `A copy.md` is first in byte order and keeps the id
        let equal = [claimant("A.md", 1000), claimant("A copy.md", 1000)];
        assert_eq!(choose_keeper(&equal, &|_| false), 1);
    }

    #[test]
    fn dup_keeper_among_several_indexed_uses_the_time_rule() {
        let claimants = [
            claimant("c.md", 5),
            claimant("b.md", 9),
            claimant("a.md", 7),
        ];
        assert_eq!(choose_keeper(&claimants, &|c| c.path != "c.md"), 2);
    }
}
