//! Tests of the items of the frontmatter readers that only the module itself can see: the
//! JavaScript number text, the core-schema scalars and their matchers.

use regex::Regex;
use serde_json::Value;

use super::jsnum::js_number_to_string;
use super::scalar::{
    Plain, is_float, is_float_exp, is_int, is_int_hex, is_int_oct, json_number,
    plain_reads_as_non_string, resolve_plain,
};

fn rows(text: &str) -> Vec<Value> {
    text.lines()
        .map(|line| serde_json::from_str(line).expect("a JSON line"))
        .collect()
}

fn text_of<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().expect("a string field")
}

fn bits_of(row: &Value) -> f64 {
    f64::from_bits(u64::from_str_radix(text_of(row, "bits"), 16).expect("hex bits"))
}

#[test]
fn jsnum_text_table() {
    for row in rows(include_str!("../../tests/data/parser/nums.jsonl")) {
        let number = match row.get("bits") {
            Some(_) => bits_of(&row),
            None => text_of(&row, "n").parse::<f64>().expect("a number"),
        };
        assert_eq!(js_number_to_string(number), text_of(&row, "text"), "{row}");
    }
    let table: [(f64, &str); 22] = [
        (1.0, "1"),
        (100.0, "100"),
        (0.5, "0.5"),
        (0.1 + 0.2, "0.30000000000000004"),
        (1e20, "100000000000000000000"),
        (1e21, "1e+21"),
        (1.5e21, "1.5e+21"),
        (123_456_789_012_345_680_000.0, "123456789012345680000"),
        (9_007_199_254_740_992.0, "9007199254740992"),
        (18_446_744_073_709_552_000.0, "18446744073709552000"),
        (1e-6, "0.000001"),
        (1e-7, "1e-7"),
        (1.5e-7, "1.5e-7"),
        (0.000_001_234, "0.000001234"),
        (1e300, "1e+300"),
        (1.797_693_134_862_315_7e308, "1.7976931348623157e+308"),
        (5e-324, "5e-324"),
        (2.225_073_858_507_201_4e-308, "2.2250738585072014e-308"),
        (4.35, "4.35"),
        (-5e-324, "-5e-324"),
        (-0.0, "0"),
        (f64::NEG_INFINITY, "-Infinity"),
    ];
    for (number, text) in table {
        assert_eq!(js_number_to_string(number), text);
    }
    assert_eq!(
        js_number_to_string(f64::from_bits(0x7ff8_0000_0000_0001)),
        "NaN"
    );
}

#[test]
fn jsnum_tie_rule() {
    let ties = rows(include_str!("../../tests/data/parser/jsnum-ties.jsonl"));
    assert!(ties.len() >= 20);
    for row in ties {
        let number = bits_of(&row);
        let (basa, js) = (text_of(&row, "basa"), text_of(&row, "js"));
        assert_eq!(js_number_to_string(number), basa, "{row}");
        // The two texts agree up to the last digit, and Basa's last digit is the larger one.
        assert_eq!(basa.len(), js.len());
        assert_eq!(basa[..basa.len() - 1], js[..js.len() - 1]);
        assert!(
            basa.as_bytes()[basa.len() - 1] > js.as_bytes()[js.len() - 1],
            "{row}"
        );
        assert_eq!(basa.parse::<f64>().ok(), Some(number));
    }
}

#[test]
fn jsnum_matches_javascript_on_random_bits() {
    let mut ties = 0;
    for row in rows(include_str!("../../tests/data/parser/jsnum-random.jsonl")) {
        let number = bits_of(&row);
        let (ours, js) = (js_number_to_string(number), text_of(&row, "js"));
        if ours != js {
            ties += 1;
            assert_eq!(ours.len(), js.len(), "{row}");
            assert_eq!(ours[..ours.len() - 1], js[..js.len() - 1], "{row}");
            assert_eq!(ours.parse::<f64>().ok(), Some(number), "{row}");
        }
    }
    assert!(ties < 10, "{ties} tie differences");
}

fn kind_text(plain: &Plain) -> String {
    match plain {
        Plain::Null => "null:null".to_string(),
        Plain::Bool(flag) => format!("bool:{flag}"),
        Plain::Num(number) => format!("num:{number:e}"),
        Plain::Str(text) => format!("str:{text}"),
    }
}

#[test]
fn scalar_resolution_table() {
    let table = rows(include_str!("../../tests/data/parser/scalars.jsonl"));
    assert!(table.len() >= 110);
    for row in table {
        let text = text_of(&row, "text");
        let plain = resolve_plain(text);
        let kind = text_of(&row, "kind");
        if kind.starts_with("str:") {
            assert!(matches!(plain, Plain::Str(_)), "{row}");
        } else {
            assert_eq!(kind_text(&plain), kind, "{row}");
        }
        assert_eq!(
            plain_reads_as_non_string(text),
            row["nonstr"].as_bool().unwrap(),
            "{row}"
        );
        assert_eq!(
            matches!(plain, Plain::Null),
            row["null"].as_bool().unwrap(),
            "{row}"
        );
        assert_eq!(
            matches!(plain, Plain::Bool(_)),
            row["bool"].as_bool().unwrap(),
            "{row}"
        );
        assert_eq!(is_int(text), row["int"].as_bool().unwrap(), "{row}");
        assert_eq!(is_int_hex(text), row["hex"].as_bool().unwrap(), "{row}");
        assert_eq!(is_int_oct(text), row["oct"].as_bool().unwrap(), "{row}");
        assert_eq!(is_float(text), row["float"].as_bool().unwrap(), "{row}");
        assert_eq!(is_float_exp(text), row["fexp"].as_bool().unwrap(), "{row}");
    }
}

#[test]
fn scalar_matchers_by_definition() {
    let definitions = [
        Regex::new(r"^[-+]?[0-9]+$").unwrap(),
        Regex::new(r"^0x[0-9a-fA-F]+$").unwrap(),
        Regex::new(r"^0o[0-7]+$").unwrap(),
        Regex::new(r"^[-+]?(\.[0-9]+|[0-9]+\.[0-9]*)$").unwrap(),
        Regex::new(r"^[-+]?(\.[0-9]+|[0-9]+(\.[0-9]*)?)[eE][-+]?[0-9]+$").unwrap(),
    ];
    let matchers: [fn(&str) -> bool; 5] = [is_int, is_int_hex, is_int_oct, is_float, is_float_exp];
    // A seeded generator over the characters that make number-like tokens.
    let alphabet: Vec<char> = "0123456789abcdefxXoO.+-eE_ ".chars().collect();
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut hits = [0usize; 5];
    for round in 0..40_000 {
        let length = 1 + (next() % 7) as usize;
        let mut token: String = (0..length)
            .map(|_| alphabet[(next() % alphabet.len() as u64) as usize])
            .collect();
        if round % 3 == 0 {
            token = format!(
                "{}{}",
                ["0x", "0o", "", "-", "."][(next() % 5) as usize],
                token.trim()
            );
        }
        for (index, (definition, matcher)) in definitions.iter().zip(matchers).enumerate() {
            assert_eq!(
                matcher(&token),
                definition.is_match(&token),
                "matcher {index} on {token:?}"
            );
            hits[index] += usize::from(matcher(&token));
        }
    }
    assert!(
        hits.iter().all(|count| *count > 20),
        "every matcher is exercised: {hits:?}"
    );
}

#[test]
fn scalar_number_values() {
    for row in rows(include_str!("../../tests/data/parser/bignum.jsonl")) {
        let text = text_of(&row, "text");
        let Plain::Num(number) = resolve_plain(text) else {
            panic!("{text} is a number");
        };
        assert_eq!(
            js_number_to_string(number),
            text_of(&row, "value"),
            "{text}"
        );
    }
    let decimal: [(&str, f64); 5] = [
        ("9007199254740993", 9_007_199_254_740_992.0),
        ("99999999999999999999", 1e20),
        ("1e-400", 0.0),
        ("1.e3", 1000.0),
        ("0xFFFFFFFFFFFFFFFFF", 2.951_479_051_793_528_3e20),
    ];
    for (text, value) in decimal {
        assert_eq!(resolve_plain(text), Plain::Num(value), "{text}");
    }
    assert_eq!(resolve_plain("1e400"), Plain::Num(f64::INFINITY));
}

#[test]
fn json_number_backing_and_boundaries() {
    let backing = |value: &Value| {
        let number = value.as_number().expect("a number");
        (number.is_i64(), number.is_u64(), number.is_f64())
    };
    for row in rows(include_str!("../../tests/data/parser/jsonnum.jsonl")) {
        let input = text_of(&row, "input");
        let value = if input.starts_with('"') {
            json_text(&resolve_plain(
                &serde_json::from_str::<String>(input).unwrap(),
            ))
        } else {
            json_number(input.parse::<f64>().expect("a double"))
        };
        assert_eq!(
            serde_json::to_string(&value).unwrap(),
            text_of(&row, "json"),
            "{row}"
        );
        if !value.is_null() {
            assert_eq!(
                backing(&value),
                (
                    row["i64"].as_bool().unwrap(),
                    row["u64"].as_bool().unwrap(),
                    row["f64"].as_bool().unwrap()
                ),
                "{row}"
            );
        }
    }
    let two_63 = 9_223_372_036_854_775_808.0_f64;
    assert_eq!(
        json_number(two_63 - 1024.0),
        Value::from(9_223_372_036_854_774_784_u64)
    );
    assert_eq!(backing(&json_number(two_63)), (false, true, false));
    assert_eq!(backing(&json_number(-two_63)), (true, false, false));
    assert_eq!(
        backing(&json_number(-two_63 - 2048.0)),
        (false, false, true)
    );
    assert_eq!(
        backing(&json_number(2.0 * two_63 - 2048.0)),
        (false, true, false)
    );
    assert_eq!(backing(&json_number(2.0 * two_63)), (false, false, true));
    assert_eq!(backing(&json_number(-0.0)), (true, true, false));
    assert!(json_number(f64::NAN).is_null() && json_number(f64::INFINITY).is_null());
}

fn json_text(plain: &Plain) -> Value {
    plain.clone().into_json()
}

#[test]
fn read_mapping_public_matches_internal() {
    use super::parse::{ReadError, read_mapping as internal};
    for row in rows(include_str!("../../tests/data/parser/reads.jsonl")) {
        let text = text_of(&row, "text");
        let public = super::read_mapping(text);
        match internal(text) {
            Ok(map) => assert_eq!(public, Ok(map), "{text:?}"),
            Err(ReadError::NotMapping) => {
                assert_eq!(
                    public,
                    Err(
                        "The properties at the top of the file are not a list of keys.".to_string()
                    ),
                    "{text:?}"
                );
            }
            Err(ReadError::Syntax(message)) => {
                assert_eq!(
                    public,
                    Err(format!(
                        "The properties at the top of the file could not be read: {message}"
                    )),
                    "{text:?}"
                );
            }
        }
    }
}
