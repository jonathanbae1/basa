//! Dates written in words, in English and Korean at once: `tomorrow`, `다음 주 금요일`, `dec 24`, `in 3 days`.
//! One grammar serves the `@` date menu (as the user types, so partial words count) and the quick-entry dates of
//! tasks (`tasks::quick_due`).
//!
//! A weekday name is the next such day after today, so today's weekday means a week ahead. A date without a year
//! is the next one on or after today. Weeks run Monday to Sunday. Where a phrase has more than one natural
//! reading (`next week` is next Monday or a week from today), every reading is returned, best first.

use crate::daily::{Date, MONTHS, WEEKDAYS};
use regex::Regex;
use std::sync::LazyLock;

const KO_WEEKDAYS: [&str; 7] = ["일", "월", "화", "수", "목", "금", "토"];
/// Weekday indexes (Sunday is 0, as `Date::weekday`) in the order a week reads.
const MONDAY_FIRST: [usize; 7] = [1, 2, 3, 4, 5, 6, 0];
/// Years a date may fall in; `date_key` writes four digits.
const YEARS: std::ops::RangeInclusive<i32> = 1..=9999;

macro_rules! pattern {
    ($name:ident, $re:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($re).unwrap());
    };
}

pattern!(ISO, r"^([0-9]{4})-([0-9]{2})-([0-9]{2})$");
pattern!(SHORT, r"^([0-9]{1,2})[/-]([0-9]{1,2})$");
pattern!(KO_MONTH_DAY, r"^([0-9]{1,2})\s*월\s*([0-9]{1,2})\s*일?$");
pattern!(MONTH_DAY, r"^([a-z]{3,9})\.? ([0-9]{1,2})(?:st|nd|rd|th)?$");
pattern!(DAY_MONTH, r"^([0-9]{1,2})(?:st|nd|rd|th)? ([a-z]{3,9})\.?$");
pattern!(IN_UNITS, r"^in ([0-9]{1,6}) ([a-z]+)$");
pattern!(UNITS_AGO, r"^([0-9]{1,6}) ([a-z]+) ([a-z]+)$");
pattern!(KO_UNITS, r"^([0-9]{1,6})\s*(일|주)\s*(뒤|후|전)$");
pattern!(
    KO_WEEK,
    r"^(다음|이번|지난)\s*주(?:\s*([일월화수목금토])(?:요일?)?)?$"
);
pattern!(KO_NEXT_MONTH, r"^다음\s*달$");
pattern!(KO_WEEKDAY, r"^([일월화수목금토])(?:요일?)?$");

/// The dates `text` can mean relative to `today`, best reading first; empty when it is not a date.
/// A word that is only the start of a known one (`tom`, `fri`, `next w`) is read as that word.
pub fn parse_when(text: &str, today: Date) -> Vec<Date> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut dates: Vec<Date> = Vec::new();
    if text.is_empty() {
        return dates;
    }
    for date in readings(&text.to_lowercase(), today) {
        if YEARS.contains(&date.year) && !dates.contains(&date) {
            dates.push(date);
        }
    }
    dates
}

fn readings(text: &str, today: Date) -> Vec<Date> {
    let number = |s: &str| s.parse::<u32>().unwrap_or(0);
    if let Some(c) = ISO.captures(text) {
        let date = Date::new(c[1].parse().unwrap_or(0), number(&c[2]), number(&c[3]));
        return real(date).into_iter().collect();
    }
    if let Some(c) = SHORT.captures(text) {
        return month_day(today, number(&c[1]), number(&c[2]));
    }
    if let Some(c) = KO_MONTH_DAY.captures(text) {
        return month_day(today, number(&c[1]), number(&c[2]));
    }
    if let Some(c) = MONTH_DAY.captures(text) {
        return month_number(&c[1]).map_or_else(Vec::new, |m| month_day(today, m, number(&c[2])));
    }
    if let Some(c) = DAY_MONTH.captures(text) {
        return month_number(&c[2]).map_or_else(Vec::new, |m| month_day(today, m, number(&c[1])));
    }
    if let Some(c) = IN_UNITS.captures(text) {
        return unit_days(&c[2]).map_or_else(Vec::new, |unit| {
            vec![from_today(today, i64::from(number(&c[1])) * unit)]
        });
    }
    if let Some(c) = UNITS_AGO.captures(text) {
        return match unit_days(&c[2]) {
            Some(unit) if is_prefix(&c[3], "ago") => {
                vec![from_today(today, -i64::from(number(&c[1])) * unit)]
            }
            _ => Vec::new(),
        };
    }
    if let Some(c) = KO_UNITS.captures(text) {
        let unit = if &c[2] == "일" { 1 } else { 7 };
        let sign = if &c[3] == "전" { -1 } else { 1 };
        return vec![from_today(today, sign * i64::from(number(&c[1])) * unit)];
    }
    if let Some(c) = KO_WEEK.captures(text) {
        let shift = match &c[1] {
            "다음" => 1,
            "이번" => 0,
            _ => -1,
        };
        return match c.get(2) {
            Some(day) => vec![in_week(today, korean_weekday(day.as_str()), shift)],
            None if shift == 1 => next_week(today),
            None => Vec::new(),
        };
    }
    if KO_NEXT_MONTH.is_match(text) {
        return next_month(today);
    }
    if let Some(c) = KO_WEEKDAY.captures(text) {
        return vec![coming(today, korean_weekday(&c[1]))];
    }
    if let Some((modifier, word)) = text.split_once(' ') {
        return modified(today, modifier, word);
    }
    word(today, text)
}

/// A single word: a day name, the start of `next week`, or a weekday.
fn word(today: Date, word: &str) -> Vec<Date> {
    let mut found = Vec::new();
    let days = [
        ("today", 0),
        ("tomorrow", 1),
        ("yesterday", -1),
        ("오늘", 0),
        ("내일", 1),
        ("어제", -1),
        ("모레", 2),
        ("글피", 3),
    ];
    for (name, days) in days {
        if is_prefix(word, name) {
            found.push(from_today(today, days));
        }
    }
    if is_prefix(word, "next") || is_prefix(word, "week") || word == "다음" {
        found.extend(next_week(today));
    }
    let mut weekdays: Vec<Date> = weekday_matches(word).map(|wd| coming(today, wd)).collect();
    weekdays.sort_by_key(|date| date.days());
    found.extend(weekdays);
    found
}

/// `next`, `this` or `last` before a weekday (or, after `next`, `week` or `month`).
fn modified(today: Date, modifier: &str, word: &str) -> Vec<Date> {
    if !matches!(modifier, "next" | "this" | "last") || word.contains(' ') {
        return Vec::new();
    }
    let mut found = Vec::new();
    if modifier == "next" {
        if is_prefix(word, "week") {
            found.extend(next_week(today));
        }
        if is_prefix(word, "month") {
            found.extend(next_month(today));
        }
    }
    for wd in weekday_matches(word) {
        match modifier {
            "next" => {
                found.push(in_week(today, wd, 1));
                found.push(coming(today, wd));
            }
            "this" => found.push(in_week(today, wd, 0)),
            _ => {
                let back = (today.weekday() + 7 - wd + 6) % 7 + 1;
                found.push(from_today(today, -(back as i64)));
                found.push(in_week(today, wd, -1));
            }
        }
    }
    found
}

/// Weekdays whose English name starts with `word`, in the order a week reads.
fn weekday_matches(word: &str) -> impl Iterator<Item = usize> {
    MONDAY_FIRST
        .into_iter()
        .filter(move |&wd| is_prefix(word, WEEKDAYS[wd]))
}

fn korean_weekday(name: &str) -> usize {
    KO_WEEKDAYS.iter().position(|d| *d == name).unwrap_or(0)
}

/// Whether `word` is the start of `name`, ignoring ASCII case. `word` is never empty here.
fn is_prefix(word: &str, name: &str) -> bool {
    name.len() >= word.len() && name.as_bytes()[..word.len()].eq_ignore_ascii_case(word.as_bytes())
}

/// A month by its English name, a three-letter abbreviation or any longer start of the name.
fn month_number(word: &str) -> Option<u32> {
    MONTHS
        .iter()
        .position(|m| is_prefix(word, m))
        .map(|i| i as u32 + 1)
}

/// Days in a `day`/`days` or `week`/`weeks` unit, accepting the start of either.
fn unit_days(word: &str) -> Option<i64> {
    if is_prefix(word, "days") {
        Some(1)
    } else if is_prefix(word, "weeks") {
        Some(7)
    } else {
        None
    }
}

fn from_today(today: Date, days: i64) -> Date {
    Date::from_days(today.days() + days)
}

/// `date` when it is a day on the calendar (February 30 is not).
fn real(date: Date) -> Option<Date> {
    (date.year != 0 && Date::from_days(date.days()) == date).then_some(date)
}

/// The next `month`/`day` on or after today. February 29 waits for the next leap year.
fn month_day(today: Date, month: u32, day: u32) -> Vec<Date> {
    (today.year..=today.year + 8)
        .filter_map(|year| real(Date::new(year, month, day)))
        .find(|date| date.days() >= today.days())
        .into_iter()
        .collect()
}

/// The next `weekday` after today, one to seven days ahead.
fn coming(today: Date, weekday: usize) -> Date {
    let ahead = (weekday + 7 - today.weekday() - 1) % 7 + 1;
    from_today(today, ahead as i64)
}

/// `weekday` of the week `shift` weeks from this one.
fn in_week(today: Date, weekday: usize, shift: i64) -> Date {
    let monday = today.days() - (today.weekday() as i64 + 6) % 7;
    Date::from_days(monday + shift * 7 + (weekday as i64 + 6) % 7)
}

/// Next Monday, then a week from today.
fn next_week(today: Date) -> Vec<Date> {
    vec![in_week(today, 1, 1), from_today(today, 7)]
}

/// The first of next month, then the same day next month (the last day when that month is shorter).
fn next_month(today: Date) -> Vec<Date> {
    let first = Date::new(today.year, today.month + 1, 1);
    let after = Date::new(today.year, today.month + 2, 1);
    let last = Date::from_days(after.days() - 1);
    let first = Date::from_days(first.days());
    vec![
        first,
        Date::new(first.year, first.month, today.day.min(last.day)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ymd(year: i32, month: u32, day: u32) -> Date {
        Date::new(year, month, day)
    }

    /// Thursday.
    const TODAY: Date = Date {
        year: 2026,
        month: 11,
        day: 12,
    };

    fn read(text: &str) -> Vec<(i32, u32, u32)> {
        read_on(text, TODAY)
    }

    fn read_on(text: &str, today: Date) -> Vec<(i32, u32, u32)> {
        parse_when(text, today)
            .into_iter()
            .map(|d| (d.year, d.month, d.day))
            .collect()
    }

    #[test]
    fn day_words_in_both_languages() {
        for (text, want) in [
            ("today", (2026, 11, 12)),
            ("TOMORROW", (2026, 11, 13)),
            ("yesterday", (2026, 11, 11)),
            ("  Today  ", (2026, 11, 12)),
            ("오늘", (2026, 11, 12)),
            ("내일", (2026, 11, 13)),
            ("어제", (2026, 11, 11)),
            ("모레", (2026, 11, 14)),
            ("글피", (2026, 11, 15)),
        ] {
            assert_eq!(read(text), vec![want], "{text}");
        }
        assert_eq!(read("tonight"), vec![]);
    }

    #[test]
    fn a_weekday_is_the_next_one_after_today() {
        for (text, want) in [
            ("friday", (2026, 11, 13)),
            ("fri", (2026, 11, 13)),
            ("Mon", (2026, 11, 16)),
            ("sunday", (2026, 11, 15)),
            ("thursday", (2026, 11, 19)),
            ("thu", (2026, 11, 19)),
            ("thurs", (2026, 11, 19)),
            ("금요일", (2026, 11, 13)),
            ("금", (2026, 11, 13)),
            ("월요일", (2026, 11, 16)),
            ("일", (2026, 11, 15)),
            ("목요일", (2026, 11, 19)),
            ("목", (2026, 11, 19)),
        ] {
            assert_eq!(read(text), vec![want], "{text}");
        }
    }

    #[test]
    fn next_this_and_last_before_a_weekday() {
        // Next Friday is Friday of next week, or the coming one when that differs.
        assert_eq!(read("next friday"), vec![(2026, 11, 20), (2026, 11, 13)]);
        assert_eq!(read("this friday"), vec![(2026, 11, 13)]);
        assert_eq!(read("this monday"), vec![(2026, 11, 9)]);
        // Last Friday is the latest one before today, or Friday of last week when that differs.
        assert_eq!(read("last friday"), vec![(2026, 11, 6)]);
        assert_eq!(read("last tuesday"), vec![(2026, 11, 10), (2026, 11, 3)]);
        assert_eq!(read("다음 주 금요일"), vec![(2026, 11, 20)]);
        assert_eq!(read("다음주금요일"), vec![(2026, 11, 20)]);
        assert_eq!(read("이번 주 금요일"), vec![(2026, 11, 13)]);
        assert_eq!(read("이번 주 월"), vec![(2026, 11, 9)]);
        assert_eq!(read("지난주 금요일"), vec![(2026, 11, 6)]);
        // On a Friday the next Friday is a week away, whichever way it is read.
        assert_eq!(
            read_on("next friday", ymd(2026, 12, 18)),
            vec![(2026, 12, 25)]
        );
        // On a Monday the two readings differ.
        assert_eq!(
            read_on("next friday", ymd(2026, 12, 14)),
            vec![(2026, 12, 25), (2026, 12, 18)]
        );
    }

    #[test]
    fn next_week_and_next_month() {
        assert_eq!(read("next week"), vec![(2026, 11, 16), (2026, 11, 19)]);
        assert_eq!(read("다음 주"), vec![(2026, 11, 16), (2026, 11, 19)]);
        assert_eq!(read("다음주"), vec![(2026, 11, 16), (2026, 11, 19)]);
        assert_eq!(read("next month"), vec![(2026, 12, 1), (2026, 12, 12)]);
        assert_eq!(read("다음 달"), vec![(2026, 12, 1), (2026, 12, 12)]);
        // The same day clamps to a shorter month, and December rolls into the next year.
        assert_eq!(
            read_on("next month", ymd(2026, 1, 31)),
            vec![(2026, 2, 1), (2026, 2, 28)]
        );
        assert_eq!(
            read_on("next month", ymd(2026, 12, 31)),
            vec![(2027, 1, 1), (2027, 1, 31)]
        );
        // On a Monday next week starts a week from today.
        assert_eq!(read_on("next week", ymd(2026, 11, 9)), vec![(2026, 11, 16)]);
        // On a Sunday it starts tomorrow.
        assert_eq!(
            read_on("next week", ymd(2026, 11, 15)),
            vec![(2026, 11, 16), (2026, 11, 22)]
        );
    }

    #[test]
    fn counted_days_and_weeks() {
        for (text, want) in [
            ("in 3 days", (2026, 11, 15)),
            ("in 1 day", (2026, 11, 13)),
            ("in 2 weeks", (2026, 11, 26)),
            ("3 days ago", (2026, 11, 9)),
            ("1 week ago", (2026, 11, 5)),
            ("3일 뒤", (2026, 11, 15)),
            ("3일뒤", (2026, 11, 15)),
            ("3일 후", (2026, 11, 15)),
            ("2주 뒤", (2026, 11, 26)),
            ("3일 전", (2026, 11, 9)),
            ("1주 전", (2026, 11, 5)),
        ] {
            assert_eq!(read(text), vec![want], "{text}");
        }
        assert_eq!(read("in 3 hours"), vec![]);
        assert_eq!(read("3 days"), vec![]);
        assert_eq!(read("3일"), vec![]);
    }

    #[test]
    fn dates_with_a_month_in_every_spelling() {
        for text in [
            "dec 24",
            "Dec 24",
            "24 dec",
            "december 24",
            "24 december",
            "dec. 24",
            "dec 24th",
            "12/24",
            "12-24",
            "12월 24일",
            "12월24일",
            "12월 24",
        ] {
            assert_eq!(read(text), vec![(2026, 12, 24)], "{text}");
        }
        assert_eq!(read("sept 5"), vec![(2027, 9, 5)]);
        assert_eq!(read("2026-12-24"), vec![(2026, 12, 24)]);
        assert_eq!(read("2025-01-02"), vec![(2025, 1, 2)]);
    }

    #[test]
    fn a_date_without_a_year_is_the_next_one_on_or_after_today() {
        assert_eq!(read("nov 12"), vec![(2026, 11, 12)]);
        assert_eq!(read("nov 11"), vec![(2027, 11, 11)]);
        assert_eq!(read_on("jan 2", ymd(2026, 12, 30)), vec![(2027, 1, 2)]);
        assert_eq!(read_on("1/2", ymd(2026, 12, 30)), vec![(2027, 1, 2)]);
        assert_eq!(read_on("1월 2일", ymd(2026, 12, 30)), vec![(2027, 1, 2)]);
        assert_eq!(read_on("dec 30", ymd(2026, 12, 30)), vec![(2026, 12, 30)]);
    }

    #[test]
    fn leap_days_wait_for_a_leap_year() {
        assert_eq!(read_on("feb 29", ymd(2026, 3, 1)), vec![(2028, 2, 29)]);
        assert_eq!(read_on("feb 29", ymd(2028, 2, 29)), vec![(2028, 2, 29)]);
        assert_eq!(read_on("2/29", ymd(2028, 3, 1)), vec![(2032, 2, 29)]);
        assert_eq!(read("2028-02-29"), vec![(2028, 2, 29)]);
        assert_eq!(read("2026-02-29"), vec![]);
        // 2100 is not a leap year.
        assert_eq!(read_on("feb 29", ymd(2097, 1, 1)), vec![(2104, 2, 29)]);
    }

    #[test]
    fn days_that_do_not_exist_give_nothing() {
        for text in [
            "feb 30",
            "2/30",
            "2월 30일",
            "apr 31",
            "13/1",
            "0/5",
            "dec 0",
            "dec 32",
            "2026-02-30",
            "2026-13-01",
            "2026-00-10",
            "0000-01-01",
        ] {
            assert_eq!(read(text), vec![], "{text}");
        }
    }

    #[test]
    fn partial_words_narrow_as_one_types() {
        assert_eq!(read("to"), vec![(2026, 11, 12), (2026, 11, 13)]);
        assert_eq!(read("tom"), vec![(2026, 11, 13)]);
        assert_eq!(read("yes"), vec![(2026, 11, 11)]);
        assert_eq!(
            read("t"),
            vec![
                (2026, 11, 12),
                (2026, 11, 13),
                (2026, 11, 17),
                (2026, 11, 19)
            ]
        );
        assert_eq!(read("s"), vec![(2026, 11, 14), (2026, 11, 15)]);
        assert_eq!(read("th"), vec![(2026, 11, 19)]);
        assert_eq!(read("next"), vec![(2026, 11, 16), (2026, 11, 19)]);
        assert_eq!(read("ne"), vec![(2026, 11, 16), (2026, 11, 19)]);
        assert_eq!(read("week"), vec![(2026, 11, 16), (2026, 11, 19)]);
        assert_eq!(
            read("next m"),
            vec![(2026, 12, 1), (2026, 12, 12), (2026, 11, 16)]
        );
        assert_eq!(read("next fr"), vec![(2026, 11, 20), (2026, 11, 13)]);
        assert_eq!(read("오"), vec![(2026, 11, 12)]);
        assert_eq!(read("다음"), vec![(2026, 11, 16), (2026, 11, 19)]);
        assert_eq!(read("금요"), vec![(2026, 11, 13)]);
        assert_eq!(read("zz"), vec![]);
        assert_eq!(read("nov"), vec![]);
        assert_eq!(read("13"), vec![]);
        assert_eq!(read(""), vec![]);
        assert_eq!(read("2026-11-12 00:00"), vec![]);
    }
}
