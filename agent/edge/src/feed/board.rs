//! Inspect a single MSI release without downloading firmware or trusting a
//! provider-supplied path. No installation or extraction to disk.
use super::{
    live::{Method, Raw},
    Failure,
};
use flate2::read::DeflateDecoder;
use serde_json::Value;
use std::{
    io::{self, Read},
    time::Duration,
};
const PREFIX: usize = 16 * 1024;
const NOTE: usize = 64 * 1024;
fn source(code: &str, version: &str) -> Option<String> {
    let valid = |b: u8| b.is_ascii_uppercase() || b.is_ascii_digit();
    if code.len() != 4 || !code.bytes().all(valid) {
        return None;
    }
    let (major, minor) = match version.as_bytes() {
        [major @ b'1'..=b'3', b'.', minor] | [major @ b'1'..=b'3', b'.', minor, b'0']
            if valid(*minor) =>
        {
            (*major as char, *minor as char)
        }
        _ => return None,
    };
    Some(format!(
        "https://download-2.msi.com/bos_exe/mb/{code}v{major}{minor}.zip"
    ))
}
fn note(mut head: &[u8]) -> Option<String> {
    if head.len() > PREFIX {
        return None;
    }
    for _ in 0..8 {
        let h = head.get(..30)?;
        if !h.starts_with(b"PK\x03\x04") {
            return None;
        }
        let short = |i| u16::from_le_bytes([h[i], h[i + 1]]) as usize;
        let long = |i| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]);
        if short(6) & 9 != 0 {
            return None;
        }
        let packed = long(18) as usize;
        let raw = long(22) as usize;
        let name = std::str::from_utf8(head.get(30..30 + short(26))?).ok()?;
        let payload = head.get(30 + short(26) + short(28)..)?;
        let data = payload.get(..packed)?;
        if name.to_ascii_lowercase().ends_with(".txt") {
            if raw > NOTE {
                return None;
            }
            let mut out = Vec::new();
            match short(8) {
                0 => out.extend_from_slice(data),
                8 => {
                    DeflateDecoder::new(data)
                        .take((NOTE + 1) as u64)
                        .read_to_end(&mut out)
                        .ok()?;
                }
                _ => return None,
            }
            if out.len() != raw || crc32fast::hash(&out) != long(14) {
                return None;
            }
            return Some(String::from_utf8_lossy(&out).into_owned());
        }
        head = &payload[packed..];
    }
    None
}
fn parse(text: &str) -> serde_json::Value {
    let mut fixes = false;
    let mut date = None;
    let mut notes = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.to_ascii_lowercase().starts_with("[below information") {
            break;
        }
        if let Some(d) = line
            .strip_prefix("3.")
            .and_then(|s| s.split_whitespace().next())
            .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y/%m/%d").ok())
        {
            date = Some(d.to_string());
            fixes = false;
            continue;
        }
        let line = if let Some(title) = line.strip_prefix("2.") {
            fixes = true;
            if title
                .to_ascii_lowercase()
                .contains("fixes the following problem")
            {
                continue;
            }
            title.trim()
        } else {
            line
        };
        if !fixes {
            continue;
        }
        let line = line.trim_start_matches(['-', '–', '•', '*']).trim();
        let line = if line.to_ascii_lowercase().ends_with("(download)") {
            line[..line.len() - 10].trim_end()
        } else {
            line
        };
        if !line.is_empty() && !line.eq_ignore_ascii_case("ME Firmware update SOP") {
            notes.push(line)
        }
    }
    serde_json::json!({"notes":notes,"date":date})
}

// ── the live list: `boardReleases` for an MSI board ─────────────────────

/// One request of the live reader: a HEAD or a prefix read on a fixed host.
pub(super) type Probe<'a> = dyn Fn(Method, &str) -> Result<Raw, Failure> + Sync + 'a;

const MINOR: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const BATCH: usize = 6;
const NOTES: usize = 4;

/// `boardMake(vendor)`.
pub(super) fn make(vendor: Option<&str>) -> Option<&'static str> {
    let v = vendor?.to_ascii_lowercase();
    if v.contains("micro-star") {
        Some("msi")
    } else if v.contains("gigabyte") {
        Some("gigabyte")
    } else if v.starts_with("apple") {
        Some("apple")
    } else {
        None
    }
}

/// `msiCode(product)`: the four characters of `(MS-xxxx)`.
pub(super) fn code(product: Option<&str>) -> Option<String> {
    let p = product?;
    let upper = p.to_ascii_uppercase();
    upper.match_indices("(MS-").find_map(|(at, _)| {
        let c = upper.get(at + 4..at + 8)?;
        (c.bytes().all(|b| b.is_ascii_alphanumeric()) && upper[at + 8..].starts_with(')'))
            .then(|| c.to_owned())
    })
}

/// `msiKey(version)`: `1.H0` or `1.H` as `1H`.
pub(super) fn key(version: &str) -> Option<String> {
    match version.trim().as_bytes() {
        [major, b'.', minor] | [major, b'.', minor, b'0']
            if major.is_ascii_digit() && minor.is_ascii_alphanumeric() =>
        {
            Some(format!(
                "{}{}",
                *major as char,
                minor.to_ascii_uppercase() as char
            ))
        }
        _ => None,
    }
}

/// `msiVersion(key)`.
pub(super) fn version_of(key: &str) -> String {
    let b = key.as_bytes();
    format!("{}.{}0", b[0] as char, b[1] as char)
}

fn url(host: &str, code: &str, key: &str) -> String {
    format!("https://{host}/bos_exe/mb/{code}v{key}.zip")
}

/// A request as `fetch` makes it: download.msi.com's redirect to the same
/// file on download-2 is followed, and nothing else.
fn follow(probe: &Probe<'_>, method: Method, from: &str) -> Result<Raw, Failure> {
    let reply = probe(method, from)?;
    let hop = from.replacen(
        "https://download.msi.com/",
        "https://download-2.msi.com/",
        1,
    );
    if [301, 302, 303, 307, 308].contains(&reply.status)
        && from.starts_with("https://download.msi.com/")
        && reply.headers.get("location") == Some(&hop)
    {
        return probe(method, &hop);
    }
    Ok(reply)
}

/// Node's message for a request that did not complete.
fn failed(f: &Failure) -> String {
    match f {
        Failure::Quota(_) => "the reader's allowance for download.msi.com is spent".to_owned(),
        _ => "fetch failed".to_owned(),
    }
}

/// `msiHead(code, key)`: the release, `None` for a 404, or why not.
fn head(probe: &Probe<'_>, code: &str, key: &str) -> Result<Option<Value>, String> {
    let at = url("download.msi.com", code, key);
    let r = follow(probe, Method::Head, &at).map_err(|f| failed(&f))?;
    if r.status == 404 {
        return Ok(None);
    }
    if !(200..300).contains(&r.status) {
        return Err(format!("HTTP {} for {code}v{key}", r.status));
    }
    let date = r
        .headers
        .get("last-modified")
        .and_then(|m| chrono::DateTime::parse_from_rfc2822(m).ok())
        .map(|d| d.to_utc().format("%Y-%m-%d").to_string());
    let size = r
        .headers
        .get("content-length")
        .and_then(|s| s.trim().parse::<u64>().ok());
    Ok(Some(
        serde_json::json!({"version":version_of(key),"date":date,"notes":[],"url":at,"sizeBytes":size}),
    ))
}

/// `msiNote(url)`: the notes and date of the archive's text entry.
fn release_note(probe: &Probe<'_>, at: &str) -> Result<Value, String> {
    let r = follow(probe, Method::Prefix(PREFIX), at).map_err(|f| failed(&f))?;
    if !(200..300).contains(&r.status) {
        return Err(format!("HTTP {}", r.status));
    }
    Ok(note(&r.body)
        .map(|t| parse(&t))
        .unwrap_or_else(|| serde_json::json!({"notes":[],"date":null})))
}

/// `msiList(code)`: every release, newest first, and which notes were not
/// read; `Err` when a probe failed (Node's list is then unanswered).
pub(super) fn list(probe: &Probe<'_>, code: &str) -> Result<(Vec<Value>, Option<String>), String> {
    let valid = |b: u8| b.is_ascii_uppercase() || b.is_ascii_digit();
    if code.len() != 4 || !code.bytes().all(valid) {
        return Err("invalid board code".to_owned());
    }
    let keys: Vec<String> = "123"
        .chars()
        .flat_map(|major| MINOR.chars().map(move |minor| format!("{major}{minor}")))
        .collect();
    let mut releases: Vec<Value> = Vec::new();
    for (n, batch) in keys.chunks(BATCH).enumerate() {
        let found: Vec<Result<Option<Value>, String>> = std::thread::scope(|s| {
            let jobs: Vec<_> = batch
                .iter()
                .map(|k| s.spawn(move || head(probe, code, k)))
                .collect();
            jobs.into_iter()
                .map(|j| j.join().unwrap_or_else(|_| Err("fetch failed".to_owned())))
                .collect()
        });
        let mut hits = Vec::new();
        for f in found {
            if let Some(r) = f? {
                hits.push(r);
            }
        }
        let none = hits.is_empty();
        releases.extend(hits);
        if none && (!releases.is_empty() || n * BATCH >= 2 * MINOR.len() - BATCH) {
            break;
        }
    }
    let mut failures = Vec::new();
    for group in releases.chunks_mut(NOTES) {
        let read: Vec<Result<Value, String>> = std::thread::scope(|s| {
            let jobs: Vec<_> = group
                .iter()
                .map(|r| {
                    let at = r["url"].as_str().unwrap_or_default().to_owned();
                    s.spawn(move || release_note(probe, &at))
                })
                .collect();
            jobs.into_iter()
                .map(|j| j.join().unwrap_or_else(|_| Err("fetch failed".to_owned())))
                .collect()
        });
        for (r, note) in group.iter_mut().zip(read) {
            match note {
                Ok(n) => {
                    r["notes"] = n["notes"].clone();
                    if !n["date"].is_null() {
                        r["date"] = n["date"].clone();
                    }
                }
                Err(why) => {
                    failures.push(format!("{}: {why}", r["version"].as_str().unwrap_or("")))
                }
            }
        }
    }
    releases.reverse();
    let error = (!failures.is_empty()).then(|| format!("notes unread for {}", failures.join(", ")));
    Ok((releases, error))
}

pub(super) fn check(args: &[String]) -> io::Result<()> {
    let [code, version] = args else {
        return Err(io::Error::other("expected board code and BIOS version"));
    };
    let url = source(code, version).ok_or_else(|| io::Error::other("invalid board release"))?;
    let client = ureq::AgentBuilder::new()
        .https_only(true)
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout(Duration::from_secs(6))
        .build();
    let res = client
        .head(&url)
        .call()
        .map_err(|_| io::Error::other("board release unavailable"))?;
    if res.status() != 200 {
        return Err(io::Error::other("invalid board response"));
    }
    let size = res
        .header("Content-Length")
        .and_then(|s| s.parse::<u64>().ok());
    let expected = size.map(|s| format!("bytes 0-16383/{s}"));
    let details = client
        .get(&url)
        .set("Range", "bytes=0-16383")
        .call()
        .ok()
        .and_then(|r| {
            if r.status() != 206
                || expected.is_none()
                || r.header("Content-Range") != expected.as_deref()
            {
                return None;
            }
            let mut prefix = Vec::new();
            r.into_reader()
                .take(PREFIX as u64 + 1)
                .read_to_end(&mut prefix)
                .ok()?;
            if prefix.len() != PREFIX {
                return None;
            }
            Some(parse(&note(&prefix)?))
        });
    println!(
        "{}",
        serde_json::json!({"version":version,"url":url,"sizeBytes":size,"partial":details.is_none(),"details":details})
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_fixed_hop_is_followed() {
        let reply = |status: u16, location: Option<&str>| Raw {
            status,
            headers: location
                .map(|l| [("location".to_owned(), l.to_owned())].into())
                .unwrap_or_default(),
            body: vec![],
        };
        let from = "https://download.msi.com/bos_exe/mb/7D98v1A.zip";
        let asked = std::sync::Mutex::new(vec![]);
        let elsewhere = |_: Method, url: &str| -> Result<Raw, Failure> {
            asked.lock().unwrap().push(url.to_owned());
            Ok(reply(302, Some("https://evil.test/x.zip")))
        };
        assert_eq!(follow(&elsewhere, Method::Head, from).unwrap().status, 302);
        assert_eq!(asked.lock().unwrap().len(), 1);
        let hop = |_: Method, url: &str| -> Result<Raw, Failure> {
            Ok(if url.starts_with("https://download.msi.com/") {
                reply(
                    302,
                    Some("https://download-2.msi.com/bos_exe/mb/7D98v1A.zip"),
                )
            } else {
                reply(200, None)
            })
        };
        assert_eq!(follow(&hop, Method::Head, from).unwrap().status, 200);
        assert_eq!(code(Some("MAG Z790 (ms-7d98)")).as_deref(), Some("7D98"));
        assert_eq!(code(Some("PRO B760M-A")), None);
        assert_eq!(key("1.h0").as_deref(), Some("1H"));
        assert_eq!(key("F7"), None);
    }
    #[test]
    fn fixed_destination() {
        assert!(source("123A", "1.H0").unwrap().ends_with("/123Av1H.zip"));
        assert!(source("12/A", "1.H0").is_none());
        assert!(source("123A", "1.H1").is_none());
    }
    #[test]
    fn only_intact_bounded_text() {
        let body = b"2. Fixes the following problem\n - First\n3. 2026/9/2\n - Other";
        let mut h = [0u8; 30];
        h[..4].copy_from_slice(b"PK\x03\x04");
        h[14..18].copy_from_slice(&crc32fast::hash(body).to_le_bytes());
        h[18] = body.len() as u8;
        h[22] = h[18];
        h[26] = 5;
        let mut data = [h.as_slice(), b"a.txt", body].concat();
        assert_eq!(
            parse(&note(&data).unwrap()),
            serde_json::json!({"date":"2026-09-02","notes":["First"]})
        );
        data[24] = 2;
        assert!(note(&data).is_none());
        data[24] = 0;
        data[14] ^= 1;
        assert!(note(&data).is_none());
        data.pop();
        assert!(note(&data).is_none());
    }
}
