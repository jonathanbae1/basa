//! The YAML 1.2 core schema for plain scalars.

use serde_json::{Number, Value};

/// What a plain scalar reads as.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Plain {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
}

impl Plain {
    /// The JSON value of a scalar: numbers by [`json_number`], so `NaN` and the infinities
    /// become `null`.
    pub(super) fn into_json(self) -> Value {
        match self {
            Plain::Null => Value::Null,
            Plain::Bool(flag) => Value::Bool(flag),
            Plain::Num(number) => json_number(number),
            Plain::Str(text) => Value::String(text),
        }
    }
}

/// Classifies the whole text of a plain scalar. Nothing is trimmed and nothing is case folded
/// beyond the listed spellings.
pub(super) fn resolve_plain(text: &str) -> Plain {
    if is_null(text) {
        return Plain::Null;
    }
    if let Some(flag) = bool_value(text) {
        return Plain::Bool(flag);
    }
    if is_int_hex(text) {
        return Plain::Num(accumulate(&text[2..], 16));
    }
    if is_int_oct(text) {
        return Plain::Num(accumulate(&text[2..], 8));
    }
    if is_int(text) || float_shape(text).is_some() {
        // `str::parse` takes every shape the schema allows, `5.` and `.5` and `1.e3` included.
        if let Ok(number) = text.parse::<f64>() {
            return Plain::Num(number);
        }
    }
    match text {
        ".inf" | ".Inf" | ".INF" | "+.inf" | "+.Inf" | "+.INF" => Plain::Num(f64::INFINITY),
        "-.inf" | "-.Inf" | "-.INF" => Plain::Num(f64::NEG_INFINITY),
        ".nan" | ".NaN" | ".NAN" => Plain::Num(f64::NAN),
        _ => Plain::Str(text.to_string()),
    }
}

/// True when the text would not read back as a string.
pub(super) fn plain_reads_as_non_string(text: &str) -> bool {
    !matches!(resolve_plain(text), Plain::Str(_))
}

/// Digits are folded left to right in `f64`, which is not correctly rounded above 2^53.
fn accumulate(digits: &str, radix: u32) -> f64 {
    digits.chars().fold(0.0, |acc, digit| {
        acc * f64::from(radix) + f64::from(digit.to_digit(radix).unwrap_or(0))
    })
}

pub(super) fn is_null(text: &str) -> bool {
    matches!(text, "" | "~" | "null" | "Null" | "NULL")
}

fn bool_value(text: &str) -> Option<bool> {
    match text {
        "true" | "True" | "TRUE" => Some(true),
        "false" | "False" | "FALSE" => Some(false),
        _ => None,
    }
}

fn digit_run(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count()
}

/// `[-+]?[0-9]+`
pub(super) fn is_int(text: &str) -> bool {
    let bytes = text.as_bytes();
    let start = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    start < bytes.len() && digit_run(&bytes[start..]) == bytes.len() - start
}

/// `0x[0-9a-fA-F]+`
pub(super) fn is_int_hex(text: &str) -> bool {
    text.strip_prefix("0x")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// `0o[0-7]+`
pub(super) fn is_int_oct(text: &str) -> bool {
    text.strip_prefix("0o")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| matches!(b, b'0'..=b'7')))
}

struct FloatShape {
    point: bool,
    exponent: bool,
}

/// `[-+]?(\.[0-9]+ | [0-9]+(\.[0-9]*)?)([eE][-+]?[0-9]+)?`
fn float_shape(text: &str) -> Option<FloatShape> {
    let bytes = text.as_bytes();
    let mut at = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let whole = digit_run(&bytes[at..]);
    at += whole;
    let mut point = false;
    let mut fraction = 0;
    if bytes.get(at) == Some(&b'.') {
        point = true;
        at += 1;
        fraction = digit_run(&bytes[at..]);
        at += fraction;
    }
    if whole == 0 && fraction == 0 {
        return None;
    }
    let mut exponent = false;
    if matches!(bytes.get(at), Some(b'e' | b'E')) {
        let mut cursor = at + 1;
        if matches!(bytes.get(cursor), Some(b'+' | b'-')) {
            cursor += 1;
        }
        let run = digit_run(&bytes[cursor..]);
        if run == 0 {
            return None;
        }
        at = cursor + run;
        exponent = true;
    }
    (at == bytes.len()).then_some(FloatShape { point, exponent })
}

/// `[-+]?(\.[0-9]+ | [0-9]+\.[0-9]*)`: a point is required, an exponent is not allowed.
pub(super) fn is_float(text: &str) -> bool {
    float_shape(text).is_some_and(|shape| shape.point && !shape.exponent)
}

/// A mantissa followed by an exponent.
pub(super) fn is_float_exp(text: &str) -> bool {
    float_shape(text).is_some_and(|shape| shape.exponent)
}

/// The JSON number of a double. A finite value without a fraction in `[-2^63, 2^64)` becomes an
/// integer-backed number (`-0.0` is the integer `0`), every other finite value is float-backed,
/// and `NaN` and the infinities become `null`.
pub(super) fn json_number(number: f64) -> Value {
    if !number.is_finite() {
        return Value::Null;
    }
    const TWO_63: f64 = 9_223_372_036_854_775_808.0;
    const TWO_64: f64 = 18_446_744_073_709_551_616.0;
    if number.fract() == 0.0 {
        if (-TWO_63..0.0).contains(&number) {
            return Value::Number(Number::from(number as i64));
        }
        if (0.0..TWO_64).contains(&number) {
            return Value::Number(Number::from(number as u64));
        }
    }
    Number::from_f64(number).map_or(Value::Null, Value::Number)
}
