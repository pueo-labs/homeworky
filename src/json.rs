//! Minimal, deterministic RFC 8259 JSON parser and serializer with zero dependencies.
//!
//! Preserves object key insertion order so serialized outputs are stable for golden tests,
//! and enforces a strict nesting depth limit to guard against adversarial inputs.

use std::fmt;

/// Maximum allowed nesting depth for arrays and objects.
pub const MAX_NESTING_DEPTH: usize = 64;

/// A JSON number, keeping signed/unsigned integers distinct from floating-point values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JsonNumber {
    /// A signed 64-bit integer.
    Int(i64),
    /// An unsigned 64-bit integer (used when a non-negative integer exceeds `i64::MAX`).
    Uint(u64),
    /// A finite 64-bit floating-point number.
    Float(f64),
}

impl JsonNumber {
    /// Returns the number as `u64` if it is a non-negative integer in range.
    #[must_use]
    pub fn as_u64(self) -> Option<u64> {
        match self {
            Self::Uint(n) => Some(n),
            Self::Int(n) => u64::try_from(n).ok(),
            Self::Float(_) => None,
        }
    }

    /// Returns the number as `i64` if it is an integer in range.
    #[must_use]
    pub fn as_i64(self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(n),
            Self::Uint(n) => i64::try_from(n).ok(),
            Self::Float(_) => None,
        }
    }

    /// Returns the number as `f64`.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn as_f64(self) -> f64 {
        match self {
            Self::Int(n) => n as f64,
            Self::Uint(n) => n as f64,
            Self::Float(n) => n,
        }
    }
}

/// An owned JSON value with deterministic key ordering on objects.
#[derive(Clone, Debug, PartialEq)]
pub enum JsonValue {
    /// JSON `null`.
    Null,
    /// JSON boolean (`true` or `false`).
    Bool(bool),
    /// JSON number.
    Number(JsonNumber),
    /// JSON string.
    String(String),
    /// JSON array.
    Array(Vec<JsonValue>),
    /// JSON object preserving key order.
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    /// Constructs a JSON string value.
    #[must_use]
    pub fn string(value: impl Into<String>) -> Self {
        Self::String(value.into())
    }

    /// Constructs a JSON integer value from `u64`.
    #[must_use]
    pub fn u64(value: u64) -> Self {
        if let Ok(signed) = i64::try_from(value) {
            Self::Number(JsonNumber::Int(signed))
        } else {
            Self::Number(JsonNumber::Uint(value))
        }
    }

    /// Constructs a JSON integer value from `i64`.
    #[must_use]
    pub const fn i64(value: i64) -> Self {
        Self::Number(JsonNumber::Int(value))
    }

    /// Constructs a JSON float value, or `Null` if non-finite.
    #[must_use]
    pub fn f64(value: f64) -> Self {
        if value.is_finite() {
            Self::Number(JsonNumber::Float(value))
        } else {
            Self::Null
        }
    }

    /// Returns the object's key-value entries if this value is an object.
    #[must_use]
    pub fn as_object(&self) -> Option<&[(String, JsonValue)]> {
        match self {
            Self::Object(entries) => Some(entries),
            _ => None,
        }
    }

    /// Returns the array elements if this value is an array.
    #[must_use]
    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Returns the string slice if this value is a string.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }

    /// Returns the boolean if this value is a boolean.
    #[must_use]
    pub const fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Returns `u64` if this value is a non-negative integer.
    #[must_use]
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Number(n) => n.as_u64(),
            _ => None,
        }
    }

    /// Returns `i64` if this value is a signed integer.
    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Number(n) => n.as_i64(),
            _ => None,
        }
    }

    /// Returns `f64` if this value is a number.
    #[must_use]
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(n.as_f64()),
            _ => None,
        }
    }

    /// Looks up a field on a JSON object.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        self.as_object()?
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    /// Looks up a string field on a JSON object.
    #[must_use]
    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.get(key)?.as_str()
    }

    /// Looks up a `u64` field on a JSON object.
    #[must_use]
    pub fn get_u64(&self, key: &str) -> Option<u64> {
        self.get(key)?.as_u64()
    }

    /// Looks up a `bool` field on a JSON object.
    #[must_use]
    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.get(key)?.as_bool()
    }

    /// Looks up an array field on a JSON object.
    #[must_use]
    pub fn get_array(&self, key: &str) -> Option<&[JsonValue]> {
        self.get(key)?.as_array()
    }

    /// Serializes the value as compact single-line JSON (suitable for JSONL).
    #[must_use]
    pub fn to_compact_string(&self) -> String {
        let mut out = String::new();
        write_json(self, &mut out, None, 0);
        out
    }

    /// Serializes the value as indented 2-space pretty JSON with a trailing newline.
    #[must_use]
    pub fn to_pretty_string(&self) -> String {
        let mut out = String::new();
        write_json(self, &mut out, Some(2), 0);
        out.push('\n');
        out
    }
}

/// Error returned when parsing JSON fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonError {
    /// Byte offset where the error occurred.
    pub offset: usize,
    /// Human-readable description of the parse error.
    pub message: String,
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "JSON parse error at byte {}: {}",
            self.offset, self.message
        )
    }
}

impl std::error::Error for JsonError {}

/// Parses a JSON document into a [`JsonValue`].
///
/// # Errors
///
/// Returns a [`JsonError`] if the input is not valid RFC 8259 JSON or exceeds
/// [`MAX_NESTING_DEPTH`].
pub fn parse(input: &str) -> Result<JsonValue, JsonError> {
    let mut parser = Parser {
        bytes: input.as_bytes(),
        pos: 0,
    };
    parser.skip_ws();
    let value = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(parser.err("trailing characters after JSON value"));
    }
    Ok(value)
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn err(&self, message: impl Into<String>) -> JsonError {
        JsonError {
            offset: self.pos,
            message: message.into(),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonValue, JsonError> {
        if depth > MAX_NESTING_DEPTH {
            return Err(self.err("JSON nesting depth exceeds limit"));
        }
        self.skip_ws();
        let Some(b) = self.peek() else {
            return Err(self.err("unexpected end of input"));
        };
        match b {
            b'n' => self.parse_literal(b"null", JsonValue::Null),
            b't' => self.parse_literal(b"true", JsonValue::Bool(true)),
            b'f' => self.parse_literal(b"false", JsonValue::Bool(false)),
            b'"' => self.parse_string().map(JsonValue::String),
            b'[' => self.parse_array(depth + 1),
            b'{' => self.parse_object(depth + 1),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(self.err(format!("unexpected byte 0x{b:02x}"))),
        }
    }

    fn parse_literal(&mut self, literal: &[u8], value: JsonValue) -> Result<JsonValue, JsonError> {
        if self.bytes[self.pos..].starts_with(literal) {
            self.pos += literal.len();
            Ok(value)
        } else {
            Err(self.err("invalid literal"))
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<JsonValue, JsonError> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonValue::Array(items));
                }
                _ => return Err(self.err("expected ',' or ']' in array")),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<JsonValue, JsonError> {
        self.pos += 1; // '{'
        let mut entries = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(entries));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(self.err("expected string key in object"));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(self.err("expected ':' after object key"));
            }
            self.pos += 1;
            let value = self.parse_value(depth)?;
            entries.push((key, value));
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonValue::Object(entries));
                }
                _ => return Err(self.err("expected ',' or '}' in object")),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, JsonError> {
        self.pos += 1; // opening '"'
        let mut out = String::new();
        let mut chunk_start = self.pos;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            match b {
                b'"' => {
                    let slice = std::str::from_utf8(&self.bytes[chunk_start..self.pos])
                        .map_err(|_| self.err("invalid UTF-8 in string"))?;
                    out.push_str(slice);
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    let slice = std::str::from_utf8(&self.bytes[chunk_start..self.pos])
                        .map_err(|_| self.err("invalid UTF-8 in string"))?;
                    out.push_str(slice);
                    self.pos += 1;
                    self.parse_escape(&mut out)?;
                    chunk_start = self.pos;
                }
                0x00..=0x1F => {
                    return Err(self.err("unescaped control character in string"));
                }
                _ => {
                    self.pos += 1;
                }
            }
        }
        Err(self.err("unterminated string"))
    }

    fn parse_escape(&mut self, out: &mut String) -> Result<(), JsonError> {
        let Some(esc) = self.peek() else {
            return Err(self.err("unterminated escape sequence"));
        };
        self.pos += 1;
        match esc {
            b'"' => out.push('"'),
            b'\\' => out.push('\\'),
            b'/' => out.push('/'),
            b'b' => out.push('\u{0008}'),
            b'f' => out.push('\u{000C}'),
            b'n' => out.push('\n'),
            b'r' => out.push('\r'),
            b't' => out.push('\t'),
            b'u' => {
                let code = self.parse_hex4()?;
                if (0xD800..=0xDBFF).contains(&code) {
                    if !self.bytes[self.pos..].starts_with(b"\\u") {
                        return Err(self.err("expected low surrogate after high surrogate"));
                    }
                    self.pos += 2;
                    let low = self.parse_hex4()?;
                    if !(0xDC00..=0xDFFF).contains(&low) {
                        return Err(self.err("invalid low surrogate"));
                    }
                    let combined =
                        0x10000 + ((u32::from(code) - 0xD800) << 10) + (u32::from(low) - 0xDC00);
                    let ch = char::from_u32(combined)
                        .ok_or_else(|| self.err("invalid unicode scalar"))?;
                    out.push(ch);
                } else if (0xDC00..=0xDFFF).contains(&code) {
                    return Err(self.err("unexpected lone low surrogate"));
                } else {
                    let ch = char::from_u32(u32::from(code))
                        .ok_or_else(|| self.err("invalid unicode scalar"))?;
                    out.push(ch);
                }
            }
            _ => return Err(self.err("invalid escape character")),
        }
        Ok(())
    }

    fn parse_hex4(&mut self) -> Result<u16, JsonError> {
        if self.bytes.len().saturating_sub(self.pos) < 4 {
            return Err(self.err("truncated unicode escape"));
        }
        let hex = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4])
            .map_err(|_| self.err("invalid unicode escape"))?;
        let val =
            u16::from_str_radix(hex, 16).map_err(|_| self.err("invalid hex in unicode escape"))?;
        self.pos += 4;
        Ok(val)
    }

    fn parse_number(&mut self) -> Result<JsonValue, JsonError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(self.err("leading zeros are not allowed in JSON numbers"));
                }
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(self.err("expected digit in number")),
        }

        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("expected digit after decimal point"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("expected digit in exponent"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }

        let raw = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| self.err("invalid UTF-8 in number"))?;
        if !is_float {
            if let Ok(n) = raw.parse::<i64>() {
                return Ok(JsonValue::Number(JsonNumber::Int(n)));
            }
            if let Ok(n) = raw.parse::<u64>() {
                return Ok(JsonValue::Number(JsonNumber::Uint(n)));
            }
        }
        let f = raw
            .parse::<f64>()
            .map_err(|_| self.err("invalid floating-point number"))?;
        if !f.is_finite() {
            return Err(self.err("number out of range"));
        }
        Ok(JsonValue::Number(JsonNumber::Float(f)))
    }
}

fn write_json(value: &JsonValue, out: &mut String, indent: Option<usize>, level: usize) {
    match value {
        JsonValue::Null => out.push_str("null"),
        JsonValue::Bool(true) => out.push_str("true"),
        JsonValue::Bool(false) => out.push_str("false"),
        JsonValue::Number(num) => match num {
            JsonNumber::Int(n) => out.push_str(&n.to_string()),
            JsonNumber::Uint(n) => out.push_str(&n.to_string()),
            JsonNumber::Float(n) => {
                if n.is_finite() {
                    out.push_str(&n.to_string());
                } else {
                    out.push_str("null");
                }
            }
        },
        JsonValue::String(s) => write_escaped_string(s, out),
        JsonValue::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                if let Some(step) = indent {
                    out.push('\n');
                    push_spaces(out, (level + 1) * step);
                }
                write_json(item, out, indent, level + 1);
            }
            if let Some(step) = indent {
                out.push('\n');
                push_spaces(out, level * step);
            }
            out.push(']');
        }
        JsonValue::Object(entries) => {
            if entries.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (idx, (key, val)) in entries.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                if let Some(step) = indent {
                    out.push('\n');
                    push_spaces(out, (level + 1) * step);
                }
                write_escaped_string(key, out);
                out.push(':');
                if indent.is_some() {
                    out.push(' ');
                }
                write_json(val, out, indent, level + 1);
            }
            if let Some(step) = indent {
                out.push('\n');
                push_spaces(out, level * step);
            }
            out.push('}');
        }
    }
}

fn push_spaces(out: &mut String, count: usize) {
    for _ in 0..count {
        out.push(' ');
    }
}

fn write_escaped_string(s: &str, out: &mut String) {
    use std::fmt::Write as _;

    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_complex_object() {
        let doc = JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(1)),
            ("active".into(), JsonValue::Bool(true)),
            ("empty".into(), JsonValue::Null),
            ("ratio".into(), JsonValue::f64(1.25)),
            ("text".into(), JsonValue::string("line 1\n\"quoted\"\\path")),
            (
                "list".into(),
                JsonValue::Array(vec![JsonValue::i64(-5), JsonValue::u64(u64::MAX)]),
            ),
        ]);
        let pretty = doc.to_pretty_string();
        let parsed = parse(&pretty).expect("pretty JSON parses");
        assert_eq!(parsed, doc);

        let compact = doc.to_compact_string();
        assert!(!compact.contains('\n'));
        assert_eq!(parse(&compact).expect("compact JSON parses"), doc);
    }

    #[test]
    fn decodes_unicode_and_surrogate_pairs() {
        let parsed = parse(r#""caf\u00e9 \uD834\uDD1E""#).expect("unicode escapes parse");
        assert_eq!(parsed.as_str(), Some("caf\u{00e9} \u{1D11E}"));
    }

    #[test]
    fn rejects_invalid_json_and_deep_nesting() {
        assert!(parse("").is_err());
        assert!(parse("01").is_err());
        assert!(parse("{\"a\":1,}").is_err());
        assert!(parse("{\"a\": 1} trailing").is_err());
        assert!(parse("\"unterminated").is_err());
        assert!(parse("\"\n\"").is_err());
        assert!(parse(r#""\uDC00""#).is_err());
        assert!(parse(r#""\uD800""#).is_err());

        let deep = "[".repeat(MAX_NESTING_DEPTH + 2) + &"]".repeat(MAX_NESTING_DEPTH + 2);
        assert!(parse(&deep).is_err());
    }
}
