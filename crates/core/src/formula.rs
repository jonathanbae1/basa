//! A parser and evaluator for a subset of Notion's formula syntax over
//! one database row. The caller supplies the local day, so a view, the CLI and an agent agree on
//! "today".
//!
//! Types: number, text, boolean (checkbox), date (a start with an optional end, with or without a
//! time) and empty. Errors carry `at`, the position in the expression counted in UTF-16 code
//! units, which is the index a JavaScript string uses.
//!
//! A date is written as text `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM`, and a range as `start/end`; a date
//! property, a formula result and a `today` argument all use that text.

use crate::aggregate;
use crate::daily::{Date, date_key};
use crate::database::valid_date;
use crate::db_actions::is_reverse_relation;
use crate::model::{DatabaseDef, PageMeta, PropDef, PropType, PropValue, WorkspaceState};
use crate::relation::Resolver;
use crate::templates::{DateTime, format_date};
use regex::Regex;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

const MAX_DEPTH: usize = 100;
const MINUTES_PER_DAY: i64 = 1440;
const MS_PER_DAY: i64 = 86_400_000;

#[derive(Debug, Clone, PartialEq)]
pub struct FormulaError {
    pub message: String,
    /// Offset in the expression, in UTF-16 code units.
    pub at: usize,
}

pub type Result<T, E = FormulaError> = std::result::Result<T, E>;

fn err<T>(at: usize, message: impl Into<String>) -> Result<T> {
    Err(FormulaError {
        message: message.into(),
        at,
    })
}

// ---------------------------------------------------------------------------------------------
// Dates

/// A calendar day, and a minute of that day when it has a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    pub days: i64,
    pub minute: Option<u32>,
}

impl Moment {
    pub fn day(days: i64) -> Self {
        Moment { days, minute: None }
    }

    /// Minutes since 1970-01-01 00:00, a day without a time counting as its midnight.
    fn total(self) -> i64 {
        self.days
            .saturating_mul(MINUTES_PER_DAY)
            .saturating_add(i64::from(self.minute.unwrap_or(0)))
    }

    fn from_total(total: i64) -> Self {
        Moment {
            days: total.div_euclid(MINUTES_PER_DAY),
            minute: Some(total.rem_euclid(MINUTES_PER_DAY) as u32),
        }
    }

    /// A row time in milliseconds since the epoch, in UTC.
    pub fn from_millis(ms: f64) -> Self {
        Moment::from_total((ms / 60_000.0).floor() as i64)
    }

    /// By time when both have one, else by day.
    fn compare(self, other: Moment) -> Ordering {
        if self.minute.is_some() && other.minute.is_some() {
            self.total().cmp(&other.total())
        } else {
            self.days.cmp(&other.days)
        }
    }

    pub fn text(self) -> String {
        let d = Date::from_days(self.days);
        match self.minute {
            Some(m) => format!("{}T{:02}:{:02}", date_key(d), m / 60, m % 60),
            None => date_key(d),
        }
    }

    fn in_calendar_range(days: i64) -> bool {
        let first = Date::new(i32::MIN, 1, 1).days();
        let last = Date::new(i32::MAX, 12, 31).days();
        (first..=last).contains(&days)
    }

    pub(crate) fn add_months(self, months: i64) -> Option<Moment> {
        if !Self::in_calendar_range(self.days) {
            return None;
        }
        let d = Date::from_days(self.days);
        let total = (i64::from(d.year) * 12 + i64::from(d.month) - 1).checked_add(months)?;
        let year = i32::try_from(total.div_euclid(12)).ok()?;
        let month = total.rem_euclid(12) as u32 + 1;
        let day = d.day.min(days_in_month(year, month));
        Some(Moment {
            days: Date::new(year, month, day).days(),
            minute: self.minute,
        })
    }

    fn add_days(self, days: i64) -> Option<Moment> {
        if !Self::in_calendar_range(self.days) {
            return None;
        }
        let days = self.days.checked_add(days)?;
        Self::in_calendar_range(days).then_some(Moment {
            days,
            minute: self.minute,
        })
    }

    fn add_minutes(self, minutes: i64) -> Option<Moment> {
        if !Self::in_calendar_range(self.days) {
            return None;
        }
        let moment = Moment::from_total(self.total().checked_add(minutes)?);
        Self::in_calendar_range(moment.days).then_some(moment)
    }
}

fn days_in_month(year: i32, month: u32) -> u32 {
    (28..=31)
        .rev()
        .find(|d| valid_date(year, month, *d))
        .unwrap_or(28)
}

/// Parses `YYYY-MM-DD`, optionally followed by `T` or a space and `HH:MM[:SS]`.
pub fn parse_moment(text: &str) -> Option<Moment> {
    let text = text.trim();
    let b = text.as_bytes();
    if b.len() < 10 || !text.is_char_boundary(10) {
        return None;
    }
    let date = &text[..10];
    let digits = |s: &str| s.bytes().all(|c| c.is_ascii_digit());
    if date.as_bytes()[4] != b'-'
        || date.as_bytes()[7] != b'-'
        || !digits(&date[..4])
        || !digits(&date[5..7])
        || !digits(&date[8..])
    {
        return None;
    }
    let (y, m, d) = (
        date[..4].parse::<i32>().ok()?,
        date[5..7].parse::<u32>().ok()?,
        date[8..].parse::<u32>().ok()?,
    );
    if !valid_date(y, m, d) {
        return None;
    }
    let days = Date::new(y, m, d).days();
    let rest = &text[10..];
    if rest.is_empty() {
        return Some(Moment::day(days));
    }
    let time = rest.strip_prefix('T').or_else(|| rest.strip_prefix(' '))?;
    let tb = time.as_bytes();
    if tb.len() < 5 || tb[2] != b':' || !digits(&time[..2]) || !digits(&time[3..5]) {
        return None;
    }
    let (h, min) = (
        time[..2].parse::<u32>().ok()?,
        time[3..5].parse::<u32>().ok()?,
    );
    let tail = &time[5..];
    let seconds_ok = tail.is_empty()
        || (tail.len() >= 3
            && tail.as_bytes()[0] == b':'
            && digits(&tail[1..3])
            && tail[3..]
                .bytes()
                .all(|c| c == b'.' || c == b'Z' || c.is_ascii_digit()));
    (h < 24 && min < 60 && seconds_ok).then_some(Moment {
        days,
        minute: Some(h * 60 + min),
    })
}

/// A date value: a start and an optional end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DateValue {
    pub start: Moment,
    pub end: Option<Moment>,
}

impl DateValue {
    pub fn parse(text: &str) -> Option<DateValue> {
        match text.split_once('/') {
            Some((start, end)) => Some(DateValue {
                start: parse_moment(start)?,
                end: Some(parse_moment(end)?),
            }),
            None => Some(DateValue {
                start: parse_moment(text)?,
                end: None,
            }),
        }
    }

    pub fn text(self) -> String {
        match self.end {
            Some(end) => format!("{}/{}", self.start.text(), end.text()),
            None => self.start.text(),
        }
    }
}

/// Formats with Moment tokens as `templates::format_date` does, and reads a lone `d` as the day of
/// the month (`MMM d`, as Notion writes it) and `yyyy` as `YYYY`.
pub fn format_moment(moment: Moment, pattern: &str) -> String {
    let d = Date::from_days(moment.days);
    let minute = moment.minute.unwrap_or(0);
    format_date(
        DateTime {
            date: d,
            hour: minute / 60,
            minute: minute % 60,
            second: 0,
        },
        &normalize_pattern(pattern),
    )
}

fn normalize_pattern(pattern: &str) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '[' {
            let end = chars[i..]
                .iter()
                .position(|c| *c == ']')
                .map_or(chars.len(), |p| i + p + 1);
            out.extend(&chars[i..end]);
            i = end;
            continue;
        }
        let run = chars[i..].iter().take_while(|x| **x == c).count();
        match (c, run) {
            ('d', 1 | 2) => out.extend(std::iter::repeat_n('D', run)),
            ('y', 2 | 4) => out.extend(std::iter::repeat_n('Y', run)),
            _ => out.extend(std::iter::repeat_n(c, run)),
        }
        i += run;
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Values

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Empty,
    Number(f64),
    Text(String),
    Bool(bool),
    Date(DateValue),
}

impl Value {
    fn kind(&self) -> &'static str {
        match self {
            Value::Empty => "empty",
            Value::Number(_) => "number",
            Value::Text(_) => "text",
            Value::Bool(_) => "checkbox",
            Value::Date(_) => "date",
        }
    }

    /// The stored form: dates are their text, empty is null.
    pub fn to_prop(&self) -> PropValue {
        match self {
            Value::Empty => PropValue::Null,
            Value::Number(n) => PropValue::Number(*n),
            Value::Text(s) => PropValue::Text(s.clone()),
            Value::Bool(b) => PropValue::Bool(*b),
            Value::Date(d) => PropValue::Text(d.text()),
        }
    }

    fn truthy(&self) -> bool {
        match self {
            Value::Empty => false,
            Value::Bool(b) => *b,
            Value::Number(n) => *n != 0.0,
            Value::Text(s) => !s.is_empty(),
            Value::Date(_) => true,
        }
    }

    fn is_empty(&self) -> bool {
        matches!(self, Value::Empty) || matches!(self, Value::Text(s) if s.is_empty())
    }

    /// What `format()` and concatenation show.
    fn display(&self) -> String {
        match self {
            Value::Empty => String::new(),
            Value::Number(n) => n.to_string(),
            Value::Text(s) => s.clone(),
            Value::Bool(b) => b.to_string(),
            Value::Date(d) => d.text(),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Parser

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Op(&'static str),
    LParen,
    RParen,
    Comma,
    Dot,
    End,
}

#[derive(Debug, Clone)]
struct Token {
    tok: Tok,
    at: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    node: Node,
    at: usize,
}

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Num(f64),
    Str(String),
    Bool(bool),
    Neg(Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

fn tokenize(src: &str) -> Result<Vec<Token>> {
    let chars: Vec<char> = src.chars().collect();
    let mut offsets = Vec::with_capacity(chars.len() + 1);
    let mut at = 0;
    for c in &chars {
        offsets.push(at);
        at += c.len_utf16();
    }
    offsets.push(at);
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let start = offsets[i];
        let next = chars.get(i + 1).copied();
        let mut push = |tok: Tok, len: usize, i: &mut usize| {
            out.push(Token { tok, at: start });
            *i += len;
        };
        match c {
            c if c.is_whitespace() => i += 1,
            '(' => push(Tok::LParen, 1, &mut i),
            ')' => push(Tok::RParen, 1, &mut i),
            ',' => push(Tok::Comma, 1, &mut i),
            '.' => push(Tok::Dot, 1, &mut i),
            '+' => push(Tok::Op("+"), 1, &mut i),
            '-' => push(Tok::Op("-"), 1, &mut i),
            '*' => push(Tok::Op("*"), 1, &mut i),
            '/' => push(Tok::Op("/"), 1, &mut i),
            '%' => push(Tok::Op("%"), 1, &mut i),
            '=' if next == Some('=') => push(Tok::Op("=="), 2, &mut i),
            '=' => return err(start, "Use == to compare two values"),
            '!' if next == Some('=') => push(Tok::Op("!="), 2, &mut i),
            '!' => push(Tok::Op("!"), 1, &mut i),
            '<' if next == Some('=') => push(Tok::Op("<="), 2, &mut i),
            '<' => push(Tok::Op("<"), 1, &mut i),
            '>' if next == Some('=') => push(Tok::Op(">="), 2, &mut i),
            '>' => push(Tok::Op(">"), 1, &mut i),
            '&' if next == Some('&') => push(Tok::Op("&&"), 2, &mut i),
            '|' if next == Some('|') => push(Tok::Op("||"), 2, &mut i),
            '"' => {
                let mut text = String::new();
                let mut j = i + 1;
                loop {
                    match chars.get(j) {
                        None => return err(start, "The text is not closed with a quote"),
                        Some('"') => break,
                        Some('\\') => {
                            j += 1;
                            match chars.get(j) {
                                Some('n') => text.push('\n'),
                                Some('t') => text.push('\t'),
                                Some(c) => text.push(*c),
                                None => return err(start, "The text is not closed with a quote"),
                            }
                        }
                        Some(c) => text.push(*c),
                    }
                    j += 1;
                }
                push(Tok::Str(text), j + 1 - i, &mut i);
            }
            c if c.is_ascii_digit() => {
                let mut j = i;
                while chars.get(j).is_some_and(char::is_ascii_digit) {
                    j += 1;
                }
                if chars.get(j) == Some(&'.') && chars.get(j + 1).is_some_and(char::is_ascii_digit)
                {
                    j += 1;
                    while chars.get(j).is_some_and(char::is_ascii_digit) {
                        j += 1;
                    }
                }
                let literal: String = chars[i..j].iter().collect();
                let Ok(n) = literal.parse::<f64>() else {
                    return err(start, format!("Invalid number {literal}"));
                };
                push(Tok::Num(n), j - i, &mut i);
            }
            c if c.is_alphabetic() || c == '_' => {
                let mut j = i;
                while chars
                    .get(j)
                    .is_some_and(|c| c.is_alphanumeric() || *c == '_')
                {
                    j += 1;
                }
                let name: String = chars[i..j].iter().collect();
                push(Tok::Ident(name), j - i, &mut i);
            }
            other => return err(start, format!("Unexpected character {other}")),
        }
    }
    out.push(Token {
        tok: Tok::End,
        at: *offsets.last().unwrap_or(&0),
    });
    Ok(out)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
}

fn describe(tok: &Tok) -> String {
    match tok {
        Tok::Num(n) => n.to_string(),
        Tok::Str(s) => format!("\"{s}\""),
        Tok::Ident(s) => s.clone(),
        Tok::Op(s) => (*s).into(),
        Tok::LParen => "(".into(),
        Tok::RParen => ")".into(),
        Tok::Comma => ",".into(),
        Tok::Dot => ".".into(),
        Tok::End => "end of the formula".into(),
    }
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.pos]
    }

    fn peek_at(&self, offset: usize) -> &Tok {
        &self.tokens[(self.pos + offset).min(self.tokens.len() - 1)].tok
    }

    fn bump(&mut self) -> Token {
        let token = self.tokens[self.pos].clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        token
    }

    fn op_is(&self, ops: &[&str]) -> Option<&'static str> {
        match &self.peek().tok {
            Tok::Op(op) if ops.contains(op) => Some(op),
            _ => None,
        }
    }

    fn word_is(&self, word: &str) -> bool {
        matches!(&self.peek().tok, Tok::Ident(w) if w == word)
    }

    fn enter(&mut self) -> Result<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return err(self.peek().at, "The formula is nested too deeply");
        }
        Ok(())
    }

    fn call(name: &str, at: usize, args: Vec<Expr>) -> Expr {
        Expr {
            node: Node::Call(name.into(), args),
            at,
        }
    }

    fn binary(op: &'static str, at: usize, l: Expr, r: Expr) -> Expr {
        Expr {
            node: Node::Binary(op, Box::new(l), Box::new(r)),
            at,
        }
    }

    fn or(&mut self) -> Result<Expr> {
        self.enter()?;
        let mut left = self.and()?;
        while self.op_is(&["||"]).is_some() || self.word_is("or") {
            let at = self.bump().at;
            let right = self.and()?;
            left = Self::call("or", at, vec![left, right]);
        }
        self.depth -= 1;
        Ok(left)
    }

    fn and(&mut self) -> Result<Expr> {
        let mut left = self.equality()?;
        while self.op_is(&["&&"]).is_some() || self.word_is("and") {
            let at = self.bump().at;
            let right = self.equality()?;
            left = Self::call("and", at, vec![left, right]);
        }
        Ok(left)
    }

    fn equality(&mut self) -> Result<Expr> {
        let mut left = self.comparison()?;
        while let Some(op) = self.op_is(&["==", "!="]) {
            let at = self.bump().at;
            let right = self.comparison()?;
            left = Self::binary(op, at, left, right);
        }
        Ok(left)
    }

    fn comparison(&mut self) -> Result<Expr> {
        let mut left = self.additive()?;
        while let Some(op) = self.op_is(&["<", "<=", ">", ">="]) {
            let at = self.bump().at;
            let right = self.additive()?;
            left = Self::binary(op, at, left, right);
        }
        Ok(left)
    }

    fn additive(&mut self) -> Result<Expr> {
        let mut left = self.multiplicative()?;
        while let Some(op) = self.op_is(&["+", "-"]) {
            let at = self.bump().at;
            let right = self.multiplicative()?;
            left = Self::binary(op, at, left, right);
        }
        Ok(left)
    }

    fn multiplicative(&mut self) -> Result<Expr> {
        let mut left = self.unary()?;
        while let Some(op) = self.op_is(&["*", "/", "%"]) {
            let at = self.bump().at;
            let right = self.unary()?;
            left = Self::binary(op, at, left, right);
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr> {
        self.enter()?;
        let at = self.peek().at;
        let expr = if self.op_is(&["-"]).is_some() {
            self.bump();
            let inner = self.unary()?;
            Expr {
                node: Node::Neg(Box::new(inner)),
                at,
            }
        } else if self.op_is(&["!"]).is_some()
            || (self.word_is("not") && *self.peek_at(1) != Tok::LParen)
        {
            self.bump();
            let inner = self.unary()?;
            Self::call("not", at, vec![inner])
        } else {
            self.postfix()?
        };
        self.depth -= 1;
        Ok(expr)
    }

    fn arguments(&mut self) -> Result<Vec<Expr>> {
        // the opening parenthesis is already taken
        let mut args = Vec::new();
        if self.peek().tok == Tok::RParen {
            self.bump();
            return Ok(args);
        }
        loop {
            args.push(self.or()?);
            let token = self.bump();
            match token.tok {
                Tok::Comma => {}
                Tok::RParen => return Ok(args),
                other => {
                    return err(
                        token.at,
                        format!("Expected , or ) but found {}", describe(&other)),
                    );
                }
            }
        }
    }

    fn postfix(&mut self) -> Result<Expr> {
        let mut expr = self.primary()?;
        while self.peek().tok == Tok::Dot {
            self.bump();
            let name = self.bump();
            let Tok::Ident(function) = name.tok else {
                return err(name.at, "Expected a function name after the dot");
            };
            let open = self.bump();
            if open.tok != Tok::LParen {
                return err(open.at, format!("Expected ( after {function}"));
            }
            let mut args = vec![expr];
            args.extend(self.arguments()?);
            expr = Self::call(&function, name.at, args);
        }
        Ok(expr)
    }

    fn primary(&mut self) -> Result<Expr> {
        let token = self.bump();
        let at = token.at;
        match token.tok {
            Tok::Num(n) => Ok(Expr {
                node: Node::Num(n),
                at,
            }),
            Tok::Str(s) => Ok(Expr {
                node: Node::Str(s),
                at,
            }),
            Tok::LParen => {
                let inner = self.or()?;
                let close = self.bump();
                if close.tok != Tok::RParen {
                    return err(close.at, "Expected ) to close the parenthesis");
                }
                Ok(inner)
            }
            Tok::Ident(name) => {
                if self.peek().tok == Tok::LParen {
                    self.bump();
                    let args = self.arguments()?;
                    return Ok(Self::call(&name, at, args));
                }
                match name.as_str() {
                    "true" => Ok(Expr {
                        node: Node::Bool(true),
                        at,
                    }),
                    "false" => Ok(Expr {
                        node: Node::Bool(false),
                        at,
                    }),
                    _ => err(
                        at,
                        format!("Unknown name {name}; write a property as prop(\"{name}\")"),
                    ),
                }
            }
            other => err(at, format!("Unexpected {}", describe(&other))),
        }
    }
}

pub fn parse(src: &str) -> Result<Expr> {
    let tokens = tokenize(src)?;
    if tokens.len() == 1 {
        return err(0, "The formula is empty");
    }
    let mut parser = Parser {
        tokens,
        pos: 0,
        depth: 0,
    };
    let expr = parser.or()?;
    let rest = parser.peek();
    if rest.tok != Tok::End {
        return err(rest.at, format!("Unexpected {}", describe(&rest.tok)));
    }
    Ok(expr)
}

/// (name, fewest arguments, most arguments).
const FUNCTIONS: &[(&str, usize, usize)] = &[
    ("prop", 1, 1),
    ("if", 2, 3),
    ("ifs", 3, usize::MAX),
    ("and", 1, usize::MAX),
    ("or", 1, usize::MAX),
    ("not", 1, 1),
    ("empty", 1, 1),
    ("length", 1, 1),
    ("concat", 1, usize::MAX),
    ("format", 1, 1),
    ("contains", 2, 2),
    ("lower", 1, 1),
    ("upper", 1, 1),
    ("replace", 3, 3),
    ("replaceAll", 3, 3),
    ("test", 2, 2),
    ("round", 1, 1),
    ("floor", 1, 1),
    ("ceil", 1, 1),
    ("abs", 1, 1),
    ("min", 1, usize::MAX),
    ("max", 1, usize::MAX),
    ("toNumber", 1, 1),
    ("now", 0, 0),
    ("today", 0, 0),
    ("dateStart", 1, 1),
    ("dateEnd", 1, 1),
    ("dateAdd", 3, 3),
    ("dateSubtract", 3, 3),
    ("dateBetween", 3, 3),
    ("formatDate", 2, 2),
];

fn check_call(name: &str, args: &[Expr], at: usize) -> Result<()> {
    let Some((_, least, most)) = FUNCTIONS.iter().find(|(n, ..)| *n == name) else {
        return err(at, format!("Unknown function {name}"));
    };
    if args.len() < *least || args.len() > *most {
        let expected = if least == most {
            least.to_string()
        } else if *most == usize::MAX {
            format!("at least {least}")
        } else {
            format!("{least} to {most}")
        };
        return err(
            at,
            format!("{name} takes {expected} arguments but got {}", args.len()),
        );
    }
    Ok(())
}

fn find_prop<'a>(database: &'a DatabaseDef, name: &str) -> Option<&'a PropDef> {
    database
        .properties
        .iter()
        .find(|p| p.name == name)
        .or_else(|| {
            let lower = name.to_lowercase();
            database
                .properties
                .iter()
                .find(|p| p.name.to_lowercase() == lower)
        })
}

fn is_title_name(name: &str) -> bool {
    ["title", "name"].contains(&name.to_lowercase().as_str())
}

fn check_expr(expr: &Expr, database: &DatabaseDef) -> Result<()> {
    match &expr.node {
        Node::Num(_) | Node::Str(_) | Node::Bool(_) => Ok(()),
        Node::Neg(inner) => check_expr(inner, database),
        Node::Binary(_, l, r) => {
            check_expr(l, database)?;
            check_expr(r, database)
        }
        Node::Call(name, args) => {
            check_call(name, args, expr.at)?;
            if name == "prop"
                && let Node::Str(property) = &args[0].node
                && find_prop(database, property).is_none()
                && !is_title_name(property)
            {
                return err(args[0].at, format!("There is no property named {property}"));
            }
            args.iter().try_for_each(|a| check_expr(a, database))
        }
    }
}

/// Parses `src` and checks function names, argument counts and the property names it spells out.
pub fn check(src: &str, database: &DatabaseDef) -> Result<()> {
    check_expr(&parse(src)?, database)
}

// ---------------------------------------------------------------------------------------------
// Cycles among computed properties

/// The names `prop("…")` spells out in an expression.
fn collect_refs(expr: &Expr, out: &mut Vec<String>) {
    match &expr.node {
        Node::Neg(inner) => collect_refs(inner, out),
        Node::Binary(_, l, r) => {
            collect_refs(l, out);
            collect_refs(r, out);
        }
        Node::Call(name, args) => {
            if name == "prop"
                && let Some(Expr {
                    node: Node::Str(property),
                    ..
                }) = args.first()
            {
                out.push(property.clone());
            }
            for a in args {
                collect_refs(a, out);
            }
        }
        Node::Num(_) | Node::Str(_) | Node::Bool(_) => {}
    }
}

fn is_derived(prop: &PropDef) -> bool {
    matches!(prop.kind, PropType::Formula | PropType::Rollup)
}

/// The computed properties a formula or a rollup reads, as far as the definitions say: the
/// `prop("…")` names of a formula, the property of the rollup's relation target (known when the
/// relation names its database).
fn dependencies<'a>(
    db_id: &str,
    database: &'a DatabaseDef,
    prop: &PropDef,
    def_of: &dyn Fn(&str) -> Option<&'a DatabaseDef>,
) -> Vec<Node2> {
    let mut found = Vec::new();
    match prop.kind {
        PropType::Formula => {
            let Some(Ok(expr)) = prop.formula.as_deref().map(parse) else {
                return found;
            };
            let mut names = Vec::new();
            collect_refs(&expr, &mut names);
            for name in names {
                if let Some(read) = find_prop(database, &name).filter(|p| is_derived(p)) {
                    found.push((db_id.to_string(), read.id.clone()));
                }
            }
        }
        PropType::Rollup => {
            if let Some(rollup) = &prop.rollup
                && let Some(target) = database
                    .properties
                    .iter()
                    .find(|p| p.id == rollup.relation)
                    .and_then(|r| r.relation.as_ref())
                    .and_then(|r| r.database.as_deref())
                && let Some(read) = def_of(target)
                    .and_then(|d| d.properties.iter().find(|p| p.id == rollup.property))
                    .filter(|p| is_derived(p))
            {
                found.push((target.to_string(), read.id.clone()));
            }
        }
        _ => {}
    }
    found
}

/// Every (database, property) on a cycle, with its message: Tarjan's strongly connected components
/// over the formulas and rollups of `databases`.
fn find_cycles<'a>(
    databases: &[(String, &'a DatabaseDef)],
    def_of: &dyn Fn(&str) -> Option<&'a DatabaseDef>,
) -> HashMap<Node2, String> {
    let mut names: HashMap<Node2, String> = HashMap::new();
    let mut edges: HashMap<Node2, Vec<Node2>> = HashMap::new();
    for (id, database) in databases {
        for prop in database.properties.iter().filter(|p| is_derived(p)) {
            let node = (id.clone(), prop.id.clone());
            names.insert(node.clone(), prop.name.clone());
            edges.insert(node, dependencies(id, database, prop, def_of));
        }
    }

    struct Tarjan<'g> {
        edges: &'g HashMap<Node2, Vec<Node2>>,
        index: HashMap<Node2, usize>,
        low: HashMap<Node2, usize>,
        on_stack: HashSet<Node2>,
        stack: Vec<Node2>,
        components: Vec<Vec<Node2>>,
    }
    impl Tarjan<'_> {
        fn visit(&mut self, node: &Node2) {
            let at = self.index.len();
            self.index.insert(node.clone(), at);
            self.low.insert(node.clone(), at);
            self.stack.push(node.clone());
            self.on_stack.insert(node.clone());
            for next in self.edges.get(node).into_iter().flatten() {
                if !self.edges.contains_key(next) {
                    continue;
                }
                if !self.index.contains_key(next) {
                    self.visit(next);
                    let low = self.low[node].min(self.low[next]);
                    self.low.insert(node.clone(), low);
                } else if self.on_stack.contains(next) {
                    let low = self.low[node].min(self.index[next]);
                    self.low.insert(node.clone(), low);
                }
            }
            if self.low[node] == self.index[node] {
                let mut component = Vec::new();
                while let Some(top) = self.stack.pop() {
                    self.on_stack.remove(&top);
                    let done = top == *node;
                    component.push(top);
                    if done {
                        break;
                    }
                }
                self.components.push(component);
            }
        }
    }

    let mut tarjan = Tarjan {
        edges: &edges,
        index: HashMap::new(),
        low: HashMap::new(),
        on_stack: HashSet::new(),
        stack: Vec::new(),
        components: Vec::new(),
    };
    let mut nodes: Vec<&Node2> = edges.keys().collect();
    nodes.sort();
    for node in nodes {
        if !tarjan.index.contains_key(node) {
            tarjan.visit(node);
        }
    }

    let mut cycles = HashMap::new();
    for component in tarjan.components {
        let looped = component.len() > 1
            || edges
                .get(&component[0])
                .is_some_and(|next| next.contains(&component[0]));
        if !looped {
            continue;
        }
        let mut members: Vec<String> = component.iter().map(|n| names[n].clone()).collect();
        members.sort();
        members.dedup();
        for node in &component {
            let own = &names[node];
            let others: Vec<&str> = members
                .iter()
                .map(String::as_str)
                .filter(|m| m != own)
                .collect();
            let message = if others.is_empty() {
                format!("{own} refers to itself")
            } else {
                format!("{own} refers to itself through {}", others.join(", "))
            };
            cycles.insert(node.clone(), message);
        }
    }
    cycles
}

// ---------------------------------------------------------------------------------------------
// Evaluation

/// A parsed formula, shared by every cell of its property.
type ParsedExpr = Rc<Result<Expr>>;

/// The state every evaluator of one workspace shares: the pages the rollups and reverse relations
/// read, the caches, and the property being evaluated (to stop a cycle that no static check sees).
struct Shared<'a> {
    state: Option<&'a WorkspaceState>,
    /// The database the caller evaluates, with the definition the caller holds, which may be newer
    /// than the page of the state.
    home: Option<(String, &'a DatabaseDef)>,
    today: Option<Moment>,
    resolver: Option<Resolver<'a>>,
    parsed: RefCell<HashMap<(String, String), ParsedExpr>>,
    values: RefCell<HashMap<CellKey, Result<Value>>>,
    cells: RefCell<HashMap<CellKey, Result<PropValue>>>,
    stack: RefCell<Vec<Node2>>,
    cycles: RefCell<Option<Rc<HashMap<Node2, String>>>>,
}

/// (database id, row id, property id)
type CellKey = (String, String, String);
/// (database id, property id)
type Node2 = (String, String);

/// Evaluates the computed properties of one database over one workspace: formulas, rollups
/// and reverse relations, in one context keyed by (database, row, property). Parsing is done once
/// per property and every cell once per context.
///
/// Without a workspace (`new`) rollups and reverse relations are empty. A cycle of (database,
/// property) pairs, through formulas that read each other or rollups that read rollups, is an error
/// in every cell on it, found from the definitions before any row is read, and a cycle that only
/// the data makes (`prop(` with a computed name, a relation without a database) is caught when it is
/// entered.
pub struct Formulas<'a> {
    database: &'a DatabaseDef,
    db_id: String,
    shared: Rc<Shared<'a>>,
}

enum Unit {
    Years,
    Quarters,
    Months,
    Weeks,
    Days,
    Hours,
    Minutes,
}

fn row_time(ms: f64) -> Value {
    Value::Date(DateValue {
        start: Moment::from_millis(ms),
        end: None,
    })
}

impl<'a> Formulas<'a> {
    /// `today` is `YYYY-MM-DD`, optionally with `THH:MM` for `now()`; anything else leaves
    /// `today()` and `now()` as errors.
    pub fn new(database: &'a DatabaseDef, today: &str) -> Self {
        Formulas {
            database,
            db_id: String::new(),
            shared: Rc::new(Shared {
                state: None,
                home: None,
                today: parse_moment(today),
                resolver: None,
                parsed: RefCell::new(HashMap::new()),
                values: RefCell::new(HashMap::new()),
                cells: RefCell::new(HashMap::new()),
                stack: RefCell::new(Vec::new()),
                cycles: RefCell::new(None),
            }),
        }
    }

    /// The rows of database `database_id`, whose definition is `database`, over the pages of
    /// `state`: rollups and reverse relations read the other rows from it.
    pub fn in_workspace(
        state: &'a WorkspaceState,
        database_id: &str,
        database: &'a DatabaseDef,
        today: &str,
    ) -> Self {
        Formulas {
            database,
            db_id: database_id.to_string(),
            shared: Rc::new(Shared {
                state: Some(state),
                home: Some((database_id.to_string(), database)),
                today: parse_moment(today),
                resolver: Some(Resolver::new(state)),
                parsed: RefCell::new(HashMap::new()),
                values: RefCell::new(HashMap::new()),
                cells: RefCell::new(HashMap::new()),
                stack: RefCell::new(Vec::new()),
                cycles: RefCell::new(None),
            }),
        }
    }

    pub fn today(&self) -> Option<Moment> {
        self.shared.today
    }

    pub fn database_id(&self) -> &str {
        &self.db_id
    }

    /// The definition of the database this context evaluates.
    pub fn definition(&self) -> &'a DatabaseDef {
        self.database
    }

    /// The definition of a database: the caller's own for the database it evaluates, else the one
    /// on its page.
    fn def_of(&self, id: &str) -> Option<&'a DatabaseDef> {
        if let Some((home, def)) = &self.shared.home
            && home == id
        {
            return Some(def);
        }
        self.shared.state?.pages.get(id)?.database.as_ref()
    }

    fn for_database(&self, id: &str, database: &'a DatabaseDef) -> Formulas<'a> {
        Formulas {
            database,
            db_id: id.to_string(),
            shared: self.shared.clone(),
        }
    }

    fn node(&self, prop: &PropDef) -> Node2 {
        (self.db_id.clone(), prop.id.clone())
    }

    fn parsed(&self, prop: &PropDef) -> Rc<Result<Expr>> {
        let key = self.node(prop);
        if let Some(found) = self.shared.parsed.borrow().get(&key) {
            return found.clone();
        }
        let parsed = Rc::new(
            match prop.formula.as_deref().filter(|f| !f.trim().is_empty()) {
                Some(src) => parse(src),
                None => err(0, "The formula is empty"),
            },
        );
        self.shared.parsed.borrow_mut().insert(key, parsed.clone());
        parsed
    }

    /// The cycles among the computed properties of the workspace, each member with its message.
    fn cycles(&self) -> Rc<HashMap<Node2, String>> {
        if let Some(found) = self.shared.cycles.borrow().as_ref() {
            return found.clone();
        }
        let mut databases: Vec<(String, &'a DatabaseDef)> = Vec::new();
        if let Some(state) = self.shared.state {
            for (id, page) in &state.pages {
                if let Some(def) = self.def_of(id).filter(|_| page.database.is_some()) {
                    databases.push((id.clone(), def));
                }
            }
        }
        if !databases.iter().any(|(id, _)| *id == self.db_id) {
            databases.push((self.db_id.clone(), self.database));
        }
        let found = Rc::new(find_cycles(&databases, &|id| self.def_of(id)));
        *self.shared.cycles.borrow_mut() = Some(found.clone());
        found
    }

    fn cycle_error(&self, prop: &PropDef) -> Result<()> {
        if let Some(message) = self.cycles().get(&self.node(prop)) {
            return err(0, message.clone());
        }
        if self.shared.stack.borrow().contains(&self.node(prop)) {
            return err(0, format!("{} refers to itself", prop.name));
        }
        Ok(())
    }

    /// The value of a formula property in `row`. In a workspace context a cell is computed once per
    /// (database, row id, property), so the rows given must not change during its life; without a
    /// workspace nothing is kept.
    pub fn value(&self, row: &PageMeta, prop: &PropDef) -> Result<Value> {
        if self.shared.state.is_none() {
            return self.formula_value(row, prop);
        }
        let key = (self.db_id.clone(), row.id.clone(), prop.id.clone());
        if let Some(found) = self.shared.values.borrow().get(&key) {
            return found.clone();
        }
        let value = self.formula_value(row, prop);
        self.shared.values.borrow_mut().insert(key, value.clone());
        value
    }

    fn formula_value(&self, row: &PageMeta, prop: &PropDef) -> Result<Value> {
        self.cycle_error(prop)?;
        let parsed = self.parsed(prop);
        let expr = match parsed.as_ref() {
            Ok(expr) => expr,
            Err(e) => return Err(e.clone()),
        };
        self.shared.stack.borrow_mut().push(self.node(prop));
        let value = self.eval(row, expr);
        self.shared.stack.borrow_mut().pop();
        value
    }

    /// The value of a computed or stored property in `row`, as filters, sorts, calculations and
    /// the editor read it: a formula, a rollup or a reverse relation is computed, created and edited
    /// are the row's times in milliseconds, a button is empty, anything else is the stored value.
    /// A reverse relation gives the link texts of the rows that link to `row` (`relation::link_target`).
    pub fn computed(&self, row: &PageMeta, prop: &PropDef) -> Result<PropValue> {
        match prop.kind {
            PropType::Formula => self.value(row, prop).map(|v| v.to_prop()),
            PropType::Rollup => self.cached_related(row, prop),
            PropType::Relation if is_reverse_relation(prop) => self.cached_related(row, prop),
            PropType::Created => Ok(PropValue::Number(row.created_at)),
            PropType::Edited => Ok(PropValue::Number(row.updated_at)),
            PropType::Button => Ok(PropValue::Null),
            _ => Ok(row
                .properties
                .get(&prop.id)
                .cloned()
                .unwrap_or(PropValue::Null)),
        }
    }

    fn cached_related(&self, row: &PageMeta, prop: &PropDef) -> Result<PropValue> {
        if self.shared.state.is_none() {
            return self.related_value(row, prop);
        }
        let key = (self.db_id.clone(), row.id.clone(), prop.id.clone());
        if let Some(found) = self.shared.cells.borrow().get(&key) {
            return found.clone();
        }
        let value = self.related_value(row, prop);
        self.shared.cells.borrow_mut().insert(key, value.clone());
        value
    }

    fn related_value(&self, row: &PageMeta, prop: &PropDef) -> Result<PropValue> {
        self.cycle_error(prop)?;
        self.shared.stack.borrow_mut().push(self.node(prop));
        let value = if prop.kind == PropType::Rollup {
            self.rollup(row, prop)
        } else {
            self.reverse(row, prop)
        };
        self.shared.stack.borrow_mut().pop();
        value
    }

    /// The ids of the rows a relation property of `row` leads to: the links it holds, resolved, or for
    /// a reverse relation the rows of the source database that link to `row`.
    fn related_ids(&self, row: &PageMeta, relation: &PropDef) -> Result<Vec<String>> {
        let Some(resolver) = &self.shared.resolver else {
            return Ok(Vec::new());
        };
        let Some(def) = &relation.relation else {
            return Ok(resolver.targets(row, relation));
        };
        let Some(forward) = &def.reverse_of else {
            return Ok(resolver.targets(row, relation));
        };
        let Some(source) = def.database.as_deref() else {
            return err(
                0,
                format!("{} does not say which database it mirrors", relation.name),
            );
        };
        let Some(source_def) = self.def_of(source) else {
            return err(0, format!("The database {} mirrors is gone", relation.name));
        };
        let Some(forward) = source_def
            .properties
            .iter()
            .find(|p| p.id == *forward && p.kind == PropType::Relation && !is_reverse_relation(p))
        else {
            return err(0, format!("The property {} mirrors is gone", relation.name));
        };
        Ok(resolver.reverse(source, forward, &row.id))
    }

    fn reverse(&self, row: &PageMeta, prop: &PropDef) -> Result<PropValue> {
        let Some(resolver) = &self.shared.resolver else {
            return Ok(PropValue::Null);
        };
        let ids = self.related_ids(row, prop)?;
        let links: Vec<String> = ids
            .iter()
            .filter_map(|id| resolver.link_target(prop, id))
            .collect();
        Ok(if links.is_empty() {
            PropValue::Null
        } else {
            PropValue::List(links)
        })
    }

    fn rollup(&self, row: &PageMeta, prop: &PropDef) -> Result<PropValue> {
        let Some(def) = &prop.rollup else {
            return err(0, "The rollup has no relation, property and function");
        };
        let Some(state) = self.shared.state else {
            return Ok(PropValue::Null);
        };
        let Some(relation) = self
            .database
            .properties
            .iter()
            .find(|p| p.id == def.relation && p.kind == PropType::Relation)
        else {
            return err(0, "The relation property of this rollup is gone");
        };
        let ids = self.related_ids(row, relation)?;
        let declared = relation
            .relation
            .as_ref()
            .and_then(|r| r.database.as_deref());
        let on_title = def.property == crate::database::TITLE_PROP;
        let mut source: Option<&'a PropDef> = declared
            .and_then(|d| self.def_of(d))
            .and_then(|d| d.properties.iter().find(|p| p.id == def.property))
            .filter(|_| !on_title);
        let mut cells = Vec::with_capacity(ids.len());
        for id in &ids {
            let Some(target) = state.pages.get(id) else {
                continue;
            };
            if on_title {
                cells.push(PropValue::Text(target.display_title().to_string()));
                continue;
            }
            let target_db = declared
                .map(str::to_owned)
                .or_else(|| target.parent_id.clone());
            let target_prop = target_db.as_deref().and_then(|d| {
                let tdef = self.def_of(d)?;
                let p = tdef.properties.iter().find(|p| p.id == def.property)?;
                Some((d.to_string(), tdef, p))
            });
            match target_prop {
                Some((tdb, tdef, p)) => {
                    source = source.or(Some(p));
                    cells.push(self.for_database(&tdb, tdef).computed(target, p)?);
                }
                None => cells.push(PropValue::Null),
            }
        }
        let kind = if on_title {
            Some("title".to_string())
        } else {
            source.map(|p| crate::database::result_type(p).to_string())
        };
        aggregate::aggregate(&def.function, kind.as_deref(), source, &cells)
            .map_err(|message| FormulaError { message, at: 0 })
    }

    /// A cell as filters, sorts and groups read it: a formula, a rollup and a reverse relation are
    /// computed (an error reads as empty), everything else is the row's stored value.
    pub fn cell(&self, row: &PageMeta, prop_id: &str) -> PropValue {
        match self.database.properties.iter().find(|p| {
            p.id == prop_id
                && (p.kind == PropType::Formula
                    || p.kind == PropType::Rollup
                    || is_reverse_relation(p))
        }) {
            Some(prop) => self.computed(row, prop).unwrap_or(PropValue::Null),
            None => crate::database::value_of(row, prop_id, Some(self.database)),
        }
    }

    fn prop_value(&self, row: &PageMeta, name: &str, at: usize) -> Result<Value> {
        let Some(prop) = find_prop(self.database, name) else {
            if is_title_name(name) {
                return Ok(Value::Text(row.display_title().into()));
            }
            return err(at, format!("There is no property named {name}"));
        };
        let stored = row.properties.get(&prop.id).unwrap_or(&PropValue::Null);
        Ok(match prop.kind {
            PropType::Formula => return self.value(row, prop),
            PropType::Rollup => {
                let cell = self.computed(row, prop)?;
                let date = prop
                    .rollup
                    .as_ref()
                    .is_some_and(|r| aggregate::result_kind(&r.function) == "date");
                match cell {
                    PropValue::Null => Value::Empty,
                    PropValue::Number(n) => Value::Number(n),
                    PropValue::Bool(b) => Value::Bool(b),
                    PropValue::Text(t) if date => {
                        DateValue::parse(&t).map_or_else(|| Value::Text(t.clone()), Value::Date)
                    }
                    PropValue::Text(t) => Value::Text(t),
                    PropValue::List(items) => Value::Text(items.join(", ")),
                }
            }
            PropType::Relation if is_reverse_relation(prop) => match self.computed(row, prop)? {
                PropValue::List(items) if !items.is_empty() => Value::Text(items.join(", ")),
                _ => Value::Empty,
            },
            PropType::Button => Value::Empty,
            PropType::Created => row_time(row.created_at),
            PropType::Edited => row_time(row.updated_at),
            PropType::Checkbox => Value::Bool(*stored == PropValue::Bool(true)),
            PropType::Number => match stored {
                PropValue::Number(n) => Value::Number(*n),
                PropValue::Text(t) => t.trim().parse().map_or(Value::Empty, Value::Number),
                _ => Value::Empty,
            },
            PropType::Date => match stored {
                PropValue::Text(t) if !t.is_empty() => {
                    DateValue::parse(t).map_or_else(|| Value::Text(t.clone()), Value::Date)
                }
                _ => Value::Empty,
            },
            PropType::Select => match stored {
                PropValue::Text(id) => prop
                    .options
                    .iter()
                    .find(|o| &o.id == id)
                    .map_or(Value::Empty, |o| Value::Text(o.name.clone())),
                _ => Value::Empty,
            },
            PropType::MultiSelect | PropType::Relation => match stored {
                PropValue::List(items) if !items.is_empty() => {
                    let names: Vec<&str> = items
                        .iter()
                        .map(|id| {
                            prop.options
                                .iter()
                                .find(|o| &o.id == id)
                                .map_or(id.as_str(), |o| o.name.as_str())
                        })
                        .collect();
                    Value::Text(names.join(", "))
                }
                _ => Value::Empty,
            },
            PropType::Text | PropType::Url | PropType::Id => match stored {
                PropValue::Text(t) if !t.is_empty() => Value::Text(t.clone()),
                PropValue::Number(n) => Value::Text(n.to_string()),
                _ => Value::Empty,
            },
        })
    }

    fn eval(&self, row: &PageMeta, expr: &Expr) -> Result<Value> {
        match &expr.node {
            Node::Num(n) => Ok(Value::Number(*n)),
            Node::Str(s) => Ok(Value::Text(s.clone())),
            Node::Bool(b) => Ok(Value::Bool(*b)),
            Node::Neg(inner) => {
                let n = self.number(row, inner)?;
                Ok(Value::Number(-n))
            }
            Node::Binary(op, l, r) => {
                let (a, b) = (self.eval(row, l)?, self.eval(row, r)?);
                self.binary(op, a, b, expr.at)
            }
            Node::Call(name, args) => self.call(row, name, args, expr.at),
        }
    }

    fn number(&self, row: &PageMeta, expr: &Expr) -> Result<f64> {
        match self.eval(row, expr)? {
            Value::Number(n) => Ok(n),
            Value::Empty => Ok(0.0),
            other => err(
                expr.at,
                format!("Expected a number but got {}", other.kind()),
            ),
        }
    }

    fn text(&self, row: &PageMeta, expr: &Expr) -> Result<String> {
        match self.eval(row, expr)? {
            Value::Text(s) => Ok(s),
            Value::Empty => Ok(String::new()),
            other => err(expr.at, format!("Expected text but got {}", other.kind())),
        }
    }

    fn date(&self, row: &PageMeta, expr: &Expr) -> Result<Option<DateValue>> {
        match self.eval(row, expr)? {
            Value::Date(d) => Ok(Some(d)),
            Value::Empty => Ok(None),
            other => err(expr.at, format!("Expected a date but got {}", other.kind())),
        }
    }

    fn binary(&self, op: &str, a: Value, b: Value, at: usize) -> Result<Value> {
        match op {
            "+" => match (&a, &b) {
                (Value::Text(_), _) | (_, Value::Text(_)) => {
                    Ok(Value::Text(format!("{}{}", a.display(), b.display())))
                }
                _ => Ok(Value::Number(Self::arith(&a, at)? + Self::arith(&b, at)?)),
            },
            "-" | "*" | "/" | "%" => {
                let (x, y) = (Self::arith(&a, at)?, Self::arith(&b, at)?);
                if (op == "/" || op == "%") && y == 0.0 {
                    return err(at, "Division by zero");
                }
                let n = match op {
                    "-" => x - y,
                    "*" => x * y,
                    "/" => x / y,
                    _ => x % y,
                };
                if n.is_finite() {
                    Ok(Value::Number(n))
                } else {
                    err(at, "The result is not a finite number")
                }
            }
            "==" => Ok(Value::Bool(equal(&a, &b))),
            "!=" => Ok(Value::Bool(!equal(&a, &b))),
            _ => {
                if matches!(a, Value::Empty) || matches!(b, Value::Empty) {
                    return Ok(Value::Bool(false));
                }
                let ord = match (&a, &b) {
                    (Value::Number(x), Value::Number(y)) => x.partial_cmp(y),
                    (Value::Text(x), Value::Text(y)) => Some(x.cmp(y)),
                    (Value::Bool(x), Value::Bool(y)) => Some(x.cmp(y)),
                    (Value::Date(x), Value::Date(y)) => Some(x.start.compare(y.start)),
                    _ => {
                        return err(at, format!("Cannot compare {} with {}", a.kind(), b.kind()));
                    }
                };
                Ok(Value::Bool(match (op, ord) {
                    (_, None) => false,
                    ("<", Some(o)) => o == Ordering::Less,
                    ("<=", Some(o)) => o != Ordering::Greater,
                    (">", Some(o)) => o == Ordering::Greater,
                    (_, Some(o)) => o != Ordering::Less,
                }))
            }
        }
    }

    fn arith(v: &Value, at: usize) -> Result<f64> {
        match v {
            Value::Number(n) => Ok(*n),
            Value::Empty => Ok(0.0),
            other => err(at, format!("Expected a number but got {}", other.kind())),
        }
    }

    fn unit(&self, row: &PageMeta, expr: &Expr) -> Result<Unit> {
        let name = self.text(row, expr)?;
        let lower = name.to_lowercase();
        Ok(match lower.strip_suffix('s').unwrap_or(&lower) {
            "year" => Unit::Years,
            "quarter" => Unit::Quarters,
            "month" => Unit::Months,
            "week" => Unit::Weeks,
            "day" => Unit::Days,
            "hour" => Unit::Hours,
            "minute" => Unit::Minutes,
            _ => {
                return err(
                    expr.at,
                    format!(
                        "Unknown unit {name}; use years, quarters, months, weeks, days, hours or minutes"
                    ),
                );
            }
        })
    }

    fn shift(m: Moment, amount: i64, unit: &Unit) -> Option<Moment> {
        match unit {
            Unit::Years => amount.checked_mul(12).and_then(|n| m.add_months(n)),
            Unit::Quarters => amount.checked_mul(3).and_then(|n| m.add_months(n)),
            Unit::Months => m.add_months(amount),
            Unit::Weeks => amount.checked_mul(7).and_then(|n| m.add_days(n)),
            Unit::Days => m.add_days(amount),
            Unit::Hours => amount.checked_mul(60).and_then(|n| m.add_minutes(n)),
            Unit::Minutes => m.add_minutes(amount),
        }
    }

    /// `a - b` in whole units, truncated toward zero.
    fn between(a: Moment, b: Moment, unit: &Unit) -> i64 {
        let minutes = a.total() - b.total();
        let months = || {
            let (da, db) = (Date::from_days(a.days), Date::from_days(b.days));
            let k = (i64::from(da.year) * 12 + i64::from(da.month))
                - (i64::from(db.year) * 12 + i64::from(db.month));
            let tail = |m: Moment, d: Date| (d.day, m.minute.unwrap_or(0));
            let (ta, tb) = (tail(a, da), tail(b, db));
            if k > 0 && ta < tb {
                k - 1
            } else if k < 0 && ta > tb {
                k + 1
            } else {
                k
            }
        };
        match unit {
            Unit::Minutes => minutes,
            Unit::Hours => minutes / 60,
            Unit::Days => minutes / MINUTES_PER_DAY,
            Unit::Weeks => minutes / (7 * MINUTES_PER_DAY),
            Unit::Months => months(),
            Unit::Quarters => months() / 3,
            Unit::Years => months() / 12,
        }
    }

    fn call(&self, row: &PageMeta, name: &str, args: &[Expr], at: usize) -> Result<Value> {
        check_call(name, args, at)?;
        match name {
            "prop" => {
                let property = self.text(row, &args[0])?;
                self.prop_value(row, &property, args[0].at)
            }
            "if" => {
                if self.eval(row, &args[0])?.truthy() {
                    self.eval(row, &args[1])
                } else if let Some(other) = args.get(2) {
                    self.eval(row, other)
                } else {
                    Ok(Value::Empty)
                }
            }
            "ifs" => {
                let mut i = 0;
                while i + 1 < args.len() {
                    if self.eval(row, &args[i])?.truthy() {
                        return self.eval(row, &args[i + 1]);
                    }
                    i += 2;
                }
                match args.get(i) {
                    Some(other) => self.eval(row, other),
                    None => Ok(Value::Empty),
                }
            }
            "and" => {
                for arg in args {
                    if !self.eval(row, arg)?.truthy() {
                        return Ok(Value::Bool(false));
                    }
                }
                Ok(Value::Bool(true))
            }
            "or" => {
                for arg in args {
                    if self.eval(row, arg)?.truthy() {
                        return Ok(Value::Bool(true));
                    }
                }
                Ok(Value::Bool(false))
            }
            "not" => Ok(Value::Bool(!self.eval(row, &args[0])?.truthy())),
            "empty" => Ok(Value::Bool(self.eval(row, &args[0])?.is_empty())),
            "length" => Ok(Value::Number(
                self.text(row, &args[0])?.chars().count() as f64
            )),
            "concat" => {
                let mut out = String::new();
                for arg in args {
                    out.push_str(&self.eval(row, arg)?.display());
                }
                Ok(Value::Text(out))
            }
            "format" => Ok(Value::Text(self.eval(row, &args[0])?.display())),
            "contains" => {
                let (text, part) = (self.text(row, &args[0])?, self.text(row, &args[1])?);
                Ok(Value::Bool(text.contains(&part)))
            }
            "lower" => Ok(Value::Text(self.text(row, &args[0])?.to_lowercase())),
            "upper" => Ok(Value::Text(self.text(row, &args[0])?.to_uppercase())),
            "replace" | "replaceAll" | "test" => {
                let text = self.text(row, &args[0])?;
                let pattern = self.text(row, &args[1])?;
                let regex = Regex::new(&pattern)
                    .or_else(|e| err(args[1].at, format!("Invalid regular expression: {e}")))?;
                if name == "test" {
                    return Ok(Value::Bool(regex.is_match(&text)));
                }
                let with = self.text(row, &args[2])?;
                let out = if name == "replace" {
                    regex.replace(&text, with.as_str())
                } else {
                    regex.replace_all(&text, with.as_str())
                };
                Ok(Value::Text(out.into_owned()))
            }
            "round" | "floor" | "ceil" | "abs" => {
                let n = self.number(row, &args[0])?;
                Ok(Value::Number(match name {
                    "round" => n.round(),
                    "floor" => n.floor(),
                    "ceil" => n.ceil(),
                    _ => n.abs(),
                }))
            }
            "min" | "max" => {
                let mut out: Option<f64> = None;
                for arg in args {
                    let n = self.number(row, arg)?;
                    out = Some(match out {
                        None => n,
                        Some(o) if name == "min" => o.min(n),
                        Some(o) => o.max(n),
                    });
                }
                Ok(Value::Number(out.unwrap_or(0.0)))
            }
            "toNumber" => match self.eval(row, &args[0])? {
                Value::Number(n) => Ok(Value::Number(n)),
                Value::Empty => Ok(Value::Number(0.0)),
                Value::Bool(b) => Ok(Value::Number(f64::from(u8::from(b)))),
                Value::Text(t) => t
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .map(Value::Number)
                    .map_or_else(
                        || err(args[0].at, format!("Cannot turn {t} into a number")),
                        Ok,
                    ),
                Value::Date(d) => Ok(Value::Number(
                    (d.start.days * MS_PER_DAY + i64::from(d.start.minute.unwrap_or(0)) * 60_000)
                        as f64,
                )),
            },
            "now" | "today" => match self.shared.today {
                Some(m) if name == "now" => Ok(Value::Date(DateValue {
                    start: Moment {
                        days: m.days,
                        minute: Some(m.minute.unwrap_or(0)),
                    },
                    end: None,
                })),
                Some(m) => Ok(Value::Date(DateValue {
                    start: Moment::day(m.days),
                    end: None,
                })),
                None => err(
                    at,
                    format!("{name}() needs the local date, which was not given"),
                ),
            },
            "dateStart" | "dateEnd" => Ok(match self.date(row, &args[0])? {
                None => Value::Empty,
                Some(d) => Value::Date(DateValue {
                    start: if name == "dateEnd" {
                        d.end.unwrap_or(d.start)
                    } else {
                        d.start
                    },
                    end: None,
                }),
            }),
            "dateAdd" | "dateSubtract" => {
                let date = self.date(row, &args[0])?;
                let amount = self.number(row, &args[1])?.trunc() as i64;
                let unit = self.unit(row, &args[2])?;
                let amount = if name == "dateSubtract" {
                    amount.checked_neg().ok_or(FormulaError {
                        message: "The date is out of range".into(),
                        at: args[1].at,
                    })?
                } else {
                    amount
                };
                match date {
                    None => Ok(Value::Empty),
                    Some(d) => {
                        let out_of_range = || FormulaError {
                            message: "The date is out of range".into(),
                            at: args[1].at,
                        };
                        let start = Self::shift(d.start, amount, &unit).ok_or_else(out_of_range)?;
                        let end = d
                            .end
                            .map(|e| Self::shift(e, amount, &unit).ok_or_else(out_of_range))
                            .transpose()?;
                        Ok(Value::Date(DateValue { start, end }))
                    }
                }
            }
            "dateBetween" => {
                let (a, b) = (self.date(row, &args[0])?, self.date(row, &args[1])?);
                let unit = self.unit(row, &args[2])?;
                Ok(match (a, b) {
                    (Some(a), Some(b)) => {
                        Value::Number(Self::between(a.start, b.start, &unit) as f64)
                    }
                    _ => Value::Empty,
                })
            }
            "formatDate" => {
                let date = self.date(row, &args[0])?;
                let pattern = self.text(row, &args[1])?;
                Ok(match date {
                    None => Value::Empty,
                    Some(d) => Value::Text(format_moment(d.start, &pattern)),
                })
            }
            _ => err(at, format!("Unknown function {name}")),
        }
    }
}

fn equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x == y,
        (Value::Text(x), Value::Text(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Date(x), Value::Date(y)) => {
            x.start.compare(y.start) == Ordering::Equal
                && match (x.end, y.end) {
                    (None, None) => true,
                    (Some(x), Some(y)) => x.compare(y) == Ordering::Equal,
                    _ => false,
                }
        }
        _ => a.is_empty() && b.is_empty(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SelectOption;

    const TODAY: &str = "2026-11-15T09:30";

    fn prop(id: &str, name: &str, kind: PropType) -> PropDef {
        PropDef {
            id: id.into(),
            name: name.into(),
            kind,
            ..PropDef::default()
        }
    }

    fn select(id: &str, name: &str, options: &[&str]) -> PropDef {
        PropDef {
            options: options
                .iter()
                .map(|o| SelectOption {
                    id: format!("{id}-{o}"),
                    name: (*o).into(),
                    color: "gray".into(),
                })
                .collect(),
            ..prop(id, name, PropType::Select)
        }
    }

    fn database(formulas: &[(&str, &str)]) -> DatabaseDef {
        let mut properties = vec![
            prop("n", "Score", PropType::Number),
            select("s", "Status", &["Applied", "Rejected", "Archived"]),
            prop("d", "Due", PropType::Date),
            prop("r", "Span", PropType::Date),
            prop("e", "Edge", PropType::Date),
            prop("c", "Done", PropType::Checkbox),
            PropDef {
                options: ["Rust", "Go"]
                    .iter()
                    .map(|o| SelectOption {
                        id: format!("m-{o}"),
                        name: (*o).into(),
                        color: "gray".into(),
                    })
                    .collect(),
                ..prop("m", "Tags", PropType::MultiSelect)
            },
            prop("x", "Note", PropType::Text),
            prop("cr", "Made", PropType::Created),
            prop("ed", "Touched", PropType::Edited),
        ];
        for (id, formula) in formulas {
            properties.push(PropDef {
                formula: Some((*formula).into()),
                ..prop(id, id, PropType::Formula)
            });
        }
        DatabaseDef {
            properties,
            ..DatabaseDef::default()
        }
    }

    fn ms(year: i32, month: u32, day: u32, hour: i64, minute: i64) -> f64 {
        (Date::new(year, month, day).days() * MS_PER_DAY + (hour * 60 + minute) * 60_000) as f64
    }

    fn full_row() -> PageMeta {
        let mut row = PageMeta::new("r1".into(), Some("db".into()), "Db/Acme.md".into());
        row.title = "Acme".into();
        row.created_at = ms(2026, 11, 1, 8, 15);
        row.updated_at = ms(2026, 11, 12, 18, 45);
        for (id, value) in [
            ("n", PropValue::Number(3.0)),
            ("s", PropValue::Text("s-Applied".into())),
            ("d", PropValue::Text("2026-11-10".into())),
            ("r", PropValue::Text("2026-11-10/2026-11-20".into())),
            ("e", PropValue::Text("2026-01-31".into())),
            ("c", PropValue::Bool(true)),
            ("m", PropValue::List(vec!["m-Rust".into(), "m-Go".into()])),
            ("x", PropValue::Text("Hello, World".into())),
        ] {
            row.properties.insert(id.into(), value);
        }
        row
    }

    fn blank_row() -> PageMeta {
        PageMeta::new("r2".into(), Some("db".into()), "Db/Blank.md".into())
    }

    fn eval_on(row: &PageMeta, expr: &str) -> Result<PropValue> {
        let database = database(&[("f", expr)]);
        let fx = Formulas::new(&database, TODAY);
        let prop = database.properties.last().unwrap();
        fx.value(row, prop).map(|v| v.to_prop())
    }

    fn n(v: f64) -> PropValue {
        PropValue::Number(v)
    }

    fn t(v: &str) -> PropValue {
        PropValue::Text(v.into())
    }

    fn b(v: bool) -> PropValue {
        PropValue::Bool(v)
    }

    #[test]
    fn operators_and_precedence() {
        let row = full_row();
        let cases: Vec<(&str, PropValue)> = vec![
            ("1+2*3", n(7.0)),
            ("(1+2)*3", n(9.0)),
            ("10 % 4", n(2.0)),
            ("7 / 2", n(3.5)),
            ("-3 + 5", n(2.0)),
            ("2 - -2", n(4.0)),
            ("2 * 3 + 4 * 5", n(26.0)),
            ("\"a\" + \"b\"", t("ab")),
            ("\"n\" + 1", t("n1")),
            ("1 + \"n\"", t("1n")),
            ("1 + prop(\"Note\")", t("1Hello, World")),
            ("\"x\" == \"x\"", b(true)),
            ("\"x\" == \"y\"", b(false)),
            ("1 != 2", b(true)),
            ("\"b\" > \"a\"", b(true)),
            ("3 >= 3", b(true)),
            ("3 <= 2", b(false)),
            ("1 < 2", b(true)),
            ("1 == \"1\"", b(false)),
            ("1 < 2 and 2 < 3", b(true)),
            ("false or true", b(true)),
            ("true and false or true", b(true)),
            ("not false", b(true)),
            ("not(false)", b(true)),
            ("!true", b(false)),
            ("true && false", b(false)),
            ("true || false", b(true)),
            ("1 + 1 == 2 and 2 * 2 == 4", b(true)),
            ("and(true, 1 > 0, \"a\" == \"a\")", b(true)),
            ("or(false, false)", b(false)),
            ("true", b(true)),
            ("false", b(false)),
        ];
        for (expr, expected) in cases {
            assert_eq!(eval_on(&row, expr), Ok(expected), "{expr}");
        }
    }

    #[test]
    fn logic_functions_and_laziness() {
        let row = full_row();
        let cases: Vec<(&str, PropValue)> = vec![
            ("if(1 > 2, \"a\", \"b\")", t("b")),
            ("if(2 > 1, \"a\", \"b\")", t("a")),
            ("if(false, 1)", PropValue::Null),
            ("ifs(false, \"a\", 1 == 1, \"b\", \"c\")", t("b")),
            ("ifs(false, \"a\", false, \"b\", \"c\")", t("c")),
            ("ifs(false, \"a\", false, \"b\")", PropValue::Null),
            ("empty(\"\")", b(true)),
            ("empty(prop(\"Due\"))", b(false)),
            ("empty(prop(\"Made\"))", b(false)),
            ("empty(0)", b(false)),
            // a branch that is not taken is not evaluated
            ("if(true, 1, 1 / 0)", n(1.0)),
            ("or(true, 1 / 0)", b(true)),
            ("and(false, 1 / 0)", b(false)),
            ("ifs(true, 1, 1 / 0, 2)", n(1.0)),
        ];
        for (expr, expected) in cases {
            assert_eq!(eval_on(&row, expr), Ok(expected), "{expr}");
        }
    }

    #[test]
    fn text_functions() {
        let row = full_row();
        let cases: Vec<(&str, PropValue)> = vec![
            ("length(\"한글ab\")", n(4.0)),
            ("concat(\"a\", 1, true)", t("a1true")),
            ("concat(\"x\")", t("x")),
            ("format(1.5)", t("1.5")),
            ("format(3)", t("3")),
            ("format(true)", t("true")),
            ("format(prop(\"Due\"))", t("2026-11-10")),
            ("contains(\"Hello\", \"ell\")", b(true)),
            ("contains(\"Hello\", \"x\")", b(false)),
            ("contains(\"Hello\", \"hello\")", b(false)),
            ("lower(\"ÀB\")", t("àb")),
            ("upper(\"abc\")", t("ABC")),
            ("replace(\"a-b-c\", \"-\", \"+\")", t("a+b-c")),
            ("replaceAll(\"a-b-c\", \"-\", \"+\")", t("a+b+c")),
            ("test(\"abc123\", \"[0-9]+\")", b(true)),
            ("test(\"abc\", \"^[0-9]+$\")", b(false)),
            (
                r#"replaceAll("2026-11-15", "(\\d+)-(\\d+)-(\\d+)", "$3/$2/$1")"#,
                t("15/11/2026"),
            ),
            ("prop(\"Note\").length()", n(12.0)),
            ("prop(\"Note\").lower().contains(\"hello\")", b(true)),
            ("\"a\\\"b\"", t("a\"b")),
        ];
        for (expr, expected) in cases {
            assert_eq!(eval_on(&row, expr), Ok(expected), "{expr}");
        }
    }

    #[test]
    fn number_functions() {
        let row = full_row();
        let cases: Vec<(&str, PropValue)> = vec![
            ("round(2.5)", n(3.0)),
            ("round(-2.5)", n(-3.0)),
            ("round(2.4)", n(2.0)),
            ("floor(-1.5)", n(-2.0)),
            ("ceil(1.2)", n(2.0)),
            ("abs(-4)", n(4.0)),
            ("min(3, 1, 2)", n(1.0)),
            ("max(3, 1, 2)", n(3.0)),
            ("toNumber(\"12.5\")", n(12.5)),
            ("toNumber(\" 7 \")", n(7.0)),
            ("toNumber(true)", n(1.0)),
            ("toNumber(prop(\"Due\"))", n(ms(2026, 11, 10, 0, 0))),
            ("prop(\"Score\") * 2", n(6.0)),
            ("round(prop(\"Score\") / 2)", n(2.0)),
        ];
        for (expr, expected) in cases {
            assert_eq!(eval_on(&row, expr), Ok(expected), "{expr}");
        }
    }

    #[test]
    fn properties_by_name_and_type() {
        let row = full_row();
        let cases: Vec<(&str, PropValue)> = vec![
            ("prop(\"Status\")", t("Applied")),
            ("prop(\"status\")", t("Applied")),
            ("prop(\"Tags\")", t("Rust, Go")),
            ("prop(\"Done\")", b(true)),
            ("prop(\"Title\")", t("Acme")),
            ("prop(\"name\")", t("Acme")),
            ("prop(\"Note\")", t("Hello, World")),
            ("prop(\"Due\")", t("2026-11-10")),
            ("prop(\"Span\")", t("2026-11-10/2026-11-20")),
            ("prop(\"Made\")", t("2026-11-01T08:15")),
            ("prop(\"Touched\")", t("2026-11-12T18:45")),
            (
                "formatDate(prop(\"Made\"), \"YYYY-MM-DD HH:mm\")",
                t("2026-11-01 08:15"),
            ),
        ];
        for (expr, expected) in cases {
            assert_eq!(eval_on(&row, expr), Ok(expected), "{expr}");
        }
    }

    #[test]
    fn empty_values_follow_the_rules() {
        let row = blank_row();
        let cases: Vec<(&str, PropValue)> = vec![
            ("prop(\"Score\") + 1", n(1.0)),
            ("prop(\"Status\") != \"Rejected\"", b(true)),
            ("prop(\"Status\") == \"Rejected\"", b(false)),
            ("empty(prop(\"Status\"))", b(true)),
            ("empty(prop(\"Note\"))", b(true)),
            ("empty(prop(\"Score\"))", b(true)),
            ("prop(\"Done\")", b(false)),
            ("dateStart(prop(\"Due\"))", PropValue::Null),
            ("dateStart(prop(\"Due\")) <= today()", b(false)),
            ("dateAdd(prop(\"Due\"), 1, \"day\")", PropValue::Null),
            (
                "dateBetween(today(), prop(\"Due\"), \"days\")",
                PropValue::Null,
            ),
            ("formatDate(prop(\"Due\"), \"YYYY\")", PropValue::Null),
            ("prop(\"Note\") + \"!\"", t("!")),
            ("length(prop(\"Note\"))", n(0.0)),
            ("prop(\"Tags\")", PropValue::Null),
        ];
        for (expr, expected) in cases {
            assert_eq!(eval_on(&row, expr), Ok(expected), "{expr}");
        }
    }

    #[test]
    fn an_empty_reverse_id_is_a_stored_relation_not_a_computed_one() {
        let relation = PropDef {
            relation: Some(crate::model::RelationDef {
                database: Some("db".into()),
                reverse_of: Some(String::new()),
                ..Default::default()
            }),
            ..prop("rel", "Rel", PropType::Relation)
        };
        let database = DatabaseDef {
            properties: vec![
                relation,
                PropDef {
                    formula: Some("prop(\"Rel\")".into()),
                    ..prop("f", "Formula", PropType::Formula)
                },
            ],
            ..Default::default()
        };
        let mut row = PageMeta::new("r".into(), Some("db".into()), "db/r.md".into());
        let stored = PropValue::List(vec!["[[X]]".into(), "Y".into()]);
        row.properties.insert("rel".into(), stored.clone());
        let fx = Formulas::new(&database, TODAY);
        assert_eq!(fx.cell(&row, "rel"), stored);
        assert_eq!(
            fx.value(&row, &database.properties[1]).map(|v| v.to_prop()),
            Ok(PropValue::Text("[[X]], Y".into()))
        );
    }

    #[test]
    fn a_date_without_a_time_compares_equal_by_its_day() {
        let row = full_row();
        for (expr, expected) in [
            ("today() == now()", b(true)),
            ("now() == today()", b(true)),
            ("today() != now()", b(false)),
            ("now() == dateStart(now())", b(true)),
            ("dateEnd(now()) == today()", b(true)),
        ] {
            assert_eq!(eval_on(&row, expr), Ok(expected), "{expr}");
        }
    }

    #[test]
    fn date_arithmetic_that_cannot_fit_is_an_error() {
        for expr in [
            "dateAdd(today(), 9223372036854775807, \"days\")",
            "dateAdd(today(), 9223372036854775807, \"weeks\")",
            "dateAdd(today(), 9223372036854775807, \"hours\")",
            "dateAdd(today(), 9223372036854775807, \"years\")",
            "dateAdd(now(), 9223372036854775807, \"minutes\")",
            "dateSubtract(today(), -9223372036854775808, \"days\")",
        ] {
            let error = eval_on(&full_row(), expr).unwrap_err();
            assert!(
                error.message.contains("out of range"),
                "{expr}: {}",
                error.message
            );
        }
        assert_eq!(
            eval_on(&full_row(), "dateAdd(today(), 10000, \"years\")"),
            Ok(t("12026-11-15"))
        );
    }

    #[test]
    fn date_functions() {
        let row = full_row();
        let cases: Vec<(&str, PropValue)> = vec![
            ("today()", t("2026-11-15")),
            ("now()", t("2026-11-15T09:30")),
            ("dateStart(prop(\"Due\"))", t("2026-11-10")),
            ("dateEnd(prop(\"Due\"))", t("2026-11-10")),
            ("dateStart(prop(\"Span\"))", t("2026-11-10")),
            ("dateEnd(prop(\"Span\"))", t("2026-11-20")),
            ("dateAdd(today(), 1, \"months\")", t("2026-12-15")),
            ("dateAdd(today(), 3, \"days\")", t("2026-11-18")),
            ("dateSubtract(today(), 2, \"weeks\")", t("2026-11-01")),
            ("dateAdd(today(), 1, \"years\")", t("2027-11-15")),
            ("dateAdd(today(), 1, \"quarter\")", t("2027-02-15")),
            ("dateAdd(today(), -1, \"month\")", t("2026-10-15")),
            ("dateAdd(prop(\"Edge\"), 1, \"month\")", t("2026-02-28")),
            ("dateAdd(now(), 2, \"hours\")", t("2026-11-15T11:30")),
            ("dateAdd(now(), 15, \"hours\")", t("2026-11-16T00:30")),
            (
                "dateSubtract(now(), 30, \"minutes\")",
                t("2026-11-15T09:00"),
            ),
            (
                "dateAdd(prop(\"Span\"), 1, \"day\")",
                t("2026-11-11/2026-11-21"),
            ),
            ("dateBetween(today(), prop(\"Due\"), \"days\")", n(5.0)),
            ("dateBetween(prop(\"Due\"), today(), \"days\")", n(-5.0)),
            ("dateBetween(today(), prop(\"Due\"), \"weeks\")", n(0.0)),
            ("dateBetween(today(), prop(\"Edge\"), \"months\")", n(9.0)),
            ("dateBetween(prop(\"Edge\"), today(), \"months\")", n(-9.0)),
            ("dateBetween(today(), prop(\"Edge\"), \"years\")", n(0.0)),
            ("dateBetween(today(), prop(\"Edge\"), \"quarters\")", n(3.0)),
            ("dateBetween(now(), today(), \"minutes\")", n(570.0)),
            ("dateBetween(now(), today(), \"hours\")", n(9.0)),
            ("formatDate(today(), \"YYYY/MM/DD\")", t("2026/11/15")),
            (
                "formatDate(today(), \"dddd, MMMM D\")",
                t("Sunday, November 15"),
            ),
            ("formatDate(now(), \"HH:mm\")", t("09:30")),
            ("formatDate(today(), \"MMM d\")", t("Nov 15")),
            ("today() > prop(\"Due\")", b(true)),
            ("prop(\"Due\") == dateStart(prop(\"Due\"))", b(true)),
            ("prop(\"Due\") < prop(\"Span\")", b(false)),
            // a day without a time compares by day
            ("now() >= today()", b(true)),
            ("now() > today()", b(false)),
        ];
        for (expr, expected) in cases {
            assert_eq!(eval_on(&row, expr), Ok(expected), "{expr}");
        }
    }

    #[test]
    fn errors_name_what_failed_and_where() {
        let row = full_row();
        // (formula, a part of the message, position in UTF-16 units)
        let cases: Vec<(&str, &str, usize)> = vec![
            ("1 +", "Unexpected end of the formula", 3),
            ("", "empty", 0),
            ("   ", "empty", 0),
            ("foo(1)", "Unknown function foo", 0),
            ("1 + foo(1)", "Unknown function foo", 4),
            ("if()", "if takes 2 to 3 arguments but got 0", 0),
            ("not(1, 2)", "not takes 1 arguments but got 2", 0),
            ("concat()", "concat takes at least 1", 0),
            ("prop(\"Nope\")", "There is no property named Nope", 5),
            ("1 / 0", "Division by zero", 2),
            ("5 % 0", "Division by zero", 2),
            ("\"a\" - 1", "Expected a number but got text", 4),
            ("1 < \"a\"", "Cannot compare number with text", 2),
            ("\"abc", "not closed", 0),
            ("1 = 2", "Use ==", 2),
            ("(1 + 2", "Expected )", 6),
            ("1 2", "Unexpected 2", 2),
            ("1 +* 2", "Unexpected *", 3),
            ("abc", "Unknown name abc", 0),
            ("1 $ 2", "Unexpected character $", 2),
            ("length(1)", "Expected text but got number", 7),
            ("round(\"a\")", "Expected a number but got text", 6),
            ("dateStart(1)", "Expected a date but got number", 10),
            (
                "dateAdd(today(), 1, \"fortnights\")",
                "Unknown unit fortnights",
                20,
            ),
            ("test(\"a\", \"(\")", "Invalid regular expression", 10),
            ("toNumber(\"abc\")", "Cannot turn abc into a number", 9),
            ("if(true, 1,", "Unexpected end of the formula", 11),
            ("f(1 2)", "Expected , or )", 4),
            ("prop(\"Note\").", "Expected a function name", 13),
            // positions count UTF-16 units: the emoji is two
            ("\"😀\" + foo", "Unknown name foo", 7),
            ("concat(\"한글\", foo)", "Unknown name foo", 13),
        ];
        for (expr, part, at) in cases {
            let error = eval_on(&row, expr).expect_err(expr);
            assert!(error.message.contains(part), "{expr}: {}", error.message);
            assert_eq!(error.at, at, "{expr}: {}", error.message);
        }
    }

    #[test]
    fn today_is_an_error_when_the_caller_gave_none() {
        let database = database(&[("f", "today()")]);
        let fx = Formulas::new(&database, "");
        let error = fx
            .value(&full_row(), database.properties.last().unwrap())
            .unwrap_err();
        assert!(error.message.contains("local date"), "{}", error.message);
    }

    #[test]
    fn formulas_may_use_formulas_but_not_themselves() {
        let chain = database(&[("a", "prop(\"b\") + 1"), ("b", "prop(\"Score\") * 10")]);
        let fx = Formulas::new(&chain, TODAY);
        let a = chain.properties.iter().find(|p| p.id == "a").unwrap();
        assert_eq!(fx.value(&full_row(), a), Ok(Value::Number(31.0)));

        let circle = database(&[("a", "prop(\"b\")"), ("b", "prop(\"a\")")]);
        let fx = Formulas::new(&circle, TODAY);
        let a = circle.properties.iter().find(|p| p.id == "a").unwrap();
        let error = fx.value(&full_row(), a).unwrap_err();
        assert!(
            error.message.contains("refers to itself"),
            "{}",
            error.message
        );
        // the stack is clean afterwards: the other property fails the same way, not differently
        assert!(fx.value(&full_row(), a).is_err());
    }

    #[test]
    fn the_trackers_follow_up_formula() {
        let formula = r#"and(not(empty(prop("Next Action Date"))), dateStart(prop("Next Action Date")) <= today(), prop("Status") != "Rejected", prop("Status") != "Archived")"#;
        let database = DatabaseDef {
            properties: vec![
                prop("d", "Next Action Date", PropType::Date),
                select("s", "Status", &["Applied", "Rejected", "Archived"]),
                PropDef {
                    formula: Some(formula.into()),
                    result: Some("checkbox".into()),
                    ..prop("f", "Follow-up Due", PropType::Formula)
                },
            ],
            ..DatabaseDef::default()
        };
        assert_eq!(check(formula, &database), Ok(()));
        let fx = Formulas::new(&database, "2026-11-15");
        let row = |date: Option<&str>, status: Option<&str>| {
            let mut row = PageMeta::new("r".into(), None, "R.md".into());
            if let Some(date) = date {
                row.properties.insert("d".into(), t(date));
            }
            if let Some(status) = status {
                row.properties.insert("s".into(), t(&format!("s-{status}")));
            }
            row
        };
        let follow_up = database.properties.last().unwrap();
        let cases = [
            (None, Some("Applied"), false),
            (Some("2026-11-15"), Some("Applied"), true),
            (Some("2026-11-14"), Some("Applied"), true),
            (Some("2026-11-16"), Some("Applied"), false),
            (Some("2026-11-10"), Some("Rejected"), false),
            (Some("2026-11-10"), Some("Archived"), false),
            (Some("2026-11-10"), None, true),
        ];
        for (date, status, expected) in cases {
            assert_eq!(
                fx.value(&row(date, status), follow_up),
                Ok(Value::Bool(expected)),
                "{date:?} {status:?}"
            );
        }
    }

    #[test]
    fn check_finds_what_a_row_would_not() {
        let database = database(&[]);
        assert_eq!(check("prop(\"Score\") + 1", &database), Ok(()));
        assert_eq!(check("prop(\"title\")", &database), Ok(()));
        // a property name that is not a literal cannot be checked without a row
        assert_eq!(check("prop(concat(\"Sc\", \"ore\"))", &database), Ok(()));
        let cases = [
            ("prop(\"Nope\")", "no property named Nope", 5),
            ("nope(1)", "Unknown function nope", 0),
            ("if(1)", "if takes 2 to 3", 0),
            ("1 + 1 +", "Unexpected end", 7),
            ("if(true, prop(\"Zip\"), 1)", "no property named Zip", 14),
        ];
        for (expr, part, at) in cases {
            let error = check(expr, &database).unwrap_err();
            assert!(error.message.contains(part), "{expr}: {}", error.message);
            assert_eq!(error.at, at, "{expr}");
        }
    }

    #[test]
    fn deeply_nested_formulas_fail_instead_of_overflowing() {
        let nested = format!("{}1{}", "(".repeat(500), ")".repeat(500));
        let error = parse(&nested).unwrap_err();
        assert!(
            error.message.contains("nested too deeply"),
            "{}",
            error.message
        );
        let unary = format!("{}1", "-".repeat(500));
        assert!(parse(&unary).is_err());
    }

    #[test]
    fn dates_parse_and_print_as_text() {
        for (text, expected) in [
            ("2026-11-15", Some("2026-11-15")),
            ("2026-11-15T09:05", Some("2026-11-15T09:05")),
            ("2026-11-15 09:05", Some("2026-11-15T09:05")),
            ("2026-11-15T09:05:30", Some("2026-11-15T09:05")),
            ("2026-11-15/2026-11-20", Some("2026-11-15/2026-11-20")),
            ("2026-02-30", None),
            ("2026-13-01", None),
            ("Apr 8", None),
            ("2026-11-15T25:00", None),
            ("2026-11-15x", None),
            ("", None),
        ] {
            assert_eq!(
                DateValue::parse(text).map(DateValue::text).as_deref(),
                expected,
                "{text}"
            );
        }
    }

    #[test]
    fn patterns_read_a_lone_d_as_the_day() {
        let day = Moment::day(Date::new(2026, 4, 8).days());
        for (pattern, expected) in [
            ("MMM d", "Apr 8"),
            ("MMM d, YYYY", "Apr 8, 2026"),
            ("YYYY-MM-DD", "2026-04-08"),
            ("MM/DD/YYYY", "04/08/2026"),
            ("DD/MM/YYYY", "08/04/2026"),
            ("d MMM YYYY", "8 Apr 2026"),
            ("dd.MM.yyyy", "08.04.2026"),
            ("dddd", "Wednesday"),
            ("[day] d", "day 8"),
        ] {
            assert_eq!(format_moment(day, pattern), expected, "{pattern}");
        }
    }
}
