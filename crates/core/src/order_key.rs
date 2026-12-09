//! Fractional sibling-order keys and provisional mapping of imported numeric order (FORMAT KEY and IMP).

use std::cmp::Ordering;

pub const MAX_KEY_LEN: usize = 24;
const ALPHABET: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

pub fn is_valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_KEY_LEN
        && !key.ends_with('0')
        && key
            .bytes()
            .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
}

fn digit(c: u8) -> u8 {
    if c <= b'9' { c - b'0' } else { c - b'a' + 10 }
}

/// KEY-3: bytewise ordering, independent of locale.
pub fn compare(a: &str, b: &str) -> Ordering {
    a.as_bytes().cmp(b.as_bytes())
}

/// KEY-4: return None for unordered bounds or when the key space is exhausted.
pub fn between(a: Option<&str>, b: Option<&str>) -> Option<String> {
    if a.is_some_and(|s| !is_valid_key(s)) || b.is_some_and(|s| !is_valid_key(s)) {
        return None;
    }
    if let (Some(a), Some(b)) = (a, b)
        && a >= b
    {
        return None;
    }
    let mut out = Vec::with_capacity(MAX_KEY_LEN + 1);
    match (a, b) {
        (None, None) => out.push(18),
        (Some(a), None) => {
            let mut advanced = false;
            for d in a.bytes().map(digit) {
                if d < 35 {
                    out.push(d + 1);
                    advanced = true;
                    break;
                }
                out.push(35);
            }
            if !advanced {
                out.push(1);
            }
        }
        (None, Some(b)) => {
            let bytes = b.as_bytes();
            for (i, c) in bytes.iter().enumerate() {
                let d = digit(*c);
                if d >= 2 {
                    out.push(d - 1);
                    break;
                }
                if d == 1 {
                    if i + 1 < bytes.len() {
                        out.push(1);
                    } else {
                        out.extend_from_slice(&[0, 35]);
                    }
                    break;
                }
                out.push(0);
            }
        }
        (Some(a), Some(b)) => {
            let a = a.as_bytes();
            let b = b.as_bytes();
            let mut i = 0;
            while i < b.len() && a.get(i).map_or(0, |c| digit(*c)) == digit(b[i]) {
                out.push(digit(b[i]));
                i += 1;
            }
            let da = a.get(i).map_or(0, |c| digit(*c));
            let db = digit(b[i]);
            if db - da > 1 {
                out.push(u8::midpoint(da, db));
            } else if i + 1 < b.len() {
                out.push(db);
            } else {
                out.push(da);
                i += 1;
                loop {
                    let da = a.get(i).map_or(0, |c| digit(*c));
                    if 36 - da > 1 {
                        out.push(u8::midpoint(da, 36));
                        break;
                    }
                    out.push(da);
                    i += 1;
                }
            }
        }
    }
    if out.len() > MAX_KEY_LEN {
        return None;
    }
    Some(
        out.into_iter()
            .map(|d| ALPHABET[d as usize] as char)
            .collect(),
    )
}

/// KEY-5: evenly spaced, canonical base-36 fractions.
pub fn spread(n: usize) -> Vec<String> {
    if n == 0 {
        return Vec::new();
    }
    let count = n as u128 + 1;
    let mut power = 36u128;
    let mut len = 1;
    while power < 36 * count {
        power *= 36;
        len += 1;
    }
    let step = power / count;
    (1..=n)
        .map(|i| {
            let mut value = i as u128 * step;
            let mut digits = vec![b'0'; len];
            for digit in digits.iter_mut().rev() {
                *digit = ALPHABET[(value % 36) as usize];
                value /= 36;
            }
            while digits.last() == Some(&b'0') {
                digits.pop();
            }
            String::from_utf8(digits).expect("base-36 is ASCII")
        })
        .collect()
}

/// KEY-6: key characters need no YAML escaping.
pub fn yaml_order(key: &str) -> Option<String> {
    is_valid_key(key).then(|| format!("order: \"{key}\""))
}

/// One sibling for IMP-3; daily dates use ISO YYYY-MM-DD and only apply in journals.
#[derive(Debug, Clone, Copy)]
pub struct ImportSibling<'a> {
    pub order: Option<f64>,
    pub file_key: Option<&'a str>,
    pub title: &'a str,
    pub path: &'a str,
    pub journal_date: Option<&'a str>,
}

fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let (mut a, mut b) = (a.as_str(), b.as_str());
    while !a.is_empty() && !b.is_empty() {
        let ad = a.as_bytes()[0].is_ascii_digit();
        let bd = b.as_bytes()[0].is_ascii_digit();
        let ae = a
            .char_indices()
            .find(|(_, c)| c.is_ascii_digit() != ad)
            .map_or(a.len(), |(i, _)| i);
        let be = b
            .char_indices()
            .find(|(_, c)| c.is_ascii_digit() != bd)
            .map_or(b.len(), |(i, _)| i);
        let (ar, br) = (&a[..ae], &b[..be]);
        let cmp = if ad && bd {
            let (ar, br) = (ar.trim_start_matches('0'), br.trim_start_matches('0'));
            ar.len().cmp(&br.len()).then_with(|| ar.cmp(br))
        } else {
            ar.cmp(br)
        };
        if cmp != Ordering::Equal {
            return cmp;
        }
        a = &a[ae..];
        b = &b[be..];
    }
    a.len().cmp(&b.len())
}

/// Return keys in input order; None means IMP-3 does not assign the set.
/// The caller partitions siblings and excludes trash before calling.
pub fn import_order(siblings: &[ImportSibling<'_>]) -> Option<Vec<String>> {
    if siblings
        .iter()
        .any(|s| s.file_key.is_some_and(is_valid_key))
        || !siblings.iter().any(|s| s.order.is_some_and(f64::is_finite))
    {
        return None;
    }
    let mut indices: Vec<_> = (0..siblings.len()).collect();
    indices.sort_by(|&a, &b| {
        let (a, b) = (&siblings[a], &siblings[b]);
        let (ao, bo) = (
            a.order.filter(|v| v.is_finite()),
            b.order.filter(|v| v.is_finite()),
        );
        let order = match (ao, bo) {
            (Some(a), Some(b)) => a.partial_cmp(&b).unwrap_or(Ordering::Equal),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            _ => Ordering::Equal,
        };
        order
            .then_with(|| match (a.journal_date, b.journal_date) {
                (Some(a), Some(b)) => b.cmp(a),
                _ => Ordering::Equal,
            })
            .then_with(|| natural_cmp(a.title, b.title))
            .then_with(|| a.title.cmp(b.title))
            .then_with(|| a.path.cmp(b.path))
    });
    let mut result = vec![String::new(); siblings.len()];
    for (i, key) in indices.into_iter().zip(spread(siblings.len())) {
        result[i] = key;
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_4_vectors() {
        for (a, b, expected) in [
            (None, None, Some("i")),
            (Some("i"), None, Some("j")),
            (Some("z"), None, Some("z1")),
            (Some("zz"), None, Some("zz1")),
            (None, Some("i"), Some("h")),
            (None, Some("1"), Some("0z")),
            (None, Some("01"), Some("00z")),
            (Some("a"), Some("b"), Some("ai")),
            (Some("i"), Some("j"), Some("ii")),
            (Some("i"), Some("r"), Some("m")),
            (Some("9"), Some("i"), Some("d")),
            (Some("0i"), Some("1"), Some("0r")),
            (Some("i"), Some("i1"), Some("i0i")),
            (Some("zy"), Some("z"), None),
        ] {
            assert_eq!(between(a, b).as_deref(), expected, "{a:?} {b:?}");
        }
        let x = format!("{}y", "0".repeat(23));
        let y = format!("{}z", "0".repeat(23));
        assert_eq!(between(Some(&x), Some(&y)), None);
        assert_eq!(between(Some(&"z".repeat(24)), None), None);
        assert_eq!(between(None, Some(&format!("{}1", "0".repeat(23)))), None);
        assert_eq!(
            between(None, Some(&format!("{}1", "0".repeat(22)))),
            Some(y)
        );
        for (mut lo, mut hi, expected) in [
            (Some("i".to_string()), Some("j".to_string()), 115),
            (Some("i".to_string()), None, 822),
            (None, Some("i".to_string()), 822),
        ] {
            let mut count = 0;
            while let Some(key) = between(lo.as_deref(), hi.as_deref()) {
                count += 1;
                if hi.is_some() {
                    hi = Some(key);
                } else {
                    lo = Some(key);
                }
            }
            assert_eq!(count, expected);
        }
    }

    #[test]
    fn key_1_to_7_vectors() {
        assert!(is_valid_key("0x1f"));
        for bad in ["", "0", "A", "10", "é", "1234567890123456789012345"] {
            assert!(!is_valid_key(bad));
        }
        assert!(compare("i", "i0i").is_lt() && compare("i0i", "i1").is_lt());
        assert_eq!(spread(0), Vec::<String>::new());
        assert_eq!(spread(1), ["i"]);
        assert_eq!(spread(2), ["c", "o"]);
        assert_eq!(spread(3), ["9", "i", "r"]);
        assert_eq!(
            spread(35),
            ALPHABET[1..]
                .iter()
                .map(|&c| (c as char).to_string())
                .collect::<Vec<_>>()
        );
        let k = spread(36);
        assert_eq!(&k[..3], ["0z", "1y", "2x"]);
        assert_eq!(&k[33..], ["x2", "y1", "z"]);
        assert_eq!(&spread(100)[..3], ["0ct", "0pm", "12f"]);
        for key in [
            "9", "0x1f", "0b1", "0o7", "n", "no", "on", "off", "yes", "true", "null",
        ] {
            assert_eq!(yaml_order(key), Some(format!("order: \"{key}\"")));
        }
        assert_eq!(yaml_order("0"), None);
    }

    #[test]
    fn key_4_deterministic_generated_pairs() {
        let keys = spread(500);
        for a in &keys {
            for b in &keys {
                if a < b {
                    let middle = between(Some(a), Some(b)).unwrap();
                    assert!(is_valid_key(&middle) && a < &middle && &middle < b);
                    assert_eq!(between(Some(a), Some(b)).as_deref(), Some(middle.as_str()));
                }
            }
        }
    }

    #[test]
    fn imp_3_numeric_order_mapping() {
        let siblings = [
            ImportSibling {
                order: Some(2.0),
                file_key: None,
                title: "Alpha",
                path: "Alpha.md",
                journal_date: None,
            },
            ImportSibling {
                order: Some(0.0),
                file_key: None,
                title: "Beta",
                path: "Beta.md",
                journal_date: None,
            },
            ImportSibling {
                order: None,
                file_key: None,
                title: "Gamma",
                path: "Gamma.md",
                journal_date: None,
            },
        ];
        assert_eq!(import_order(&siblings).unwrap(), ["i", "9", "r"]);
        assert_eq!(
            import_order(&[ImportSibling {
                order: Some(5.0),
                ..siblings[0]
            }])
            .unwrap(),
            ["i"]
        );
        assert!(
            import_order(&[ImportSibling {
                order: Some(f64::NAN),
                ..siblings[0]
            }])
            .is_none()
        );
        assert!(
            import_order(&[ImportSibling {
                file_key: Some("i"),
                ..siblings[0]
            }])
            .is_none()
        );
    }
}
