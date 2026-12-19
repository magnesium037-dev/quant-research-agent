//! `json.loads` for `parse_portfolio`: CPython-compatible acceptance for the inputs the original
//! validates.
//!
//! Differences from `serde_json::from_str` that matter here:
//!
//! * `NaN`, `Infinity`, `-Infinity` literals are accepted (Python's default `parse_constant`);
//! * integer literals beyond `i64`/`u64` are accepted (Python `int` is unbounded) and carried as
//!   the driver's `{"$int": "<digits>"}` tag so `_number` can raise `OverflowError`/`ValueError`
//!   exactly as the original does;
//! * float literals that overflow `f64` (`1e400`) become `Infinity` (tagged `{"$num": ...}`);
//! * duplicate object keys keep the last value at the first key's position (Python dict update);
//! * lone `\u` surrogates cannot be stored in a Rust `str`; they become U+FFFD (the inputs this
//!   module validates are symbols, dates and numbers, which all reject the replacement anyway).

use serde_json::{Map, Number, Value};

struct Parser {
    chars: Vec<char>,
    pos: usize,
}

/// Python `json.loads` for a `str`; `Err(())` stands for `json.JSONDecodeError`.
pub(crate) fn parse_python_json(text: &str) -> Result<Value, ()> {
    let mut p = Parser {
        chars: text.chars().collect(),
        pos: 0,
    };
    p.skip_ws();
    let value = p.value()?;
    p.skip_ws();
    if p.pos != p.chars.len() {
        return Err(());
    }
    Ok(value)
}

fn num_tag(kind: &str, text: &str) -> Value {
    let mut map = Map::new();
    map.insert(kind.to_string(), Value::String(text.to_string()));
    Value::Object(map)
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t' | '\n' | '\r')) {
            self.pos += 1;
        }
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn starts_with(&self, text: &str) -> bool {
        let wanted: Vec<char> = text.chars().collect();
        self.chars.get(self.pos..self.pos + wanted.len()) == Some(wanted.as_slice())
    }

    fn value(&mut self) -> Result<Value, ()> {
        match self.peek() {
            None => Err(()),
            Some('{') => self.object(),
            Some('[') => self.array(),
            Some('"') => Ok(Value::String(self.string()?)),
            Some('t') => {
                self.literal("true")?;
                Ok(Value::Bool(true))
            }
            Some('f') => {
                self.literal("false")?;
                Ok(Value::Bool(false))
            }
            Some('n') => {
                self.literal("null")?;
                Ok(Value::Null)
            }
            Some('N') => {
                self.literal("NaN")?;
                Ok(num_tag("$num", "NaN"))
            }
            Some('I') => {
                self.literal("Infinity")?;
                Ok(num_tag("$num", "Infinity"))
            }
            Some('-' | '0'..='9') => self.number(),
            Some(_) => Err(()),
        }
    }

    fn literal(&mut self, text: &str) -> Result<(), ()> {
        if self.starts_with(text) {
            self.pos += text.chars().count();
            Ok(())
        } else {
            Err(())
        }
    }

    fn object(&mut self) -> Result<Value, ()> {
        self.pos += 1; // {
        let mut map = Map::new();
        self.skip_ws();
        if self.eat('}') {
            return Ok(Value::Object(map));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some('"') {
                return Err(());
            }
            let key = self.string()?;
            self.skip_ws();
            if !self.eat(':') {
                return Err(());
            }
            self.skip_ws();
            let value = self.value()?;
            // IndexMap::insert keeps the first position on key replacement, like a Python dict.
            map.insert(key, value);
            self.skip_ws();
            if self.eat(',') {
                continue;
            }
            if self.eat('}') {
                return Ok(Value::Object(map));
            }
            return Err(());
        }
    }

    fn array(&mut self) -> Result<Value, ()> {
        self.pos += 1; // [
        let mut items = Vec::new();
        self.skip_ws();
        if self.eat(']') {
            return Ok(Value::Array(items));
        }
        loop {
            self.skip_ws();
            items.push(self.value()?);
            self.skip_ws();
            if self.eat(',') {
                continue;
            }
            if self.eat(']') {
                return Ok(Value::Array(items));
            }
            return Err(());
        }
    }

    fn string(&mut self) -> Result<String, ()> {
        self.pos += 1; // opening quote
        let mut out = String::new();
        loop {
            let Some(c) = self.peek() else {
                return Err(());
            };
            self.pos += 1;
            match c {
                '"' => return Ok(out),
                '\\' => {
                    let Some(e) = self.peek() else {
                        return Err(());
                    };
                    self.pos += 1;
                    match e {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{08}'),
                        'f' => out.push('\u{0c}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let first = self.hex4()?;
                            let code = if (0xD800..=0xDBFF).contains(&first) {
                                // Expect a low surrogate.
                                if self.peek() == Some('\\') {
                                    self.pos += 1;
                                    if self.peek() == Some('u') {
                                        self.pos += 1;
                                        let second = self.hex4()?;
                                        if (0xDC00..=0xDFFF).contains(&second) {
                                            let cp = 0x10000
                                                + ((first - 0xD800) << 10)
                                                + (second - 0xDC00);
                                            char::from_u32(cp).unwrap_or('\u{FFFD}')
                                        } else {
                                            out.push('\u{FFFD}');
                                            char::from_u32(second).unwrap_or('\u{FFFD}')
                                        }
                                    } else {
                                        out.push('\u{FFFD}');
                                        '\u{FFFD}'
                                    }
                                } else {
                                    '\u{FFFD}'
                                }
                            } else if (0xDC00..=0xDFFF).contains(&first) {
                                '\u{FFFD}'
                            } else {
                                char::from_u32(first).unwrap_or('\u{FFFD}')
                            };
                            out.push(code);
                        }
                        _ => return Err(()),
                    }
                }
                c if (c as u32) < 0x20 => return Err(()),
                c => out.push(c),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, ()> {
        let mut value = 0u32;
        for _ in 0..4 {
            let c = self.peek().ok_or(())?;
            self.pos += 1;
            let d = c.to_digit(16).ok_or(())?;
            value = value * 16 + d;
        }
        Ok(value)
    }

    fn number(&mut self) -> Result<Value, ()> {
        let start = self.pos;
        let negative = self.eat('-');
        if negative && self.starts_with("Infinity") {
            self.pos += "Infinity".len();
            return Ok(num_tag("$num", "-Infinity"));
        }
        let int_start = self.pos;
        match self.peek() {
            Some('0') => self.pos += 1,
            Some('1'..='9') => {
                while matches!(self.peek(), Some('0'..='9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(()),
        }
        // Leading zeros like 01 are rejected by json.loads.
        if self.peek() == Some('0') && self.pos == int_start + 1 {
            return Err(());
        }
        let mut is_float = false;
        if self.peek() == Some('.') {
            is_float = true;
            self.pos += 1;
            let frac_start = self.pos;
            while matches!(self.peek(), Some('0'..='9')) {
                self.pos += 1;
            }
            if self.pos == frac_start {
                return Err(());
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some('+' | '-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while matches!(self.peek(), Some('0'..='9')) {
                self.pos += 1;
            }
            if self.pos == exp_start {
                return Err(());
            }
        }
        let token: String = self.chars[start..self.pos].iter().collect();
        if !is_float {
            // Python int: arbitrary precision. Fits i64/u64 -> a normal JSON number; anything
            // larger travels as the "$int" tag.
            let digits = token.trim_start_matches('-');
            let fits_i64 = token.parse::<i64>().ok();
            if let Some(v) = fits_i64 {
                return Ok(Value::Number(Number::from(v)));
            }
            if !negative {
                if let Ok(v) = token.parse::<u64>() {
                    return Ok(Value::Number(Number::from(v)));
                }
            }
            if digits.chars().all(|c| c.is_ascii_digit()) {
                return Ok(num_tag("$int", &token));
            }
            return Err(());
        }
        let value: f64 = token.parse().map_err(|_| ())?;
        if value.is_infinite() {
            return Ok(num_tag(
                "$num",
                if value > 0.0 { "Infinity" } else { "-Infinity" },
            ));
        }
        Ok(Value::Number(Number::from_f64(value).ok_or(())?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_python_json_quirks() {
        let v = parse_python_json(
            r#"{"a":1,"b":2,"a":3,"n":NaN,"i":Infinity,"m":-Infinity,"big":123456789012345678901234567890,"f":1e400,"z":-0.0}"#,
        )
        .unwrap();
        assert_eq!(v["a"], 3);
        assert_eq!(v["b"], 2);
        assert_eq!(v["n"]["$num"], "NaN");
        assert_eq!(v["i"]["$num"], "Infinity");
        assert_eq!(v["m"]["$num"], "-Infinity");
        assert_eq!(v["big"]["$int"], "123456789012345678901234567890");
        assert_eq!(v["f"]["$num"], "Infinity");
        assert!(v["z"].as_f64().unwrap().is_sign_negative());
        assert!(parse_python_json("01").is_err());
        assert!(parse_python_json("not json").is_err());
        assert!(parse_python_json("[1,]").is_err());
        assert!(parse_python_json("1 2").is_err());
        assert!(parse_python_json("\"a\nb\"").is_err());
        assert_eq!(
            parse_python_json("\"\\u4e2d\\ud83d\\ude00\"").unwrap(),
            "中😀"
        );
    }
}
