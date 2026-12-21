//! A small JSON reader and writer for the scenario files, used only by the tests.
//! JSON objects retain input order until `sort_keys` is called.

use std::fmt;

/// A number as written: a whole number of either sign, or a decimal.
#[derive(Clone, Copy, Debug)]
pub enum Number {
    /// A whole number, 0 or more.
    Unsigned(u64),
    /// A whole number below 0.
    Signed(i64),
    /// Anything written with a point or an exponent, or too large for 64 bits.
    Float(f64),
}

impl PartialEq for Number {
    /// Whole numbers compare by value. A decimal equals only a decimal.
    fn eq(&self, other: &Number) -> bool {
        use Number::*;
        match (*self, *other) {
            (Unsigned(a), Unsigned(b)) => a == b,
            (Signed(a), Signed(b)) => a == b,
            (Unsigned(a), Signed(b)) | (Signed(b), Unsigned(a)) => u64::try_from(b) == Ok(a),
            (Float(a), Float(b)) => a == b,
            _ => false,
        }
    }
}

/// One JSON value, preserving object field order.
#[derive(Clone, Debug)]
pub enum Value {
    /// A JSON null.
    Null,
    /// A truth value.
    Bool(bool),
    /// An integer or decimal.
    Number(Number),
    /// A Unicode string.
    String(String),
    /// An ordered list of values.
    Array(Vec<Value>),
    /// Fields in the order given. `parse` keeps the last of a repeated name.
    Object(Vec<(String, Value)>),
}

impl PartialEq for Value {
    /// Objects are equal when they hold the same fields, in any order.
    fn eq(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Null, Value::Null) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Number(a), Value::Number(b)) => a == b,
            (Value::String(a), Value::String(b)) => a == b,
            (Value::Array(a), Value::Array(b)) => a == b,
            (Value::Object(a), Value::Object(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .all(|(k, v)| b.iter().any(|(k2, v2)| k == k2 && v == v2))
            }
            _ => false,
        }
    }
}

impl PartialEq<str> for Value {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == Some(other)
    }
}
impl PartialEq<&str> for Value {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == Some(*other)
    }
}

static NULL: Value = Value::Null;

impl Value {
    /// The field `key` of an object. `None` for a missing field and for anything that is not an object.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_object()?
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }
    /// Borrow an existing field for mutation, returning None for a missing field or non-object.
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        self.as_object_mut()?
            .iter_mut()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }
    /// Whether this value is null.
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }
    /// Read a boolean without coercion.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
    /// A whole number, 0 or more. A decimal is not one, even `1.0`.
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Value::Number(Number::Unsigned(n)) => Some(*n),
            Value::Number(Number::Signed(n)) => u64::try_from(*n).ok(),
            _ => None,
        }
    }
    /// A whole number that fits in 64 bits with a sign.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Number(Number::Unsigned(n)) => i64::try_from(*n).ok(),
            Value::Number(Number::Signed(n)) => Some(*n),
            _ => None,
        }
    }
    /// Any number, as a decimal.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(Number::Unsigned(n)) => Some(*n as f64),
            Value::Number(Number::Signed(n)) => Some(*n as f64),
            Value::Number(Number::Float(n)) => Some(*n),
            _ => None,
        }
    }
    /// Borrow the contents of a string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }
    /// Borrow array elements in order.
    pub fn as_array(&self) -> Option<&Vec<Value>> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }
    /// Borrow object fields in insertion order.
    pub fn as_object(&self) -> Option<&Vec<(String, Value)>> {
        match self {
            Value::Object(o) => Some(o),
            _ => None,
        }
    }
    /// Mutably borrow object fields in insertion order.
    pub fn as_object_mut(&mut self) -> Option<&mut Vec<(String, Value)>> {
        match self {
            Value::Object(o) => Some(o),
            _ => None,
        }
    }
    /// Sets a field of an object, replacing one of the same name. Does nothing to anything else.
    pub fn insert(&mut self, key: &str, value: Value) {
        if let Value::Object(fields) = self {
            match fields.iter_mut().find(|(k, _)| k == key) {
                Some(field) => field.1 = value,
                None => fields.push((key.to_string(), value)),
            }
        }
    }
    /// Takes a field out of an object.
    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let fields = self.as_object_mut()?;
        let at = fields.iter().position(|(k, _)| k == key)?;
        Some(fields.remove(at).1)
    }
    /// Puts the fields of every object, at every depth, in order of name.
    /// The stored records are written this way.
    pub fn sort_keys(&mut self) {
        match self {
            Value::Array(items) => items.iter_mut().for_each(Value::sort_keys),
            Value::Object(fields) => {
                fields.sort_by(|a, b| a.0.cmp(&b.0));
                fields.iter_mut().for_each(|(_, v)| v.sort_keys());
            }
            _ => {}
        }
    }
}

/// `value["name"]`: the field, or null when there is none.
impl std::ops::Index<&str> for Value {
    type Output = Value;
    fn index(&self, key: &str) -> &Value {
        self.get(key).unwrap_or(&NULL)
    }
}
/// `value[3]`: the item of an array, or null when there is none.
impl std::ops::Index<usize> for Value {
    type Output = Value;
    fn index(&self, at: usize) -> &Value {
        self.as_array().and_then(|a| a.get(at)).unwrap_or(&NULL)
    }
}
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&to_string(self))
    }
}

/// Turns a Rust value into JSON. The `json!` macro calls this on every value written into it.
pub trait ToJson {
    /// Convert to an owned JSON value.
    fn to_json(&self) -> Value;
}
impl ToJson for Value {
    fn to_json(&self) -> Value {
        self.clone()
    }
}
impl ToJson for bool {
    fn to_json(&self) -> Value {
        Value::Bool(*self)
    }
}
impl ToJson for str {
    fn to_json(&self) -> Value {
        Value::String(self.to_string())
    }
}
impl ToJson for String {
    fn to_json(&self) -> Value {
        Value::String(self.clone())
    }
}
impl ToJson for f64 {
    fn to_json(&self) -> Value {
        Value::Number(Number::Float(*self))
    }
}
macro_rules! unsigned {
    ($($t:ty)*) => {$(
        impl ToJson for $t {
            fn to_json(&self) -> Value {
                Value::Number(Number::Unsigned(*self as u64))
            }
        }
    )*};
}
unsigned!(u8 u16 u32 u64 usize);
macro_rules! signed {
    ($($t:ty)*) => {$(
        impl ToJson for $t {
            fn to_json(&self) -> Value {
                let n = *self as i64;
                Value::Number(if n < 0 { Number::Signed(n) } else { Number::Unsigned(n.unsigned_abs()) })
            }
        }
    )*};
}
signed!(i8 i16 i32 i64 isize);
impl<T: ToJson + ?Sized> ToJson for &T {
    fn to_json(&self) -> Value {
        (**self).to_json()
    }
}
impl<T: ToJson> ToJson for Option<T> {
    fn to_json(&self) -> Value {
        self.as_ref().map_or(Value::Null, T::to_json)
    }
}
impl<T: ToJson> ToJson for [T] {
    fn to_json(&self) -> Value {
        Value::Array(self.iter().map(T::to_json).collect())
    }
}
impl<T: ToJson> ToJson for Vec<T> {
    fn to_json(&self) -> Value {
        self.as_slice().to_json()
    }
}

/// Writes JSON in place: `json!({"year": y, "lots": [1, 2], "note": null})`.
/// Names are literals. A value is `null`, an object, an array, or any Rust
/// expression whose type has `ToJson`; it is read by reference, not moved.
#[macro_export]
macro_rules! json {
    (null) => { $crate::json::Value::Null };
    ([ $($items:tt)* ]) => { $crate::json::Value::Array($crate::json_items!([] $($items)* ,)) };
    ({ $($fields:tt)* }) => { $crate::json::Value::Object($crate::json_fields!([] $($fields)* ,)) };
    ($value:expr) => { $crate::json::ToJson::to_json(&$value) };
}

#[doc(hidden)]
#[macro_export]
macro_rules! json_items {
    ([$($done:expr,)*] $(,)?) => { vec![$($done,)*] };
    ([$($done:expr,)*] null , $($rest:tt)*) => { $crate::json_items!([$($done,)* $crate::json!(null),] $($rest)*) };
    ([$($done:expr,)*] [$($inner:tt)*] , $($rest:tt)*) => { $crate::json_items!([$($done,)* $crate::json!([$($inner)*]),] $($rest)*) };
    ([$($done:expr,)*] {$($inner:tt)*} , $($rest:tt)*) => { $crate::json_items!([$($done,)* $crate::json!({$($inner)*}),] $($rest)*) };
    ([$($done:expr,)*] $value:expr , $($rest:tt)*) => { $crate::json_items!([$($done,)* $crate::json!($value),] $($rest)*) };
}

#[doc(hidden)]
#[macro_export]
macro_rules! json_fields {
    ([$($done:expr,)*] $(,)?) => { vec![$($done,)*] };
    ([$($done:expr,)*] $key:literal : null , $($rest:tt)*) => { $crate::json_fields!([$($done,)* ($key.to_string(), $crate::json!(null)),] $($rest)*) };
    ([$($done:expr,)*] $key:literal : [$($inner:tt)*] , $($rest:tt)*) => { $crate::json_fields!([$($done,)* ($key.to_string(), $crate::json!([$($inner)*])),] $($rest)*) };
    ([$($done:expr,)*] $key:literal : {$($inner:tt)*} , $($rest:tt)*) => { $crate::json_fields!([$($done,)* ($key.to_string(), $crate::json!({$($inner)*})),] $($rest)*) };
    ([$($done:expr,)*] $key:literal : $value:expr , $($rest:tt)*) => { $crate::json_fields!([$($done,)* ($key.to_string(), $crate::json!($value)),] $($rest)*) };
}

/// How deep arrays and objects may nest. Deeper text is refused, not followed.
pub const MAX_DEPTH: usize = 128;

struct Parser<'a> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    // Input offsets bounded by slice length. Depth and UTF-16 ranges checked.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn error<T>(&self, what: &str) -> Result<T, String> {
        let before = &self.bytes[..self.at.min(self.bytes.len())];
        let line = 1 + before.iter().filter(|&&b| b == b'\n').count();
        let line_start = before
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |n| n + 1);
        let column = 1 + self.text[line_start..before.len()].chars().count();
        Err(format!("{what} at line {line} column {column}"))
    }
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }
    // Input offsets bounded by slice length. Depth and UTF-16 ranges checked.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }
    // Input offsets bounded by slice length. Depth and UTF-16 ranges checked.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn word(&mut self, word: &str, value: Value) -> Result<Value, String> {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            self.error("expected a value")
        }
    }
    // Input offsets bounded by slice length. Depth and UTF-16 ranges checked.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn value(&mut self, depth: usize) -> Result<Value, String> {
        self.skip_space();
        match self.peek() {
            None => self.error("the text ends where a value should be"),
            Some(b'n') => self.word("null", Value::Null),
            Some(b't') => self.word("true", Value::Bool(true)),
            Some(b'f') => self.word("false", Value::Bool(false)),
            Some(b'"') => self.string().map(Value::String),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(b'[' | b'{') if depth >= MAX_DEPTH => {
                self.error(&format!("nested more than {MAX_DEPTH} deep"))
            }
            Some(b'[') => {
                self.at += 1;
                let mut items = Vec::new();
                self.skip_space();
                if self.peek() == Some(b']') {
                    self.at += 1;
                    return Ok(Value::Array(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    self.skip_space();
                    match self.peek() {
                        Some(b',') => self.at += 1,
                        Some(b']') => {
                            self.at += 1;
                            return Ok(Value::Array(items));
                        }
                        None => return self.error("the text ends inside an array"),
                        _ => return self.error("expected , or ] in an array"),
                    }
                }
            }
            Some(b'{') => {
                self.at += 1;
                let mut object = Value::Object(Vec::new());
                self.skip_space();
                if self.peek() == Some(b'}') {
                    self.at += 1;
                    return Ok(object);
                }
                loop {
                    self.skip_space();
                    match self.peek() {
                        Some(b'"') => {}
                        None => return self.error("the text ends inside an object"),
                        _ => return self.error("expected a name in double quotes"),
                    }
                    let key = self.string()?;
                    self.skip_space();
                    if self.peek() != Some(b':') {
                        return self.error("expected : after a name");
                    }
                    self.at += 1;
                    let value = self.value(depth + 1)?;
                    object.insert(&key, value);
                    self.skip_space();
                    match self.peek() {
                        Some(b',') => self.at += 1,
                        Some(b'}') => {
                            self.at += 1;
                            return Ok(object);
                        }
                        None => return self.error("the text ends inside an object"),
                        _ => return self.error("expected , or } in an object"),
                    }
                }
            }
            Some(_) => self.error("expected a value"),
        }
    }
    // Input offsets bounded by slice length. Depth and UTF-16 ranges checked.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn digits(&mut self) -> usize {
        let start = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        self.at - start
    }
    // Input offsets bounded by slice length. Depth and UTF-16 ranges checked.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn number(&mut self) -> Result<Value, String> {
        let start = self.at;
        let negative = self.peek() == Some(b'-');
        if negative {
            self.at += 1;
        }
        let whole_start = self.at;
        match self.digits() {
            0 => return self.error("expected a digit"),
            n if n > 1 && self.bytes[whole_start] == b'0' => {
                self.at = whole_start + 1;
                return self.error("a number may not start with 0");
            }
            _ => {}
        }
        let mut whole = true;
        if self.peek() == Some(b'.') {
            whole = false;
            self.at += 1;
            if self.digits() == 0 {
                return self.error("expected a digit after the point");
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            whole = false;
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if self.digits() == 0 {
                return self.error("expected a digit in the exponent");
            }
        }
        let text = &self.text[start..self.at];
        if whole && !negative {
            if let Ok(n) = text.parse::<u64>() {
                return Ok(Value::Number(Number::Unsigned(n)));
            }
        } else if whole && text != "-0" {
            if let Ok(n) = text.parse::<i64>() {
                return Ok(Value::Number(Number::Signed(n)));
            }
        }
        match text.parse::<f64>() {
            Ok(n) if n.is_finite() => Ok(Value::Number(Number::Float(n))),
            _ => {
                self.at = start;
                self.error("the number is too large")
            }
        }
    }
    // Input offsets bounded by slice length. Depth and UTF-16 ranges checked.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn hex4(&mut self) -> Result<u32, String> {
        let digits = self
            .text
            .get(self.at..self.at + 4)
            .filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|d| u32::from_str_radix(d, 16).ok());
        match digits {
            Some(digits) => {
                self.at += 4;
                Ok(digits)
            }
            None => self.error("expected four hex digits after \\u"),
        }
    }
    // Input offsets bounded by slice length. Depth and UTF-16 ranges checked.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn string(&mut self) -> Result<String, String> {
        self.at += 1;
        let mut out = String::new();
        loop {
            let start = self.at;
            while !matches!(self.peek(), None | Some(b'"' | b'\\' | 0..=0x1f)) {
                self.at += 1;
            }
            out.push_str(&self.text[start..self.at]);
            match self.peek() {
                None => return self.error("the text ends inside a string"),
                Some(b'"') => {
                    self.at += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.at += 1;
                    let escape = self.peek();
                    self.at += 1;
                    out.push(match escape {
                        Some(b'"') => '"',
                        Some(b'\\') => '\\',
                        Some(b'/') => '/',
                        Some(b'b') => '\u{8}',
                        Some(b'f') => '\u{c}',
                        Some(b'n') => '\n',
                        Some(b'r') => '\r',
                        Some(b't') => '\t',
                        Some(b'u') => {
                            let first = self.hex4()?;
                            let code = match first {
                                0xD800..=0xDBFF => {
                                    if !self.bytes[self.at..].starts_with(b"\\u") {
                                        return self.error("the first half of a \\u pair has no second half");
                                    }
                                    self.at += 2;
                                    let second = self.hex4()?;
                                    if !(0xDC00..=0xDFFF).contains(&second) {
                                        self.at -= 6;
                                        return self.error("the first half of a \\u pair has no second half");
                                    }
                                    0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
                                }
                                0xDC00..=0xDFFF => {
                                    self.at -= 6;
                                    return self.error("the second half of a \\u pair has no first half");
                                }
                                code => code,
                            };
                            let Some(c) = char::from_u32(code) else {
                                return self.error("invalid Unicode scalar");
                            };
                            c
                        }
                        _ => {
                            self.at -= 1;
                            return self.error("unknown escape after \\ in a string");
                        }
                    });
                }
                Some(_) => return self.error("a line break or control character inside a string; write it as an escape such as \\n"),
            }
        }
    }
}

/// Reads one JSON value. The whole text must be that value, with nothing
/// after it but spaces. An error says what was wrong and where.
///
/// ```
/// use cbam_engine::json::{parse, to_string};
/// let value = parse(r#"{"units":"cents","price":8000}"#)?;
/// assert_eq!(value["price"].as_u64(), Some(8000));
/// assert_eq!(parse(&to_string(&value))?, value);
/// # Ok::<(), String>(())
/// ```
pub fn parse(text: &str) -> Result<Value, String> {
    let mut p = Parser {
        text,
        bytes: text.as_bytes(),
        at: 0,
    };
    let value = p.value(0)?;
    p.skip_space();
    if p.at < p.bytes.len() {
        return p.error("unexpected text after the value");
    }
    Ok(value)
}

fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_number(out: &mut String, n: Number) {
    match n {
        Number::Unsigned(n) => out.push_str(&n.to_string()),
        Number::Signed(n) => out.push_str(&n.to_string()),
        // The shortest text that reads back as the same number, always with
        // a point or an exponent. JSON has no way to write the others.
        Number::Float(n) if n.is_finite() => out.push_str(&format!("{n:?}")),
        Number::Float(_) => out.push_str("null"),
    }
}

/// `indent` is `None` for compact text, or the depth for two-space indents.
// Indent depth grows once per parent value.
#[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
fn write(out: &mut String, v: &Value, indent: Option<usize>) {
    let line = |out: &mut String, depth: usize| {
        if indent.is_some() {
            out.push('\n');
            out.push_str(&"  ".repeat(depth));
        }
    };
    let depth = indent.unwrap_or(0);
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => write_number(out, *n),
        Value::String(s) => write_string(out, s),
        Value::Array(items) if items.is_empty() => out.push_str("[]"),
        Value::Object(fields) if fields.is_empty() => out.push_str("{}"),
        Value::Array(items) => {
            out.push('[');
            for (n, item) in items.iter().enumerate() {
                if n > 0 {
                    out.push(',');
                }
                line(out, depth + 1);
                write(out, item, indent.map(|d| d + 1));
            }
            line(out, depth);
            out.push(']');
        }
        Value::Object(fields) => {
            out.push('{');
            for (n, (key, value)) in fields.iter().enumerate() {
                if n > 0 {
                    out.push(',');
                }
                line(out, depth + 1);
                write_string(out, key);
                out.push_str(if indent.is_some() { ": " } else { ":" });
                write(out, value, indent.map(|d| d + 1));
            }
            line(out, depth);
            out.push('}');
        }
    }
}

/// Compact text: no spaces, no line breaks.
pub fn to_string(v: &Value) -> String {
    let mut out = String::new();
    write(&mut out, v, None);
    out
}

/// Text with two-space indents and one field or item on each line, exactly
/// as the stored `run.json` files are written. No line break at the end.
pub fn to_string_pretty(v: &Value) -> String {
    let mut out = String::new();
    write(&mut out, v, Some(0));
    out
}
