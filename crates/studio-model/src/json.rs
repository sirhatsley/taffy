//! A small JSON reader and writer.
//!
//! Objects keep their key order and numbers keep their original text, so data
//! this version doesn't understand is written back exactly as it was read.

use crate::Id;
use std::fmt::{self, Write};

pub type Object = Vec<(String, Value)>;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// Always a valid JSON number.
    Number(String),
    String(String),
    Array(Vec<Value>),
    Object(Object),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

pub fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(Error(message.into()))
}

impl Value {
    pub fn int(n: i64) -> Value {
        Value::Number(n.to_string())
    }
    /// The shortest text that reads back as the same value. JSON has no NaN or
    /// infinity; those become `null`, and validation rejects them earlier.
    pub fn float(n: f32) -> Value {
        if n.is_finite() { Value::Number(n.to_string()) } else { Value::Null }
    }
    pub fn text(s: impl Into<String>) -> Value {
        Value::String(s.into())
    }
    pub fn id(id: &Id) -> Value {
        Value::text(id.as_str())
    }
    pub fn as_str(&self) -> Result<&str> {
        match self {
            Value::String(s) => Ok(s),
            _ => err("expected text"),
        }
    }
    pub fn as_id(&self) -> Result<Id> {
        let s = self.as_str()?;
        Id::parse(s).ok_or_else(|| Error(format!("\"{s}\" is not a valid ID")))
    }
    pub fn as_bool(&self) -> Result<bool> {
        match self {
            Value::Bool(b) => Ok(*b),
            _ => err("expected true or false"),
        }
    }
    pub fn as_int<T: TryFrom<i64>>(&self) -> Result<T> {
        if let Value::Number(n) = self
            && let Some(n) = n.parse::<i64>().ok().and_then(|n| T::try_from(n).ok())
        {
            return Ok(n);
        }
        err("expected a whole number in range")
    }
    pub fn as_float(&self) -> Result<f32> {
        if let Value::Number(n) = self
            && let Ok(n) = n.parse::<f32>()
            && n.is_finite()
        {
            return Ok(n);
        }
        err("expected a number in range")
    }
    pub fn as_array(&self) -> Result<&[Value]> {
        match self {
            Value::Array(a) => Ok(a),
            _ => err("expected a list"),
        }
    }
    pub fn into_object(self) -> Result<Object> {
        match self {
            Value::Object(o) => Ok(o),
            _ => err("expected an object"),
        }
    }
}

/// Takes known fields out of an object. What is left over is unknown data to keep.
pub struct Fields(Object);

impl Fields {
    pub fn new(value: Value) -> Result<Fields> {
        value.into_object().map(Fields)
    }
    pub fn optional(&mut self, key: &str) -> Option<Value> {
        let at = self.0.iter().position(|(k, _)| k == key)?;
        Some(self.0.remove(at).1)
    }
    pub fn required(&mut self, key: &str) -> Result<Value> {
        self.optional(key).ok_or_else(|| Error(format!("missing \"{key}\"")))
    }
    pub fn read<T>(&mut self, key: &str, f: impl FnOnce(Value) -> Result<T>) -> Result<T> {
        f(self.required(key)?).map_err(|e| Error(format!("{key}: {e}")))
    }
    pub fn read_or<T>(&mut self, key: &str, default: T, f: impl FnOnce(Value) -> Result<T>) -> Result<T> {
        match self.optional(key) {
            Some(v) => f(v).map_err(|e| Error(format!("{key}: {e}"))),
            None => Ok(default),
        }
    }
    pub fn string(&mut self, key: &str) -> Result<String> {
        self.read(key, |v| v.as_str().map(str::to_owned))
    }
    pub fn rest(self) -> Object {
        self.0
    }
}

pub fn list<T>(value: &Value, f: impl Fn(&Value) -> Result<T>) -> Result<Vec<T>> {
    value
        .as_array()?
        .iter()
        .enumerate()
        .map(|(i, v)| f(v).map_err(|e| Error(format!("item {i}: {e}"))))
        .collect()
}

/// Like [`list`], but takes the values, so large records aren't copied.
pub fn list_owned<T>(value: Value, f: impl Fn(Value) -> Result<T>) -> Result<Vec<T>> {
    let Value::Array(items) = value else { return err("expected a list") };
    items
        .into_iter()
        .enumerate()
        .map(|(i, v)| f(v).map_err(|e| Error(format!("item {i}: {e}"))))
        .collect()
}

// ---- Reading ----

const MAX_DEPTH: u32 = 100;

pub fn parse(text: &str) -> Result<Value> {
    // Some editors add a byte order mark.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut p = Parser { text, at: 0 };
    let value = p.value(0).and_then(|v| {
        p.space();
        if p.at == text.len() { Ok(v) } else { err("unexpected text after the end") }
    });
    value.map_err(|e| {
        let line = text.as_bytes()[..p.at].iter().filter(|b| **b == b'\n').count() + 1;
        Error(format!("line {line}: {e}"))
    })
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }
    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.at += 1;
        }
    }
    fn eat(&mut self, token: &str) -> bool {
        let hit = self.text.as_bytes()[self.at..].starts_with(token.as_bytes());
        if hit {
            self.at += token.len();
        }
        hit
    }
    fn expect(&mut self, token: &str) -> Result<()> {
        if self.eat(token) { Ok(()) } else { err(format!("expected `{token}`")) }
    }

    fn value(&mut self, depth: u32) -> Result<Value> {
        if depth > MAX_DEPTH {
            return err("nested too deeply");
        }
        self.space();
        match self.peek() {
            Some(b'{') => {
                self.at += 1;
                let mut object = Object::new();
                let mut seen = std::collections::HashSet::new();
                self.items("}", |p| {
                    let key = p.string()?;
                    p.space();
                    p.expect(":")?;
                    let value = p.value(depth + 1)?;
                    if !seen.insert(key.clone()) {
                        return err(format!("\"{key}\" appears twice"));
                    }
                    object.push((key, value));
                    Ok(())
                })?;
                Ok(Value::Object(object))
            }
            Some(b'[') => {
                self.at += 1;
                let mut array = Vec::new();
                self.items("]", |p| {
                    array.push(p.value(depth + 1)?);
                    Ok(())
                })?;
                Ok(Value::Array(array))
            }
            Some(b'"') => self.string().map(Value::String),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ if self.eat("true") => Ok(Value::Bool(true)),
            _ if self.eat("false") => Ok(Value::Bool(false)),
            _ if self.eat("null") => Ok(Value::Null),
            _ => err("expected a value"),
        }
    }

    fn items(&mut self, close: &str, mut item: impl FnMut(&mut Self) -> Result<()>) -> Result<()> {
        self.space();
        if self.eat(close) {
            return Ok(());
        }
        loop {
            self.space();
            item(self)?;
            self.space();
            if self.eat(close) {
                return Ok(());
            }
            self.expect(",")?;
        }
    }

    fn digits(&mut self) -> Result<()> {
        let start = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        if self.at > start { Ok(()) } else { err("expected a digit") }
    }

    fn number(&mut self) -> Result<Value> {
        let start = self.at;
        self.eat("-");
        if !self.eat("0") {
            self.digits()?;
        }
        if self.eat(".") {
            self.digits()?;
        }
        if self.eat("e") || self.eat("E") {
            if !self.eat("+") {
                self.eat("-");
            }
            self.digits()?;
        }
        Ok(Value::Number(self.text[start..self.at].into()))
    }

    fn string(&mut self) -> Result<String> {
        self.expect("\"")?;
        let mut out = String::new();
        loop {
            let start = self.at;
            while !matches!(self.peek(), None | Some(b'"' | b'\\' | 0..=0x1f)) {
                self.at += 1;
            }
            out.push_str(&self.text[start..self.at]);
            match self.peek() {
                Some(b'"') => {
                    self.at += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.at += 1;
                    let c = self.peek();
                    self.at += 1;
                    out.push(match c {
                        Some(b'"') => '"',
                        Some(b'\\') => '\\',
                        Some(b'/') => '/',
                        Some(b'b') => '\u{8}',
                        Some(b'f') => '\u{c}',
                        Some(b'n') => '\n',
                        Some(b'r') => '\r',
                        Some(b't') => '\t',
                        Some(b'u') => self.unicode()?,
                        _ => {
                            self.at -= 1;
                            return err("unknown escape");
                        }
                    });
                }
                _ => return err("text is not closed"),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32> {
        let digits = self.text.as_bytes().get(self.at..self.at + 4);
        match digits {
            Some(d) if d.iter().all(u8::is_ascii_hexdigit) => {
                self.at += 4;
                Ok(d.iter().fold(0, |n, d| n * 16 + (*d as char).to_digit(16).unwrap()))
            }
            _ => err("expected four hex digits"),
        }
    }

    fn unicode(&mut self) -> Result<char> {
        let mut code = self.hex4()?;
        if (0xd800..0xdc00).contains(&code) && self.eat("\\u") {
            let low = self.hex4()?;
            if !(0xdc00..0xe000).contains(&low) {
                return err("broken unicode escape");
            }
            code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
        }
        char::from_u32(code).ok_or_else(|| Error("broken unicode escape".into()))
    }
}

// ---- Writing ----

/// Indented text. Anything short enough goes on one line, which keeps points
/// and small records readable and gives useful diffs.
pub fn write(value: &Value) -> String {
    let mut out = String::new();
    write_value(&mut out, value, 0, 0);
    out.push('\n');
    out
}

const LINE: usize = 100;

fn write_value(out: &mut String, value: &Value, indent: usize, used: usize) {
    let start = out.len();
    if write_flat(out, value, start + LINE.saturating_sub(indent * 2 + used)) {
        return;
    }
    out.truncate(start);
    let pad = |out: &mut String, n: usize| {
        out.push('\n');
        out.extend(std::iter::repeat_n("  ", n));
    };
    match value {
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                pad(out, indent + 1);
                write_value(out, item, indent + 1, 1);
            }
            pad(out, indent);
            out.push(']');
        }
        Value::Object(items) => {
            out.push('{');
            for (i, (key, item)) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                pad(out, indent + 1);
                write_text(out, key);
                out.push_str(": ");
                write_value(out, item, indent + 1, key.len() + 5);
            }
            pad(out, indent);
            out.push('}');
        }
        // A long scalar cannot be split.
        _ => {
            write_flat(out, value, usize::MAX);
        }
    }
}

/// Returns false, leaving partial output, once `limit` is passed.
fn write_flat(out: &mut String, value: &Value, limit: usize) -> bool {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(n),
        Value::String(s) => write_text(out, s),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                if !write_flat(out, item, limit) {
                    return false;
                }
            }
            out.push(']');
        }
        Value::Object(items) if items.is_empty() => out.push_str("{}"),
        Value::Object(items) => {
            out.push_str("{ ");
            for (i, (key, item)) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_text(out, key);
                out.push_str(": ");
                if !write_flat(out, item, limit) {
                    return false;
                }
            }
            out.push_str(" }");
        }
    }
    out.len() <= limit
}

fn write_text(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => write!(out, "\\u{:04x}", c as u32).unwrap(),
            c => out.push(c),
        }
    }
    out.push('"');
}
