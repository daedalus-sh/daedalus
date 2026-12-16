use super::BODY;
use serde::Deserialize;
use std::collections::BTreeMap;
#[derive(Deserialize)]
struct Response {
    status: String,
    #[serde(default)]
    warnings: Vec<String>,
    data: Data,
}
#[derive(Deserialize)]
struct Data {
    #[serde(rename = "resultType")]
    kind: String,
    result: Vec<Stream>,
}
#[derive(Deserialize)]
struct Stream {
    stream: BTreeMap<String, String>,
    values: Vec<(String, String)>,
}
pub(crate) fn entries<T>(
    bytes: &[u8],
    t: u64,
    label: (&str, &str),
    span: u64,
    limit: usize,
    parse: impl Fn(&str) -> Option<T>,
) -> Option<Vec<(u64, T)>> {
    let cap = if label == ("stack", "proton-bridge") {
        super::bridge::BODY
    } else {
        BODY
    };
    labelled(bytes, t, span, limit, cap, |labels, line| {
        if labels.get(label.0)? != label.1 {
            return None;
        }
        parse(line)
    })
}

pub(super) fn labelled<T>(
    bytes: &[u8],
    t: u64,
    span: u64,
    limit: usize,
    cap: usize,
    parse: impl Fn(&BTreeMap<String, String>, &str) -> Option<T>,
) -> Option<Vec<(u64, T)>> {
    let mut out: Vec<_> = labelled_ns(bytes, t, span, limit, cap, parse)?
        .into_iter()
        .map(|(ns, row)| (ns / 1_000_000, row))
        .collect();
    out.sort_by_key(|row| std::cmp::Reverse(row.0));
    Some(out)
}

pub(super) fn labelled_ns<T>(
    bytes: &[u8],
    t: u64,
    span: u64,
    limit: usize,
    cap: usize,
    parse: impl Fn(&BTreeMap<String, String>, &str) -> Option<T>,
) -> Option<Vec<(u64, T)>> {
    if bytes.len() > cap {
        return None;
    }
    let r: Response = serde_json::from_slice(bytes).ok()?;
    if r.status != "success"
        || !r.warnings.is_empty()
        || r.data.kind != "streams"
        || r.data.result.len() > limit
    {
        return None;
    }
    let mut out = vec![];
    for s in r.data.result {
        if s.values.is_empty() {
            return None;
        }
        for (stamp, line) in s.values {
            if out.len() >= limit || !stamp.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let ns = stamp.parse::<u64>().ok()?;
            if !(t.saturating_sub(span).checked_mul(1_000_000_000)?
                ..=t.checked_mul(1_000_000_000)?)
                .contains(&ns)
            {
                return None;
            }
            out.push((ns, parse(&s.stream, &line)?));
        }
    }

    Some(out)
}
