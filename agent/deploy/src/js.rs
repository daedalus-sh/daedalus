//! The few JavaScript behaviours the legacy answers depend on, so a reply
//! reads the same from Rust as from Node: `String.prototype.trim`, `String()`
//! of a JSON value and of a number, `encodeURIComponent`, the default sort
//! (UTF-16 code units) and `URLSearchParams`' decoding.
use serde_json::Value;

/// JavaScript's whitespace (`\s`, and what `trim` strips): Unicode's
/// White_Space without U+0085, plus U+FEFF.
pub fn is_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// `String.prototype.trim`.
pub fn trim(s: &str) -> &str {
    s.trim_matches(is_space)
}

/// `Number.prototype.toString()` for the values a reply carries.
pub fn number(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if n == 0.0 {
        return "0".into();
    }
    let a = n.abs();
    if n.fract() == 0.0 && a < 9_007_199_254_740_992.0 {
        return format!("{n:.0}");
    }
    if n.fract() == 0.0 && a < 1e21 {
        // Past 2^53 JavaScript writes the shortest digits that read back as
        // the same double, then zeros: 2^64 is 18446744073709552000.
        let s = format!("{a:e}");
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let digits: String = m.chars().filter(char::is_ascii_digit).collect();
        let width = e.parse::<usize>().unwrap_or(0) + 1;
        let sign = if n < 0.0 { "-" } else { "" };
        return format!("{sign}{digits:0<width$}");
    }
    if (1e-6..1e21).contains(&a) {
        return format!("{n}");
    }
    // Exponent form, as JavaScript writes it: 1e+21, 1.5e-7.
    let s = format!("{n:e}");
    match s.split_once('e') {
        Some((m, e)) if !e.starts_with('-') => format!("{m}e+{e}"),
        _ => s,
    }
}

/// `String(v)` for a JSON value.
pub fn string_of(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => number(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .map(|x| match x {
                Value::Null => String::new(),
                x => string_of(x),
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

/// `encodeURIComponent`.
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `Array.prototype.sort()` on strings: by UTF-16 code units.
pub fn sort_utf16(v: &mut [String]) {
    v.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
}

/// `URLSearchParams.get`: the first value of `key` in a query string (no
/// leading `?`), `+` as a space and percent escapes decoded, invalid UTF-8
/// replaced as the WHATWG decoder replaces it.
pub fn query_get(query: &str, key: &str) -> Option<String> {
    query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| p.split_once('=').unwrap_or((p, "")))
        .find(|(k, _)| form_decode(k) == key)
        .map(|(_, v)| form_decode(v))
}

fn form_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len()
                && bytes[i + 1].is_ascii_hexdigit()
                && bytes[i + 2].is_ascii_hexdigit() =>
            {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap();
                out.push(u8::from_str_radix(hex, 16).unwrap());
                i += 2;
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_as_javascript_writes_them() {
        assert_eq!(number(42.0), "42");
        assert_eq!(number(-0.0), "0");
        assert_eq!(number(1.5), "1.5");
        assert_eq!(number(1e21), "1e+21");
        // Past 2^53, the shortest digits and zeros, as JavaScript writes them.
        assert_eq!(number(18_446_744_073_709_551_616.0), "18446744073709552000");
        assert_eq!(
            number(-123_456_789_012_345_680_000.0),
            "-123456789012345680000"
        );
        assert_eq!(number(9_007_199_254_740_991.0), "9007199254740991");
        assert_eq!(number(1.5e-7), "1.5e-7");
    }

    #[test]
    fn query_values_decode_as_url_search_params() {
        assert_eq!(query_get("code=a%20b+c&state=x", "code").unwrap(), "a b c");
        assert_eq!(query_get("a=1&a=2", "a").unwrap(), "1");
        assert_eq!(query_get("flag", "flag").unwrap(), "");
        assert_eq!(query_get("x=%zz%4", "x").unwrap(), "%zz%4");
        assert!(query_get("x=1", "y").is_none());
        assert_eq!(encode_uri_component("a b/é"), "a%20b%2F%C3%A9");
    }
}
