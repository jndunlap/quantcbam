//! Canonical receipt JSON as specified in `python/COST.md`.
//! Keys sort by UTF-8 bytes. Cost inputs encode decimals as strings.
//! The encoding matches Python's `json.dumps` with sorted keys, compact
//! separators and `ensure_ascii=False`.

use std::collections::BTreeMap;

/// A JSON value. A number keeps its text, so nothing passes through floating point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// `null`
    Null,
    /// `true` or `false`
    Bool(bool),
    /// A number, as written.
    Num(String),
    /// A string.
    Str(String),
    /// An array.
    Arr(Vec<Value>),
    /// An object; keys are unique and kept sorted.
    Obj(BTreeMap<String, Value>),
}

impl Value {
    /// A whole number.
    pub fn int(n: i64) -> Value {
        Value::Num(n.to_string())
    }

    /// A count or index as a whole number.
    pub fn count(n: usize) -> Value {
        Value::Num(n.to_string())
    }

    /// A string.
    pub fn str(s: impl Into<String>) -> Value {
        Value::Str(s.into())
    }

    /// The member `key` of an object.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Obj(m) => m.get(key),
            _ => None,
        }
    }

    /// The text of a string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
}

/// Builds an object from pairs.
pub fn obj<const N: usize>(pairs: [(&str, Value); N]) -> Value {
    Value::Obj(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

/// The canonical text of `value`.
pub fn canonical(value: &Value) -> String {
    let mut out = String::new();
    write(value, &mut out);
    out
}

fn write(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Num(n) => out.push_str(n),
        Value::Str(s) => write_str(s, out),
        Value::Arr(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(item, out);
            }
            out.push(']');
        }
        Value::Obj(members) => {
            out.push('{');
            for (i, (k, v)) in members.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_str(k, out);
                out.push(':');
                write(v, out);
            }
            out.push('}');
        }
    }
}

fn write_str(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Parse one JSON value, rejecting duplicate keys and trailing tokens.
pub fn parse(text: &str) -> Result<Value, String> {
    let mut p = Parser {
        s: text.as_bytes(),
        i: 0,
        depth: 0,
    };
    p.ws();
    let v = p.value()?;
    p.ws();
    if p.i != p.s.len() {
        return Err(format!("unexpected text at byte {}", p.i));
    }
    Ok(v)
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    depth: usize,
}

impl Parser<'_> {
    // The loop advances only inside the slice.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    // A matching byte implies i < len.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn require_byte(&mut self, b: u8) -> Result<(), String> {
        if self.peek() == Some(b) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("expected '{}' at byte {}", b as char, self.i))
        }
    }

    // The matched prefix fits in the remaining slice.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn literal(&mut self, word: &str, v: Value) -> Result<Value, String> {
        if self.s[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            Ok(v)
        } else {
            Err(format!("unexpected text at byte {}", self.i))
        }
    }

    // Recursion stops at depth 65 before the next increment.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn value(&mut self) -> Result<Value, String> {
        self.depth += 1;
        if self.depth > 64 {
            return Err("nested too deeply".into());
        }
        let v = match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => self.string().map(Value::Str),
            Some(b't') => self.literal("true", Value::Bool(true)),
            Some(b'f') => self.literal("false", Value::Bool(false)),
            Some(b'n') => self.literal("null", Value::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(format!("a value was expected at byte {}", self.i)),
        };
        self.depth -= 1;
        v
    }

    // Delimiters advance the cursor only after a successful peek.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn object(&mut self) -> Result<Value, String> {
        self.require_byte(b'{')?;
        let mut m = BTreeMap::new();
        self.ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Ok(Value::Obj(m));
        }
        loop {
            self.ws();
            let k = self.string()?;
            self.ws();
            self.require_byte(b':')?;
            self.ws();
            let v = self.value()?;
            if m.insert(k.clone(), v).is_some() {
                return Err(format!("the key {k:?} is given twice"));
            }
            self.ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return Ok(Value::Obj(m));
                }
                _ => return Err(format!("expected ',' or '}}' at byte {}", self.i)),
            }
        }
    }

    // Both separators and closing brackets are present before advancing.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn array(&mut self) -> Result<Value, String> {
        self.require_byte(b'[')?;
        let mut items = Vec::new();
        self.ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Ok(Value::Arr(items));
        }
        loop {
            self.ws();
            items.push(self.value()?);
            self.ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    return Ok(Value::Arr(items));
                }
                _ => return Err(format!("expected ',' or ']' at byte {}", self.i)),
            }
        }
    }

    // The digit scan stops at the end of the slice.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn number(&mut self) -> Result<Value, String> {
        let start = self.i;
        while self.i < self.s.len()
            && matches!(
                self.s[self.i],
                b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'
            )
        {
            self.i += 1;
        }
        let t = std::str::from_utf8(&self.s[start..self.i]).map_err(|e| e.to_string())?;
        let ok = {
            let body = t.strip_prefix('-').unwrap_or(t);
            let (int, rest) = body.split_at(body.find(['.', 'e', 'E']).unwrap_or(body.len()));
            !int.is_empty()
                && int.bytes().all(|b| b.is_ascii_digit())
                && (int == "0" || !int.starts_with('0'))
                && (rest.is_empty() || rest.len() > 1)
        };
        if !ok {
            return Err(format!("{t:?} is not a JSON number"));
        }
        Ok(Value::Num(t.to_string()))
    }

    // i <= slice length <= isize::MAX leaves room for four extra bytes.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn hex4(&mut self) -> Result<u32, String> {
        let h = self
            .s
            .get(self.i..self.i + 4)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            .ok_or(format!("a bad \\u escape at byte {}", self.i))?;
        self.i += 4;
        Ok(h)
    }

    // Slice offsets fit usize. Two checked ten-bit surrogate payloads fit u32.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn string(&mut self) -> Result<String, String> {
        self.require_byte(b'"')?;
        let mut out = String::new();
        loop {
            let start = self.i;
            while self.i < self.s.len() && !matches!(self.s[self.i], b'"' | b'\\') {
                if self.s[self.i] < 0x20 {
                    return Err(format!(
                        "a control character in a string at byte {}",
                        self.i
                    ));
                }
                self.i += 1;
            }
            out.push_str(std::str::from_utf8(&self.s[start..self.i]).map_err(|e| e.to_string())?);
            match self.peek() {
                Some(b'"') => {
                    self.i += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.i += 1;
                    let e = self.peek().ok_or("an unfinished escape")?;
                    self.i += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let mut c = self.hex4()?;
                            if (0xD800..0xDC00).contains(&c) {
                                if self.s.get(self.i..self.i + 2) != Some(b"\\u") {
                                    return Err("a lone surrogate".into());
                                }
                                self.i += 2;
                                let lo = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&lo) {
                                    return Err("a lone surrogate".into());
                                }
                                c = 0x10000 + ((c - 0xD800) << 10) + (lo - 0xDC00);
                            }
                            out.push(char::from_u32(c).ok_or("a lone surrogate")?);
                        }
                        _ => return Err(format!("a bad escape at byte {}", self.i - 1)),
                    }
                }
                _ => return Err("an unfinished string".into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_order_and_escaping() {
        let v = parse(r#"{"b": [1, true, null], "a": "x\"y\\z\n\u0001é", "A": -2}"#).unwrap();
        assert_eq!(
            canonical(&v),
            "{\"A\":-2,\"a\":\"x\\\"y\\\\z\\n\\u0001é\",\"b\":[1,true,null]}"
        );
        assert_eq!(parse(&canonical(&v)).unwrap(), v);
    }

    #[test]
    fn refuses_what_is_not_json() {
        for bad in [
            "{\"a\":1,\"a\":2}",
            "[1,]",
            "01",
            "1.",
            "\"\\x\"",
            "{} x",
            "\"\u{1}\"",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert_eq!(parse("\"\\ud83d\\ude00\"").unwrap(), Value::str("😀"));
    }
}
