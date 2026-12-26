use super::{LimitExceeded, Malformed, Result};
use loom_wire_bytes::json::{Number, NumberMode, Scanner, ValueStart};
use std::borrow::Cow;
use std::collections::HashMap;

pub type Object<'a> = HashMap<Cow<'a, str>, Value<'a>>;
#[derive(Debug)]
pub enum Value<'a> {
    Null,
    Bool(bool),
    Number(f64),
    Text(Cow<'a, str>),
    Array(Vec<Value<'a>>),
    Object(Object<'a>),
}
impl<'a> Value<'a> {
    pub fn object(&self) -> Option<&Object<'a>> {
        if let Value::Object(o) = self {
            Some(o)
        } else {
            None
        }
    }
    pub fn string(&self) -> Option<&str> {
        if let Value::Text(t) = self {
            Some(t)
        } else {
            None
        }
    }
    pub fn array(&self) -> Option<&[Value<'a>]> {
        if let Value::Array(v) = self {
            Some(v)
        } else {
            None
        }
    }
    pub fn number(&self) -> Option<f64> {
        if let Value::Number(n) = self {
            Some(*n)
        } else {
            None
        }
    }
    pub fn index(&self) -> Option<usize> {
        self.number()
            .filter(|n| n.fract() == 0.0 && (0.0..=i32::MAX as f64).contains(n))
            .map(|n| n as usize)
    }
}
pub trait Fields<'a> {
    fn object(&self, k: &str) -> Option<&Object<'a>>;
    fn string(&self, k: &str) -> Option<&str>;
    fn index(&self, k: &str) -> Option<usize>;
    fn boolean(&self, k: &str) -> Option<bool>;
    fn list(&self, k: &str, limit: usize) -> Result<Vec<&Object<'a>>>;
    fn optional(&self, k: &str, count: usize, what: &str) -> Result<Option<usize>>;
    fn required(&self, k: &str, count: usize, what: &str) -> Result<usize> {
        self.optional(k, count, what)?
            .ok_or_else(|| Malformed(format!("{what} has no {k}")))
    }
}
impl<'a> Fields<'a> for Object<'a> {
    fn object(&self, k: &str) -> Option<&Object<'a>> {
        self.get(k)?.object()
    }
    fn string(&self, k: &str) -> Option<&str> {
        self.get(k)?.string()
    }
    fn index(&self, k: &str) -> Option<usize> {
        self.get(k)?.index()
    }
    fn boolean(&self, k: &str) -> Option<bool> {
        if let Value::Bool(b) = self.get(k)? {
            Some(*b)
        } else {
            None
        }
    }
    fn list(&self, k: &str, limit: usize) -> Result<Vec<&Object<'a>>> {
        let Some(v) = self.get(k) else {
            return Ok(Vec::new());
        };
        let list = v
            .array()
            .ok_or_else(|| Malformed(format!("{k} is not an array")))?;
        if list.len() > limit {
            return Err(LimitExceeded(format!("more than {limit} {k}")));
        }
        list.iter()
            .map(|v| {
                v.object()
                    .ok_or_else(|| Malformed(format!("{k} entry is not an object")))
            })
            .collect()
    }
    fn optional(&self, k: &str, count: usize, what: &str) -> Result<Option<usize>> {
        self.get(k)
            .map(|v| {
                v.index()
                    .filter(|&i| i < count)
                    .ok_or_else(|| Malformed(format!("{what} {k} is out of range")))
            })
            .transpose()
    }
}
fn value<'a>(s: &mut Scanner<'a>, depth: usize) -> Option<Value<'a>> {
    Some(
        match s.read_value_start(depth > 0, NumberMode::Exact, false)? {
            ValueStart::Null => Value::Null,
            ValueStart::Bool(b) => Value::Bool(b),
            ValueStart::String(t) => Value::Text(t),
            ValueStart::Number(n) => Value::Number(match n {
                Number::Int(i) => i as f64,
                Number::Double(v) => v,
            }),
            ValueStart::Object => {
                let mut object = Object::new();
                if !s.take(b'}') {
                    loop {
                        let k = s.read_string(false)?;
                        if !s.take_member_separator() {
                            return None;
                        }
                        let field = value(s, depth - 1)?;
                        if cfg!(target_vendor = "apple") {
                            object.entry(k).or_insert(field);
                        } else {
                            object.insert(k, field);
                        }
                        if s.take_container_end(b'}', true)? {
                            break;
                        }
                    }
                }
                Value::Object(object)
            }
            ValueStart::Array => {
                let mut list = Vec::new();
                if !s.take(b']') {
                    loop {
                        list.push(value(s, depth - 1)?);
                        if s.take_container_end(b']', true)? {
                            break;
                        }
                    }
                }
                Value::Array(list)
            }
        },
    )
}
fn foundation_string_bytes(data: &[u8]) -> Option<String> {
    let mut rest = data;
    let mut bytes = 0usize;
    while let Err(e) = std::str::from_utf8(rest) {
        let invalid = e.valid_up_to();
        if rest[invalid] != 0xa9 {
            return None;
        }
        rest = &rest[invalid + 1..];
        bytes += 1;
    }
    if bytes == 0 {
        return None;
    }
    Some(String::from_utf8_lossy(data).into_owned())
}
fn owned(value: Value<'_>) -> Value<'static> {
    match value {
        Value::Object(o) => Value::Object(owned_object(o)),
        Value::Array(a) => Value::Array(a.into_iter().map(owned).collect()),
        Value::Text(t) => Value::Text(Cow::Owned(t.into_owned())),
        Value::Bool(n) => Value::Bool(n),
        Value::Number(n) => Value::Number(n),
        Value::Null => Value::Null,
    }
}
fn owned_object(o: Object<'_>) -> Object<'static> {
    o.into_iter()
        .map(|(k, v)| (Cow::Owned(k.into_owned()), owned(v)))
        .collect()
}
pub fn parse(data: &[u8], depth: usize) -> Result<Object<'_>> {
    let mut scanner = Scanner::new(data, true);
    scanner.skip_whitespace();
    if let Some(v) = value(&mut scanner, depth.min(128)) {
        scanner.skip_whitespace();
        if scanner.is_at_end() {
            match v {
                Value::Object(o) => return Ok(o),
                Value::Array(_) => return Err(Malformed("JSON root is not an object".into())),
                _ => {}
            }
        }
    }
    let mut nesting = 0i64;
    let mut string = false;
    let mut escape = false;
    for &b in data {
        if b == 0 {
            return Err(LimitExceeded(format!(
                "JSON nesting is deeper than {depth}"
            )));
        }
        if string {
            if escape {
                escape = false
            } else if b == b'\\' {
                escape = true
            } else if b == b'"' {
                string = false
            }
        } else {
            match b {
                b'"' => string = true,
                b'{' | b'[' => nesting += 1,
                b'}' | b']' => nesting -= 1,
                _ => {}
            }
            if nesting < 0 || nesting as usize > depth {
                return Err(LimitExceeded(format!(
                    "JSON nesting is deeper than {depth}"
                )));
            }
        }
    }
    if cfg!(target_vendor = "apple")
        && data.contains(&0xa9)
        && let Some(text) = foundation_string_bytes(data)
    {
        return parse(text.as_bytes(), depth).map(owned_object);
    }
    Err(Malformed("JSON does not parse".into()))
}
