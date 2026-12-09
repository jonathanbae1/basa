use super::display::{date_text, plain};
use crate::model::{PropDef, PropValue};

fn currency_prefix(code: &str) -> Option<&'static str> {
    Some(match code {
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" => "¥",
        "KRW" => "₩",
        "CNY" => "CN¥",
        "INR" => "₹",
        "CAD" => "CA$",
        "AUD" => "A$",
        "MXN" => "MX$",
        "BRL" => "R$",
        _ => return None,
    })
}

fn fixed(magnitude: f64, places: u8) -> String {
    let mut text = format!("{:.*}", usize::from(places), magnitude);
    // Fixed formatting rounds ties to even. A decimal halfway case remains a binary
    // halfway case after multiplying by 2^places; 5^places is 1 modulo 4, so the
    // parity at the tie is unchanged. Adjust only a tie that rounded down.
    let half = magnitude * 2_f64.powi(i32::from(places));
    if half % 2.0 == 0.5 {
        let digit = text.pop().expect("fixed decimal has a final digit");
        text.push(char::from(digit as u8 + 1));
    }
    text
}

fn group_digits(out: &mut String, text: &str) {
    let end = text.find('.').unwrap_or(text.len());
    for (i, b) in text[..end].bytes().enumerate() {
        if i > 0 && (end - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(char::from(b));
    }
    out.push_str(&text[end..]);
}

pub fn format_number(n: f64, prop: &PropDef) -> String {
    let style = prop.number_format.as_deref();
    let grouped = matches!(style, Some("commas" | "percent" | "currency"));
    if !n.is_finite() || (!grouped && prop.decimals.is_none()) {
        return n.to_string();
    }
    let code = prop.currency.as_deref().unwrap_or("USD");
    let percent = style == Some("percent");
    let precision = prop.decimals.or(match style {
        Some("percent") => Some(6),
        Some("currency") => Some(if matches!(code, "JPY" | "KRW") { 0 } else { 2 }),
        _ => None,
    });
    let magnitude = n.abs() * if percent { 100.0 } else { 1.0 };
    let mut digits = precision.map_or_else(|| magnitude.to_string(), |p| fixed(magnitude, p));
    if percent && prop.decimals.is_none() && digits.contains('.') {
        digits.truncate(digits.trim_end_matches('0').trim_end_matches('.').len());
    }
    let mut out = String::new();
    if n.is_sign_negative() && digits.bytes().any(|d| d != b'0' && d != b'.') {
        out.push('-');
    }
    if style == Some("currency") {
        if let Some(symbol) = currency_prefix(code) {
            out.push_str(symbol);
        } else {
            out.push_str(code);
            out.push(' ');
        }
    }
    if grouped {
        group_digits(&mut out, &digits);
    } else {
        out.push_str(&digits);
    }
    if percent {
        out.push('%');
    }
    out
}

pub fn format_aggregate(function: &str, format: Option<&PropDef>, value: &PropValue) -> String {
    match value {
        PropValue::Number(n)
            if function.starts_with("count") || matches!(function, "checked" | "unchecked") =>
        {
            n.to_string()
        }
        PropValue::Number(n) if function.starts_with("percent") => format!("{}%", n.round()),
        PropValue::Number(n) if function == "dateRange" => format!("{n} days"),
        PropValue::Number(n) => format.map_or_else(|| n.to_string(), |p| format_number(*n, p)),
        PropValue::Text(t) if matches!(function, "earliest" | "latest") => {
            date_text(t, format.and_then(|p| p.date_format.as_deref()))
        }
        _ => plain(value).into_owned(),
    }
}

pub fn format_rollup(prop: &PropDef, value: &PropValue) -> String {
    if let PropValue::Bool(b) = value {
        return (if *b { "Yes" } else { "No" }).into();
    }
    let function = prop.rollup.as_ref().map_or("", |r| r.function.as_str());
    format_aggregate(function, Some(prop), value)
}
