//! The legacy decoders' error words (app/src/lib/contract/decode.ts), so a
//! refusal reads the same from Rust as from Node: `<path>: <message>`, with
//! `$` for the root, and a value's kind as JavaScript's `typeof` names it.
use serde_json::Value;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodeError {
    pub path: String,
    pub message: String,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = if self.path.is_empty() {
            "$"
        } else {
            &self.path
        };
        write!(f, "{path}: {}", self.message)
    }
}

impl std::error::Error for DecodeError {}

pub fn err<T>(path: &str, message: impl Into<String>) -> Result<T, DecodeError> {
    Err(DecodeError {
        path: path.to_owned(),
        message: message.into(),
    })
}

/// `typeof`, with null and arrays told apart; an absent key is `undefined`.
pub fn kind(v: Option<&Value>) -> &'static str {
    match v {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Array(_)) => "array",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Object(_)) => "object",
    }
}

/// A key of an object decoder: `k` at the root, `p.k` below it.
pub fn field(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

pub fn string<'a>(v: Option<&'a Value>, path: &str) -> Result<&'a str, DecodeError> {
    match v {
        Some(Value::String(s)) => Ok(s),
        other => err(path, format!("expected a string, got {}", kind(other))),
    }
}

pub fn number(v: Option<&Value>, path: &str) -> Result<f64, DecodeError> {
    match v.and_then(Value::as_f64) {
        Some(n) if n.is_finite() => Ok(n),
        _ => err(path, format!("expected a finite number, got {}", kind(v))),
    }
}

pub fn boolean(v: Option<&Value>, path: &str) -> Result<bool, DecodeError> {
    match v {
        Some(Value::Bool(b)) => Ok(*b),
        other => err(path, format!("expected a boolean, got {}", kind(other))),
    }
}

pub fn object<'a>(
    v: Option<&'a Value>,
    path: &str,
) -> Result<&'a serde_json::Map<String, Value>, DecodeError> {
    match v {
        Some(Value::Object(m)) => Ok(m),
        other => err(path, format!("expected an object, got {}", kind(other))),
    }
}

/// `literal(...)`: one of the words, quoting what came as JSON.stringify does
/// (`undefined` stringifies to nothing, so the message ends `got undefined`).
pub fn literal<'a>(
    v: Option<&'a Value>,
    path: &str,
    allowed: &[&str],
) -> Result<&'a str, DecodeError> {
    if let Some(Value::String(s)) = v {
        if allowed.contains(&s.as_str()) {
            return Ok(s);
        }
    }
    let got = match v {
        None => "undefined".to_owned(),
        Some(v) => v.to_string(),
    };
    err(
        path,
        format!("expected one of {}, got {got}", allowed.join(" | ")),
    )
}

/// A string's length as JavaScript counts it (UTF-16 code units).
pub fn js_len(s: &str) -> usize {
    s.encode_utf16().count()
}
