//! The row images the game loop writes, spelled as PostgreSQL's `jsonb`
//! prints `to_jsonb(row)` under the capture's settings (`TimeZone='UTC'`,
//! history-capture.sql): keys shortest first, then by their bytes, `", "`
//! and `": "` between members, numbers as `numeric` prints them, and
//! timestamps as `2026-12-17T21:40:34.123+00:00`. So a row the follower
//! copied from Postgres and one written here hash the same when they hold
//! the same values, which is how the handoff compares the two copies.
use super::super::reports::{number, quote, J};

/// `jsonb` text of a value.
pub(in crate::service::web) fn text(v: &J) -> String {
    let mut out = String::new();
    write(&mut out, v);
    out
}

fn write(out: &mut String, v: &J) {
    match v {
        J::Null => out.push_str("null"),
        J::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        // JSON.stringify writes a non-finite number as null.
        J::Num(n) if !n.is_finite() => out.push_str("null"),
        J::Num(n) => out.push_str(&numeric(&number(*n))),
        J::Str(s) => quote(out, s),
        J::Arr(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write(out, item);
            }
            out.push(']');
        }
        J::Obj(fields) => {
            // A key given twice keeps its last value (jsonb_in does too;
            // JSON.parse already did).
            let mut keyed: Vec<(String, &J)> = vec![];
            for (k, v) in fields {
                let k = String::from_utf16_lossy(k);
                match keyed.iter_mut().find(|(have, _)| *have == k) {
                    Some(slot) => slot.1 = v,
                    None => keyed.push((k, v)),
                }
            }
            keyed.sort_by(|a, b| a.0.len().cmp(&b.0.len()).then_with(|| a.0.cmp(&b.0)));
            out.push('{');
            for (i, (k, v)) in keyed.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                let units: Vec<u16> = k.encode_utf16().collect();
                quote(out, &units);
                out.push_str(": ");
                write(out, v);
            }
            out.push('}');
        }
    }
}

/// A JavaScript number's text as `numeric` prints it: an exponent is
/// written out (`1e+21` → `1000000000000000000000`, `1.5e-7` →
/// `0.00000015`); anything else is already its own spelling.
pub(super) fn numeric(js: &str) -> String {
    let Some((mantissa, exp)) = js.split_once('e') else {
        return js.to_owned();
    };
    let exp: i64 = exp.parse().unwrap_or(0);
    let (sign, mantissa) = match mantissa.strip_prefix('-') {
        Some(m) => ("-", m),
        None => ("", mantissa),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{int}{frac}");
    // The decimal point sits after `point` digits of `digits`.
    let point = int.len() as i64 + exp;
    let body = if point <= 0 {
        format!("0.{}{digits}", "0".repeat((-point) as usize))
    } else if point as usize >= digits.len() {
        format!("{digits}{}", "0".repeat(point as usize - digits.len()))
    } else {
        format!(
            "{}.{}",
            &digits[..point as usize],
            &digits[point as usize..]
        )
    };
    format!("{sign}{body}")
}

/// A `timestamptz` of milliseconds since the epoch, as `to_jsonb` prints
/// it in UTC: the fraction to its last nonzero digit, none when whole.
pub(super) fn timestamp(ms: f64) -> Option<J> {
    // `new Date(ms)` keeps whole milliseconds, truncated (TimeClip).
    if !ms.is_finite() || ms.abs() > 8.64e15 {
        return None;
    }
    timestamp_micros(ms.trunc() as i64 * 1000).map(|t| J::Str(t.encode_utf16().collect()))
}

pub(in crate::service::web) fn timestamp_micros(micros: i64) -> Option<String> {
    let t = chrono::DateTime::from_timestamp_micros(micros)?;
    let mut s = t.format("%Y-%m-%dT%H:%M:%S").to_string();
    let frac = micros.rem_euclid(1_000_000);
    if frac != 0 {
        let f = format!("{frac:06}");
        s.push('.');
        s.push_str(f.trim_end_matches('0'));
    }
    s.push_str("+00:00");
    Some(s)
}

/// Now, as a `timestamptz` (Postgres's `now()` keeps microseconds).
pub(super) fn now() -> J {
    let micros = chrono::Utc::now().timestamp_micros();
    J::Str(
        timestamp_micros(micros)
            .unwrap_or_default()
            .encode_utf16()
            .collect(),
    )
}

/// A `real` column's value: the double rounded to a float, written with the
/// float's shortest digits, as `float4out` gives `to_jsonb`.
pub(super) fn real(x: f64) -> J {
    let f = x as f32;
    if !f.is_finite() {
        return J::Null;
    }
    J::Num(format!("{f}").parse().unwrap_or(0.0))
}
