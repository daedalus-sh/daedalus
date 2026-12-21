//! `communications.bridge_report` and `communications.matrix_report`: the
//! status files the Proton Mail Bridge supervisor and the Matrix stack's
//! helper write, read as the app reads them (`readBridge` and `readMatrix` in
//! `app/src/modules/communications/data/`, through `readSnapshot` in
//! `app/src/host/contract/snapshot.ts`).
//!
//! The reply must be the bytes Node writes. Node parses the file with
//! `JSON.parse`, decodes it with its combinators (`lib/contract/decode.ts`),
//! which rebuild each object in the decoder's key order and drop unknown
//! keys, and the reply goes out through `JSON.stringify`. So this module
//! keeps JavaScript's value model for the length of one read: objects in
//! insertion order (a repeated key keeps its first place and its last
//! value), strings as UTF-16 code units (a lone surrogate survives the
//! round trip), numbers as doubles, printed as `Number::toString` prints
//! them. A decode failure answers the same one-line message, path first.
//!
//! The files name subjects, senders and addresses. Nothing here logs them,
//! and nothing from a file reaches anything but the authorized reply.
use super::operations::{OpError, Reply};
use serde_json::value::RawValue;
use std::path::Path;
use tokio::io::AsyncReadExt;

/// Four missed heartbeats (`REPORTING_MS` in both loaders).
const REPORTING_MS: f64 = 120_000.0;
/// Larger than either producer writes by two orders of magnitude. A larger
/// file is a failed read (an empty 500), never a truncated answer.
pub(super) const MAX_FILE: u64 = 8 * 1024 * 1024;
/// Nesting beyond this is a failed read. Neither document nests past 6.
const MAX_DEPTH: usize = 256;

// ── JavaScript values ───────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq)]
pub(super) enum J {
    Null,
    Bool(bool),
    Num(f64),
    Str(Vec<u16>),
    Arr(Vec<J>),
    /// Insertion order, as `JSON.parse` defines the properties.
    Obj(Vec<(Vec<u16>, J)>),
}
fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
impl J {
    fn get(&self, key: &str) -> Option<&J> {
        let J::Obj(fields) = self else { return None };
        let key = utf16(key);
        fields.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }
}

/// `JSON.parse`: ECMA-404 exactly, numbers as correctly rounded doubles
/// (an overflow is an infinity, as in JavaScript).
pub(super) fn parse(text: &str) -> Option<J> {
    let mut p = Parser {
        s: text.as_bytes(),
        i: 0,
        depth: 0,
    };
    p.ws();
    let v = p.value()?;
    p.ws();
    (p.i == p.s.len()).then_some(v)
}
struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    depth: usize,
}
impl Parser<'_> {
    fn ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.s.get(self.i) {
            self.i += 1;
        }
    }
    fn eat(&mut self, word: &[u8]) -> Option<()> {
        self.s[self.i..]
            .starts_with(word)
            .then(|| self.i += word.len())
    }
    fn value(&mut self) -> Option<J> {
        match *self.s.get(self.i)? {
            b'n' => self.eat(b"null").map(|_| J::Null),
            b't' => self.eat(b"true").map(|_| J::Bool(true)),
            b'f' => self.eat(b"false").map(|_| J::Bool(false)),
            b'"' => self.string().map(J::Str),
            b'[' | b'{' => {
                self.depth += 1;
                if self.depth > MAX_DEPTH {
                    return None;
                }
                let v = if self.s[self.i] == b'[' {
                    self.array()
                } else {
                    self.object()
                };
                self.depth -= 1;
                v
            }
            _ => self.number().map(J::Num),
        }
    }
    fn array(&mut self) -> Option<J> {
        self.i += 1;
        let mut items = vec![];
        self.ws();
        if self.eat(b"]").is_some() {
            return Some(J::Arr(items));
        }
        loop {
            self.ws();
            items.push(self.value()?);
            self.ws();
            if self.eat(b",").is_none() {
                self.eat(b"]")?;
                return Some(J::Arr(items));
            }
        }
    }
    fn object(&mut self) -> Option<J> {
        self.i += 1;
        let mut fields: Vec<(Vec<u16>, J)> = vec![];
        self.ws();
        if self.eat(b"}").is_some() {
            return Some(J::Obj(fields));
        }
        loop {
            self.ws();
            if self.s.get(self.i) != Some(&b'"') {
                return None;
            }
            let key = self.string()?;
            self.ws();
            self.eat(b":")?;
            self.ws();
            let value = self.value()?;
            match fields.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1 = value,
                None => fields.push((key, value)),
            }
            self.ws();
            if self.eat(b",").is_none() {
                self.eat(b"}")?;
                return Some(J::Obj(fields));
            }
        }
    }
    fn string(&mut self) -> Option<Vec<u16>> {
        self.i += 1;
        let mut out = vec![];
        loop {
            let b = *self.s.get(self.i)?;
            match b {
                b'"' => {
                    self.i += 1;
                    return Some(out);
                }
                b'\\' => {
                    let e = *self.s.get(self.i + 1)?;
                    self.i += 2;
                    out.push(match e {
                        b'"' => 0x22,
                        b'\\' => 0x5c,
                        b'/' => 0x2f,
                        b'b' => 0x08,
                        b'f' => 0x0c,
                        b'n' => 0x0a,
                        b'r' => 0x0d,
                        b't' => 0x09,
                        b'u' => {
                            let hex = std::str::from_utf8(self.s.get(self.i..self.i + 4)?).ok()?;
                            if !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
                                return None;
                            }
                            self.i += 4;
                            u16::from_str_radix(hex, 16).ok()?
                        }
                        _ => return None,
                    });
                }
                0..=0x1f => return None,
                _ => {
                    // The text is UTF-8 (a lossy decode of the file, as
                    // readFile 'utf8' makes it): take one whole character.
                    let rest = std::str::from_utf8(&self.s[self.i..]).ok();
                    let c = match rest {
                        Some(r) => r.chars().next()?,
                        None => {
                            let len = utf8_len(b);
                            std::str::from_utf8(self.s.get(self.i..self.i + len)?)
                                .ok()?
                                .chars()
                                .next()?
                        }
                    };
                    self.i += c.len_utf8();
                    let mut buf = [0; 2];
                    out.extend_from_slice(c.encode_utf16(&mut buf));
                }
            }
        }
    }
    fn number(&mut self) -> Option<f64> {
        let start = self.i;
        self.eat(b"-");
        match self.s.get(self.i)? {
            b'0' => self.i += 1,
            b'1'..=b'9' => self.digits(),
            _ => return None,
        }
        if self.eat(b".").is_some() {
            if !self.s.get(self.i)?.is_ascii_digit() {
                return None;
            }
            self.digits();
        }
        if let Some(b'e' | b'E') = self.s.get(self.i) {
            self.i += 1;
            if let Some(b'+' | b'-') = self.s.get(self.i) {
                self.i += 1;
            }
            if !self.s.get(self.i)?.is_ascii_digit() {
                return None;
            }
            self.digits();
        }
        std::str::from_utf8(&self.s[start..self.i])
            .ok()?
            .parse()
            .ok()
    }
    fn digits(&mut self) {
        while self.s.get(self.i).is_some_and(u8::is_ascii_digit) {
            self.i += 1;
        }
    }
}
fn utf8_len(first: u8) -> usize {
    match first {
        0xf0.. => 4,
        0xe0.. => 3,
        _ => 2,
    }
}

/// `Number.prototype.toString()` (and so `String(n)`), for any double.
pub(super) fn number(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n == 0.0 {
        return "0".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    let sign = if n < 0.0 { "-" } else { "" };
    // The shortest digits that round-trip, as both languages choose them.
    let sci = format!("{:e}", n.abs());
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let k = digits.len() as i32;
    let n_ = exp.parse::<i32>().unwrap_or(0) + 1;
    let body = if k <= n_ && n_ <= 21 {
        format!("{digits}{}", "0".repeat((n_ - k) as usize))
    } else if 0 < n_ && n_ <= 21 {
        format!("{}.{}", &digits[..n_ as usize], &digits[n_ as usize..])
    } else if -6 < n_ && n_ <= 0 {
        format!("0.{}{digits}", "0".repeat((-n_) as usize))
    } else {
        let e = n_ - 1;
        let e = if e < 0 {
            format!("-{}", -e)
        } else {
            format!("+{e}")
        };
        if k == 1 {
            format!("{digits}e{e}")
        } else {
            format!("{}.{}e{e}", &digits[..1], &digits[1..])
        }
    };
    format!("{sign}{body}")
}

/// `JSON.stringify(v)`, `undefined` included (the decoders' messages
/// quote it), with JavaScript's property order: array-index keys first,
/// ascending, then the rest as inserted.
pub(super) fn stringify(v: Option<&J>) -> String {
    let mut out = String::new();
    match v {
        None => out.push_str("undefined"),
        Some(v) => write(&mut out, v),
    }
    out
}
pub(super) fn index_key(key: &[u16]) -> Option<u32> {
    let s = String::from_utf16(key).ok()?;
    let n: u32 = s.parse().ok()?;
    (n != u32::MAX && n.to_string() == s).then_some(n)
}
fn write(out: &mut String, v: &J) {
    match v {
        J::Null => out.push_str("null"),
        J::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        J::Num(n) if n.is_finite() => out.push_str(&number(*n)),
        J::Num(_) => out.push_str("null"),
        J::Str(s) => quote(out, s),
        J::Arr(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(out, item);
            }
            out.push(']');
        }
        J::Obj(fields) => {
            let mut order: Vec<&(Vec<u16>, J)> = fields.iter().collect();
            let mut indices: Vec<_> = order
                .iter()
                .filter_map(|f| index_key(&f.0).map(|n| (n, *f)))
                .collect();
            indices.sort_by_key(|(n, _)| *n);
            order.retain(|f| index_key(&f.0).is_none());
            out.push('{');
            for (i, (key, value)) in indices
                .into_iter()
                .map(|(_, f)| f)
                .chain(order)
                .map(|f| (&f.0, &f.1))
                .enumerate()
            {
                if i > 0 {
                    out.push(',');
                }
                quote(out, key);
                out.push(':');
                write(out, value);
            }
            out.push('}');
        }
    }
}
/// QuoteJSONString: the seven short escapes, `\u00xx` for the other
/// controls and for a lone surrogate, everything else as itself.
pub(super) fn quote(out: &mut String, s: &[u16]) {
    use std::fmt::Write;
    out.push('"');
    for unit in char::decode_utf16(s.iter().copied()) {
        match unit {
            Ok('"') => out.push_str("\\\""),
            Ok('\\') => out.push_str("\\\\"),
            Ok('\u{8}') => out.push_str("\\b"),
            Ok('\t') => out.push_str("\\t"),
            Ok('\n') => out.push_str("\\n"),
            Ok('\u{c}') => out.push_str("\\f"),
            Ok('\r') => out.push_str("\\r"),
            Ok(c) if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            Ok(c) => out.push(c),
            Err(e) => {
                let _ = write!(out, "\\u{:04x}", e.unpaired_surrogate());
            }
        }
    }
    out.push('"');
}

// ── the decoders of lib/contract/decode.ts ──────────────────────────────────

/// A `DecodeError`'s message: the path (`$` for the root), then the reason.
pub(super) type Decoded = Result<J, String>;
fn fail(path: &str, message: impl std::fmt::Display) -> String {
    format!("{}: {message}", if path.is_empty() { "$" } else { path })
}
fn kind(v: Option<&J>) -> &'static str {
    match v {
        None => "undefined",
        Some(J::Null) => "null",
        Some(J::Arr(_)) => "array",
        Some(J::Bool(_)) => "boolean",
        Some(J::Num(_)) => "number",
        Some(J::Str(_)) => "string",
        Some(J::Obj(_)) => "object",
    }
}

#[derive(Clone, Copy)]
pub(super) enum Fallback {
    Null,
    Empty,
    False,
    /// `[]`: `optional(arrayOf(…), [])`.
    EmptyList,
}
/// The combinators, as data: each document's shape is a constant below.
#[derive(Clone, Copy)]
pub(super) enum S {
    Str,
    Num,
    Int,
    Bool,
    OneOf(&'static [&'static str]),
    Nullable(&'static S),
    Optional(&'static S, Fallback),
    /// The loaders' `list`: Go writes an empty slice it never made as null.
    List(&'static S),
    /// `arrayOf`: an array and nothing else.
    Arr(&'static S),
    Obj(&'static [(&'static str, S)]),
    /// Bridge's settings: absent or null is `{}`, and a key the document
    /// leaves out is left out (the `absent` decoders, then the filter).
    Settings(&'static [&'static str]),
    /// The schema field: exactly this number, or `expected <words> N, got …`.
    Version(f64, &'static str),
    /// A decoder that never throws (T3 Code's `update`): anything passes.
    Any,
}
pub(super) fn decode(shape: &S, v: Option<&J>, path: &str) -> Decoded {
    match *shape {
        S::Str => match v {
            Some(J::Str(s)) => Ok(J::Str(s.clone())),
            _ => Err(fail(path, format!("expected a string, got {}", kind(v)))),
        },
        S::Num => match v {
            Some(J::Num(n)) if n.is_finite() => Ok(J::Num(*n)),
            _ => Err(fail(
                path,
                format!("expected a finite number, got {}", kind(v)),
            )),
        },
        S::Int => match v {
            Some(J::Num(n)) => {
                if n.fract() != 0.0 || !n.is_finite() || n.abs() > 9_007_199_254_740_991.0 {
                    return Err(fail(
                        path,
                        format!("expected a whole number below 2^53, got {}", number(*n)),
                    ));
                }
                Ok(J::Num(if *n == 0.0 { 0.0 } else { *n }))
            }
            _ => Err(fail(
                path,
                format!("expected a whole number, got {}", kind(v)),
            )),
        },
        S::Bool => match v {
            Some(J::Bool(b)) => Ok(J::Bool(*b)),
            _ => Err(fail(path, format!("expected a boolean, got {}", kind(v)))),
        },
        S::OneOf(words) => match v {
            Some(J::Str(s)) if words.iter().any(|w| utf16(w) == *s) => Ok(J::Str(s.clone())),
            _ => Err(fail(
                path,
                format!(
                    "expected one of {}, got {}",
                    words.join(" | "),
                    stringify(v)
                ),
            )),
        },
        S::Nullable(inner) => match v {
            Some(J::Null) => Ok(J::Null),
            _ => decode(inner, v, path),
        },
        S::Optional(inner, fallback) => match v {
            None => Ok(match fallback {
                Fallback::Null => J::Null,
                Fallback::Empty => J::Str(vec![]),
                Fallback::False => J::Bool(false),
                Fallback::EmptyList => J::Arr(vec![]),
            }),
            _ => decode(inner, v, path),
        },
        S::List(inner) => match v {
            None | Some(J::Null) => Ok(J::Arr(vec![])),
            Some(J::Arr(items)) => items
                .iter()
                .enumerate()
                .map(|(i, item)| decode(inner, Some(item), &format!("{path}[{i}]")))
                .collect::<Result<_, _>>()
                .map(J::Arr),
            _ => Err(fail(path, format!("expected an array, got {}", kind(v)))),
        },
        S::Arr(inner) => match v {
            Some(J::Arr(items)) => items
                .iter()
                .enumerate()
                .map(|(i, item)| decode(inner, Some(item), &format!("{path}[{i}]")))
                .collect::<Result<_, _>>()
                .map(J::Arr),
            _ => Err(fail(path, format!("expected an array, got {}", kind(v)))),
        },
        S::Obj(fields) => {
            let Some(source @ J::Obj(_)) = v else {
                return Err(fail(path, format!("expected an object, got {}", kind(v))));
            };
            fields
                .iter()
                .map(|(key, field)| {
                    let child = if path.is_empty() {
                        key.to_string()
                    } else {
                        format!("{path}.{key}")
                    };
                    Ok((utf16(key), decode(field, source.get(key), &child)?))
                })
                .collect::<Result<_, String>>()
                .map(J::Obj)
        }
        S::Settings(keys) => {
            let source = match v {
                None | Some(J::Null) => return Ok(J::Obj(vec![])),
                Some(source @ J::Obj(_)) => source,
                _ => return Err(fail(path, format!("expected an object, got {}", kind(v)))),
            };
            let mut out = vec![];
            for key in keys {
                let child = if path.is_empty() {
                    key.to_string()
                } else {
                    format!("{path}.{key}")
                };
                let Some(raw) = source.get(key) else { continue };
                // keychain is a string; every other setting a boolean.
                let field = if *key == "keychain" { S::Str } else { S::Bool };
                out.push((utf16(key), decode(&field, Some(raw), &child)?));
            }
            Ok(J::Obj(out))
        }
        S::Any => Ok(v.cloned().unwrap_or(J::Null)),
        S::Version(expected, words) => match v {
            Some(J::Num(n)) if *n == expected => Ok(J::Num(expected)),
            _ => Err(fail(
                path,
                format!(
                    "expected {words} {}, got {}",
                    number(expected),
                    stringify(v)
                ),
            )),
        },
    }
}

// ── the two documents ────────────────────────────────────────────────────────

const OPT_STR: S = S::Optional(&S::Str, Fallback::Empty);
const OPT_NULL_INT: S = S::Optional(&S::Nullable(&S::Int), Fallback::Null);
const ENDPOINT: S = S::Obj(&[("port", S::Int), ("ssl", S::Bool)]);
const MAILBOX: S = S::Obj(&[
    ("readAt", S::Str),
    ("error", S::Optional(&S::Nullable(&S::Str), Fallback::Null)),
    (
        "folders",
        S::List(&S::Obj(&[
            ("name", S::Str),
            ("kind", S::OneOf(&["system", "folder", "label"])),
            ("messages", S::Int),
            ("unseen", S::Int),
        ])),
    ),
    (
        "days",
        S::List(&S::Obj(&[
            ("day", S::Str),
            ("received", S::Int),
            ("sent", S::Int),
        ])),
    ),
    ("windowCapped", S::Optional(&S::Bool, Fallback::False)),
    (
        "topSenders",
        S::List(&S::Obj(&[
            ("address", S::Str),
            ("name", OPT_STR),
            ("count", S::Int),
        ])),
    ),
    (
        "recent",
        S::List(&S::Obj(&[
            ("date", S::Str),
            ("fromName", OPT_STR),
            ("fromAddress", OPT_STR),
            ("subject", OPT_STR),
            ("unread", S::Bool),
            ("flagged", S::Bool),
            ("attachments", S::Bool),
        ])),
    ),
]);
const ACCOUNT: S = S::Obj(&[
    ("id", S::Str),
    ("username", S::Str),
    ("state", S::OneOf(&["connected", "locked", "signed-out"])),
    ("splitMode", S::Bool),
    ("addresses", S::List(&S::Str)),
    ("usedBytes", S::Num),
    ("totalBytes", S::Num),
    (
        "sync",
        S::Obj(&[
            ("state", S::OneOf(&["syncing", "idle"])),
            ("progress", S::Num),
            ("elapsedMs", S::Num),
            ("remainingMs", S::Num),
            ("startedAt", S::Nullable(&S::Str)),
            ("finishedAt", S::Nullable(&S::Str)),
            (
                "lastDurationMs",
                S::Optional(&S::Nullable(&S::Num), Fallback::Null),
            ),
        ]),
    ),
    (
        "mailbox",
        S::Optional(&S::Nullable(&MAILBOX), Fallback::Null),
    ),
]);
/// `bridgeStatus` (bridge.ts).
const BRIDGE: S = S::Obj(&[
    ("schemaVersion", S::Version(2.0, "schema version")),
    ("phase", S::OneOf(&["starting", "running"])),
    ("startedAt", S::Str),
    ("updatedAt", S::Str),
    ("version", S::Str),
    ("online", S::Nullable(&S::Bool)),
    ("imap", ENDPOINT),
    ("smtp", ENDPOINT),
    (
        "settings",
        S::Settings(&[
            "keychain",
            "allMailVisible",
            "alternativeRouting",
            "telemetryDisabled",
            "automaticUpdates",
            "earlyAccess",
        ]),
    ),
    (
        "disk",
        S::Optional(
            &S::Nullable(&S::Obj(&[
                ("messageStoreBytes", S::Num),
                ("indexBytes", S::Num),
                ("measuredAt", S::Str),
            ])),
            Fallback::Null,
        ),
    ),
    ("users", S::List(&ACCOUNT)),
    (
        "events",
        S::List(&S::Obj(&[
            ("at", S::Str),
            ("kind", S::Str),
            ("detail", OPT_STR),
        ])),
    ),
]);
const MATRIX_BRIDGE: S = S::Obj(&[
    ("ready", S::Bool),
    ("bot", OPT_STR),
    ("commandPrefix", OPT_STR),
    (
        "logins",
        S::List(&S::Obj(&[
            ("id", S::Str),
            ("name", OPT_STR),
            ("phone", OPT_STR),
            ("state", S::Str),
            ("error", OPT_STR),
            ("message", OPT_STR),
            ("since", OPT_NULL_INT),
        ])),
    ),
    ("error", OPT_STR),
]);
/// `matrixStatus` (matrix.ts).
const MATRIX: S = S::Obj(&[
    ("schema", S::Version(1.0, "schema")),
    ("generatedAt", S::Str),
    (
        "homeserver",
        S::Obj(&[
            ("serverName", S::Str),
            ("healthy", S::Bool),
            ("version", OPT_STR),
            ("error", OPT_STR),
        ]),
    ),
    (
        "operator",
        S::Obj(&[
            ("mxid", S::Str),
            ("signedIn", S::Bool),
            ("joinedRooms", OPT_NULL_INT),
            ("error", OPT_STR),
        ]),
    ),
    ("whatsapp", MATRIX_BRIDGE),
    (
        "linkedin",
        S::Optional(&S::Nullable(&MATRIX_BRIDGE), Fallback::Null),
    ),
]);
const ENVELOPE: S = S::Obj(&[
    ("daedalusExport", S::Num),
    ("schemaVersion", S::Num),
    ("generatedAt", OPT_STR),
]);

#[derive(Clone, Copy)]
pub(super) enum Report {
    /// `readBridge`: its clock is `updatedAt`.
    Bridge,
    /// `readMatrix`: its clock is `generatedAt`.
    Matrix,
}
impl Report {
    fn shape(self) -> &'static S {
        match self {
            Self::Bridge => &BRIDGE,
            Self::Matrix => &MATRIX,
        }
    }
    fn clock(self) -> &'static str {
        match self {
            Self::Bridge => "updatedAt",
            Self::Matrix => "generatedAt",
        }
    }
}

/// The report, at `now` (milliseconds since the epoch), for the file at
/// `path`; no path is a box that mounts none. `Err` only for a file this
/// reader will not hold (larger than `MAX_FILE`, or unreadable after it
/// opened): the reply is then Node's empty 500.
pub(super) async fn read(report: Report, path: Option<&Path>, now: f64) -> Reply {
    let Some(path) = path else {
        return Ok(reply(None, None, false));
    };
    // readFile and stat: any failure to open (missing, a directory, no
    // permission) is a file that is not there.
    let Ok(file) = tokio::fs::File::open(path).await else {
        return Ok(reply(None, None, false));
    };
    match file.metadata().await {
        Ok(m) if m.is_file() => {}
        _ => return Ok(reply(None, None, false)),
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| OpError::Failed)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(OpError::Failed);
    }
    Ok(of_bytes(report, &bytes, now))
}

/// The read of the file's bytes. Pure, so the parity test drives it.
pub(super) fn of_bytes(report: Report, bytes: &[u8], now: f64) -> Box<RawValue> {
    let text = String::from_utf8_lossy(bytes);
    let Some(document) = parse(&text) else {
        return reply(None, Some("unparseable JSON".into()), false);
    };
    let payload = if document.get("daedalusExport").is_some() {
        if let Err(message) = decode(&ENVELOPE, Some(&document), "") {
            return reply(None, Some(message), false);
        }
        document.get("data").cloned()
    } else {
        Some(document)
    };
    match decode(&S::Nullable(report.shape()), payload.as_ref(), "") {
        Err(message) => reply(None, Some(message), false),
        Ok(J::Null) => reply(None, None, false),
        Ok(status) => {
            let at = match status.get(report.clock()) {
                Some(J::Str(s)) => String::from_utf16(s).ok().and_then(|s| date_parse(&s)),
                _ => None,
            };
            let reporting = at.is_some_and(|at| now - at <= REPORTING_MS);
            reply(Some(status), None, reporting)
        }
    }
}
/// `{ status, reporting, error }`, the key order `reportOf` builds.
fn reply(status: Option<J>, error: Option<String>, reporting: bool) -> Box<RawValue> {
    let value = J::Obj(vec![
        (utf16("status"), status.unwrap_or(J::Null)),
        (utf16("reporting"), J::Bool(reporting)),
        (utf16("error"), error.map_or(J::Null, |e| J::Str(utf16(&e)))),
    ]);
    RawValue::from_string(stringify(Some(&value))).expect("stringify writes JSON")
}

/// `Date.parse` for the date-time strings ECMAScript defines (`YYYY`,
/// `YYYY-MM`, `YYYY-MM-DD`, `±YYYYYY`, each optionally `THH:mm`,
/// `THH:mm:ss`, `THH:mm:ss.f…`, then `Z` or `±HH:mm`), milliseconds since
/// the epoch. Digits past the third of a fraction are dropped, as V8 drops
/// them; a date alone is UTC, a date and time with no offset local time.
/// Anything else is NaN here; V8's legacy fallback reads some other
/// spellings, which neither producer writes (both write RFC 3339 in UTC).
pub(super) fn date_parse(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    let mut i = 0;
    let num = |i: &mut usize, n: usize| -> Option<i64> {
        let d = b.get(*i..*i + n)?;
        if !d.iter().all(u8::is_ascii_digit) {
            return None;
        }
        *i += n;
        std::str::from_utf8(d).ok()?.parse().ok()
    };
    let year = match b.first()? {
        b'+' | b'-' => {
            let negative = b[0] == b'-';
            i = 1;
            let y = num(&mut i, 6)?;
            if negative && y == 0 {
                return None;
            }
            if negative {
                -y
            } else {
                y
            }
        }
        _ => num(&mut i, 4)?,
    };
    let (mut month, mut day) = (1, 1);
    if b.get(i) == Some(&b'-') {
        i += 1;
        month = num(&mut i, 2)?;
        if b.get(i) == Some(&b'-') {
            i += 1;
            day = num(&mut i, 2)?;
        }
    }
    if !(1..=12).contains(&month) || !(1..=days_in(year, month)).contains(&day) {
        return None;
    }
    let date_only = i == b.len();
    let (mut h, mut m, mut sec, mut ms) = (0, 0, 0, 0);
    let mut offset: Option<i64> = if date_only { Some(0) } else { None };
    if !date_only {
        if b.get(i) != Some(&b'T') {
            return None;
        }
        i += 1;
        h = num(&mut i, 2)?;
        if b.get(i) != Some(&b':') {
            return None;
        }
        i += 1;
        m = num(&mut i, 2)?;
        if b.get(i) == Some(&b':') {
            i += 1;
            sec = num(&mut i, 2)?;
            if b.get(i) == Some(&b'.') {
                i += 1;
                let start = i;
                while b.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1;
                }
                if i == start {
                    return None;
                }
                let frac = &s[start..i];
                let padded = format!("{:0<3}", &frac[..frac.len().min(3)]);
                ms = padded.parse().ok()?;
            }
        }
        match b.get(i) {
            None => {}
            Some(b'Z') => {
                i += 1;
                offset = Some(0);
            }
            Some(&c @ (b'+' | b'-')) => {
                i += 1;
                let oh = num(&mut i, 2)?;
                if b.get(i) != Some(&b':') {
                    return None;
                }
                i += 1;
                let om = num(&mut i, 2)?;
                if oh > 23 || om > 59 {
                    return None;
                }
                let minutes = oh * 60 + om;
                offset = Some(if c == b'+' { minutes } else { -minutes });
            }
            Some(_) => return None,
        }
        if i != b.len() {
            return None;
        }
        let midnight = h == 24 && m == 0 && sec == 0 && ms == 0;
        if !(h < 24 || midnight) || m > 59 || sec > 59 {
            return None;
        }
    }
    let days = days_from_civil(year, month, day);
    let local = ((days * 24 + h) * 60 + m) * 60_000 + sec * 1000 + ms;
    let utc = match offset {
        Some(minutes) => local - minutes * 60_000,
        None => {
            use chrono::TimeZone;
            let naive = chrono::DateTime::from_timestamp_millis(local)?.naive_utc();
            chrono::Local
                .from_local_datetime(&naive)
                .earliest()?
                .timestamp_millis()
        }
    };
    // The time value's range: ±8.64e15 ms.
    (utc.abs() <= 8_640_000_000_000_000).then_some(utc as f64)
}
fn days_in(year: i64, month: i64) -> i64 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}
/// Days since 1970-01-01 of a proleptic Gregorian date.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

// ── T3 Code's status file ────────────────────────────────────────────────────

/// `t3code.t3_restart_confirm` (`app/src/host/t3code.ts`, `restartConfirm` in
/// `app/src/lib/dashboard/t3code.ts`): what the Restart confirm says, from the
/// status file the T3 Code stack's timer writes. The file decodes whole, as
/// the app's `t3Status` decodes it, or it is no reading.
pub(super) mod t3 {
    use super::{date_parse, decode, number, parse, utf16, Fallback, ENVELOPE, J, S};

    /// Five missed runs of a two-minute timer (`STALE_MS`).
    const STALE_MS: f64 = 600_000.0;
    const OSTR: S = S::Optional(&S::Nullable(&S::Str), Fallback::Null);
    const ONUM: S = S::Optional(&S::Num, Fallback::Null);
    const OSTRING: S = S::Optional(&S::Str, Fallback::Empty);
    const OBOOL: S = S::Optional(&S::Bool, Fallback::False);
    const THREAD: S = S::Obj(&[
        ("title", OSTRING),
        ("project", OSTR),
        ("status", OSTRING),
        // `threadState`: any string; an unknown one reads as idle.
        ("state", OSTRING),
        ("mode", OSTR),
        ("model", OSTR),
        ("updatedAt", OSTR),
        ("startedAt", OSTR),
        ("error", OSTR),
    ]);
    const STATUS: S = S::Obj(&[
        ("schemaVersion", S::Version(1.0, "schema version")),
        ("generatedAt", S::Str),
        ("reachable", S::Bool),
        ("reader", OBOOL),
        ("installedVersion", OSTRING),
        (
            "server",
            S::Optional(
                &S::Nullable(&S::Obj(&[
                    ("version", S::Str),
                    ("environmentId", OSTR),
                    ("label", OSTR),
                    ("startedAt", OSTR),
                ])),
                Fallback::Null,
            ),
        ),
        (
            "counts",
            S::Optional(
                &S::Obj(&[
                    ("projects", ONUM),
                    ("threads", ONUM),
                    ("archived", ONUM),
                    ("running", ONUM),
                    ("waiting", ONUM),
                    ("failed", ONUM),
                ]),
                Fallback::Null,
            ),
        ),
        (
            "projects",
            S::Optional(
                &S::Arr(&S::Obj(&[
                    ("title", S::Str),
                    ("workspaceRoot", OSTRING),
                    ("repository", OSTR),
                    ("threads", ONUM),
                ])),
                Fallback::EmptyList,
            ),
        ),
        ("active", S::Optional(&S::Arr(&THREAD), Fallback::EmptyList)),
        ("recent", S::Optional(&S::Arr(&THREAD), Fallback::EmptyList)),
        (
            "devices",
            S::Optional(
                &S::Arr(&S::Obj(&[
                    ("label", OSTR),
                    ("deviceType", OSTR),
                    ("os", OSTR),
                    ("browser", OSTR),
                    ("method", OSTRING),
                    ("subject", OSTRING),
                    ("connected", OBOOL),
                    ("issuedAt", OSTR),
                    ("lastConnectedAt", OSTR),
                    ("expiresAt", OSTR),
                    ("fullAccess", OBOOL),
                ])),
                Fallback::EmptyList,
            ),
        ),
        ("pendingPairings", ONUM),
        // `update` never throws: a malformed one is no check, not no reading.
        ("update", S::Optional(&S::Any, Fallback::Null)),
    ]);

    /// The document, decoded, or `None` (no file, unparseable, another
    /// schema, a field of the wrong kind, or `null`), as `readSnapshot`.
    fn status(bytes: Option<&[u8]>) -> Option<J> {
        let document = parse(&String::from_utf8_lossy(bytes?))?;
        let payload = if document.get("daedalusExport").is_some() {
            decode(&ENVELOPE, Some(&document), "").ok()?;
            document.get("data").cloned()
        } else {
            Some(document)
        };
        match decode(&S::Nullable(&STATUS), payload.as_ref(), "").ok()? {
            J::Null => None,
            status => Some(status),
        }
    }

    /// `readT3Code`'s reading, `{ status, stale, error }`, as `readingOf`
    /// builds it from `readSnapshot` (web/boards/system.rs): no file is no
    /// reading and no error; an unreadable one names its error.
    pub(in super::super) fn reading(bytes: Option<&[u8]>, now: f64) -> J {
        let reply = |status: Option<J>, stale: bool, error: Option<String>| {
            J::Obj(vec![
                (utf16("status"), status.unwrap_or(J::Null)),
                (utf16("stale"), J::Bool(stale)),
                (utf16("error"), error.map_or(J::Null, |e| J::Str(utf16(&e)))),
            ])
        };
        let Some(bytes) = bytes else {
            return reply(None, false, None);
        };
        let Some(document) = parse(&String::from_utf8_lossy(bytes)) else {
            return reply(None, false, Some("unparseable JSON".into()));
        };
        let payload = if document.get("daedalusExport").is_some() {
            if let Err(message) = decode(&ENVELOPE, Some(&document), "") {
                return reply(None, false, Some(message));
            }
            document.get("data").cloned()
        } else {
            Some(document)
        };
        match decode(&S::Nullable(&STATUS), payload.as_ref(), "") {
            Err(message) => reply(None, false, Some(message)),
            Ok(J::Null) => reply(None, false, None),
            Ok(status) => {
                let at = match status.get("generatedAt") {
                    Some(J::Str(g)) => String::from_utf16(g).ok().and_then(|g| date_parse(&g)),
                    _ => None,
                };
                let stale = at.is_none_or(|at| now - at > STALE_MS);
                reply(Some(status), stale, None)
            }
        }
    }

    /// The confirm's words, at `now` (milliseconds since the epoch).
    pub(in super::super) fn restart_confirm(bytes: Option<&[u8]>, now: f64) -> String {
        const UNKNOWN: &str = "How many threads are running is not known right now. Restarting the server ends every one that is, and every open terminal.";
        let Some(s) = status(bytes) else {
            return UNKNOWN.into();
        };
        let at = match s.get("generatedAt") {
            Some(J::Str(g)) => String::from_utf16(g).ok().and_then(|g| date_parse(&g)),
            _ => None,
        };
        let stale = at.is_none_or(|at| now - at > STALE_MS);
        if stale
            || s.get("reachable") != Some(&J::Bool(true))
            || s.get("reader") != Some(&J::Bool(true))
        {
            return UNKNOWN.into();
        }
        let n = |key: &str| match s.get("counts").and_then(|c| c.get(key)) {
            Some(J::Num(n)) => *n,
            _ => 0.0,
        };
        let (running, waiting) = (n("running"), n("waiting"));
        if running == 0.0 && waiting == 0.0 {
            return "No thread is running or waiting right now. Restarting the server still ends every open terminal.".into();
        }
        let count = |n: f64| format!("{} thread{}", number(n), if n == 1.0 { "" } else { "s" });
        let be = |n: f64| if n == 1.0 { "is" } else { "are" };
        let threads = if running > 0.0 && waiting > 0.0 {
            format!(
                "{} {} running and {} {} waiting on an answer",
                count(running),
                be(running),
                number(waiting),
                be(waiting)
            )
        } else if running > 0.0 {
            format!("{} {} running", count(running), be(running))
        } else {
            format!("{} {} waiting on an answer", count(waiting), be(waiting))
        };
        let them = if running + waiting == 1.0 {
            "it"
        } else {
            "them"
        };
        format!("{threads} right now. Restarting the server ends {them} and every open terminal.")
    }

    /// The seven fields of T3 Code's pin, in `PIN_PATTERNS`' order
    /// (lib/dashboard/t3code.ts), each with its anchored pattern.
    pub(in super::super) const PIN_FIELDS: [&str; 7] = [
        "version",
        "rev",
        "srchash",
        "pnpmhash",
        "cargohash",
        "chromeversion",
        "chromehash",
    ];
    fn pin_field(key: &str, v: &str) -> bool {
        let b = v.as_bytes();
        let numbers = |n: usize| {
            let parts: Vec<&str> = v.split('.').collect();
            parts.len() == n
                && parts
                    .iter()
                    .all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()))
        };
        let base32 = |c: u8| c.is_ascii_digit() || c.is_ascii_lowercase();
        match key {
            "version" => numbers(3),
            "rev" => b.len() == 40 && b.iter().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')),
            "srchash" | "pnpmhash" | "chromehash" => b.len() == 52 && b.iter().all(|c| base32(*c)),
            "cargohash" => {
                b.len() == 52
                    && matches!(b[0], b'0' | b'1')
                    && b[1..].iter().all(|c| {
                        c.is_ascii_digit() || (c.is_ascii_lowercase() && !b"eotu".contains(c))
                    })
            }
            "chromeversion" => numbers(4),
            _ => false,
        }
    }
    /// `pinValues`: exactly the seven fields, each a string to its pattern.
    fn pin_values(fields: &[(String, String)]) -> Option<Vec<(String, String)>> {
        if fields.len() != PIN_FIELDS.len() {
            return None;
        }
        PIN_FIELDS
            .iter()
            .map(|k| {
                let (_, v) = fields.iter().find(|(f, _)| f == k)?;
                pin_field(k, v).then(|| ((*k).to_owned(), v.clone()))
            })
            .collect()
    }
    /// A JavaScript object's string fields, or None if any value is not one.
    fn string_fields(v: &J) -> Option<Vec<(String, String)>> {
        let J::Obj(fields) = v else { return None };
        fields
            .iter()
            .map(|(k, v)| match v {
                J::Str(s) => Some((String::from_utf16(k).ok()?, String::from_utf16(s).ok()?)),
                _ => None,
            })
            .collect()
    }
    /// `confirmedT3Pin` (lib/dashboard/t3code.ts): the host's offer re-read
    /// now, and the values the page sent only if they are that offer's,
    /// field for field. None for no fresh reading, no ready offer, or values
    /// that differ: a client-supplied map is never forwarded.
    pub(in super::super) fn confirmed_pin(
        bytes: Option<&[u8]>,
        now: f64,
        supplied: &[(String, String)],
    ) -> Option<Vec<(String, String)>> {
        let s = status(bytes)?;
        let at = match s.get("generatedAt") {
            Some(J::Str(g)) => String::from_utf16(g).ok().and_then(|g| date_parse(&g)),
            _ => None,
        };
        if at.is_none_or(|at| now - at > STALE_MS) {
            return None;
        }
        // The `update` decoder, which drops a malformed offer.
        let offer = s.get("update")?;
        let J::Obj(_) = offer else { return None };
        let Some(J::Str(version)) = offer.get("version") else {
            return None;
        };
        let version = String::from_utf16(version).ok()?;
        if !pin_field("version", &version) || offer.get("current") != Some(&J::Bool(false)) {
            return None;
        }
        match offer.get("blocked") {
            None | Some(J::Null) => {}
            Some(J::Str(b)) if b.is_empty() => {}
            _ => return None,
        }
        let values = pin_values(&string_fields(offer.get("values")?)?)?;
        if values[0].1 != version {
            return None;
        }
        let supplied = pin_values(supplied)?;
        (supplied == values).then_some(values)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        const NOW: f64 = 1_765_000_000_000.0;
        fn doc(extra: &str) -> Vec<u8> {
            format!(r#"{{"schemaVersion":1,"generatedAt":"2025-12-06T05:46:00Z","reachable":true,"reader":true{extra}}}"#).into_bytes()
        }
        #[test]
        fn the_confirm_counts_as_the_app_does() {
            let say = |b: &[u8]| restart_confirm(Some(b), NOW);
            assert!(restart_confirm(None, NOW).starts_with("How many threads"));
            assert!(say(b"{").starts_with("How many threads"));
            assert!(say(b"null").starts_with("How many threads"));
            assert!(say(&doc("")).starts_with("No thread is running"));
            assert_eq!(
                say(&doc(r#","counts":{"running":1}"#)),
                "1 thread is running right now. Restarting the server ends it and every open terminal."
            );
            assert_eq!(
                say(&doc(r#","counts":{"running":2,"waiting":1}"#)),
                "2 threads are running and 1 is waiting on an answer right now. Restarting the server ends them and every open terminal."
            );
            assert_eq!(
                say(&doc(r#","counts":{"waiting":3}"#)),
                "3 threads are waiting on an answer right now. Restarting the server ends them and every open terminal."
            );
            // A field of the wrong kind anywhere is no reading.
            assert!(say(&doc(
                r#","counts":{"running":2},"devices":[{"connected":"yes"}]"#
            ))
            .starts_with("How many threads"));
            // A malformed update is no check, and the reading stands.
            assert!(say(&doc(r#","counts":{"running":1},"update":7"#)).starts_with("1 thread"));
            // Not the reader, stale or another schema: unknown.
            let off = String::from_utf8(doc(r#","counts":{"running":1}"#)).unwrap();
            assert!(say(off
                .replace(r#""reader":true"#, r#""reader":false"#)
                .as_bytes())
            .starts_with("How many"));
            assert!(
                restart_confirm(Some(&doc(r#","counts":{"running":1}"#)), NOW + 3_600_000.0)
                    .starts_with("How many")
            );
            assert!(say(off
                .replace(r#""schemaVersion":1"#, r#""schemaVersion":2"#)
                .as_bytes())
            .starts_with("How many"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_print_as_javascript_prints_them() {
        for (n, js) in [
            (0.0, "0"),
            (-0.0, "0"),
            (1.0, "1"),
            (100.0, "100"),
            (0.5, "0.5"),
            (0.1 + 0.2, "0.30000000000000004"),
            (1e21, "1e+21"),
            (1.5e21, "1.5e+21"),
            (123456789012345680000.0, "123456789012345680000"),
            (1e-6, "0.000001"),
            (1e-7, "1e-7"),
            (1.25e-7, "1.25e-7"),
            (-42.125, "-42.125"),
            (9007199254740992.0, "9007199254740992"),
            (5e-324, "5e-324"),
            (1.7976931348623157e308, "1.7976931348623157e+308"),
            (f64::INFINITY, "Infinity"),
        ] {
            assert_eq!(number(n), js, "{n:e}");
        }
    }

    #[test]
    fn parse_keeps_javascript_semantics() {
        let v = parse(r#"{"b":1,"a":2,"b":3,"1":0,"0":0}"#).unwrap();
        assert_eq!(stringify(Some(&v)), r#"{"0":0,"1":0,"b":3,"a":2}"#);
        let v = parse(r#""\ud800xé\u001f\/""#).unwrap();
        assert_eq!(stringify(Some(&v)), r#""\ud800xé\u001f/""#);
        for bad in [
            "",
            "{",
            "[1,]",
            "01",
            "1.",
            "-",
            "\"\t\"",
            "{\"a\" 1}",
            "nul",
            "1 2",
        ] {
            assert!(parse(bad).is_none(), "{bad}");
        }
        assert_eq!(parse("1e400"), Some(J::Num(f64::INFINITY)));
        assert!(parse(&"[".repeat(MAX_DEPTH + 1)).is_none());
    }

    #[test]
    fn dates_parse_as_v8_parses_iso() {
        assert_eq!(date_parse("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(
            date_parse("2024-03-01T12:00:00.123456789Z"),
            Some(1709294400123.0)
        );
        assert_eq!(
            date_parse("2024-03-01T09:00:00-03:00"),
            Some(1709294400000.0)
        );
        assert_eq!(date_parse("2024-03-01"), Some(1709251200000.0));
        assert_eq!(date_parse("2024-02-30T00:00:00Z"), None);
        assert_eq!(date_parse("yesterday"), None);
        assert_eq!(date_parse("2024-03-01T12:00:00ZZ"), None);
    }
}

/// Node's own answers: `fixtures/reports.json` is written by running the
/// real `readBridge` and `readMatrix` over every file in `fixtures/reports/`
/// at a fixed clock (`fixtures/reports.sh`). Each reply must be the same
/// bytes, and the whole envelope too.
#[cfg(test)]
mod parity {
    use super::*;
    use serde_json::Value;

    #[tokio::test]
    async fn every_fixture_matches_node() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/service/web/fixtures");
        let expected: Value =
            serde_json::from_slice(&std::fs::read(dir.join("reports.json")).unwrap()).unwrap();
        let now = expected["now"].as_f64().unwrap();
        let cases = expected["cases"].as_object().unwrap();
        let mut seen = 0;
        for (key, want) in cases {
            let (kind, case) = key.split_once('/').unwrap();
            let report = match kind {
                "bridge" => Report::Bridge,
                "matrix" => Report::Matrix,
                other => panic!("{other}"),
            };
            let base = dir.join("reports").join(kind);
            let path = match case {
                "unbound" => None,
                "missing" => Some(base.join("absent.json")),
                "directory" => Some(base.clone()),
                file => Some(base.join(file)),
            };
            let got = read(report, path.as_deref(), now).await.unwrap();
            assert_eq!(got.get(), want.as_str().unwrap(), "{key}");
            seen += 1;
        }
        // Every file under reports/ has its case: a fixture added without
        // regenerating reports.json fails here.
        for kind in ["bridge", "matrix"] {
            for file in std::fs::read_dir(dir.join("reports").join(kind)).unwrap() {
                let name = file.unwrap().file_name().into_string().unwrap();
                assert!(
                    cases.contains_key(&format!("{kind}/{name}")),
                    "{kind}/{name}"
                );
            }
        }
        assert_eq!(seen, cases.len());
        let full = read(
            Report::Bridge,
            Some(&dir.join("reports/bridge/full.json")),
            now,
        )
        .await
        .unwrap();
        let body =
            super::super::operations::envelope(expected["requestId"].as_str().unwrap(), &full)
                .unwrap();
        assert_eq!(
            String::from_utf8(body).unwrap(),
            expected["reply"].as_str().unwrap()
        );
    }

    #[tokio::test]
    async fn an_oversized_file_is_a_failure_not_an_answer() {
        let dir = std::env::temp_dir().join(format!("reports-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("status.json");
        std::fs::write(&path, vec![b' '; MAX_FILE as usize + 1]).unwrap();
        assert_eq!(
            read(Report::Bridge, Some(&path), 0.0).await.unwrap_err(),
            OpError::Failed
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
