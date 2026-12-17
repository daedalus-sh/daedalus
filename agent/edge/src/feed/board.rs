//! Inspect a single MSI release without downloading firmware or trusting a
//! provider-supplied path. No installation or extraction to disk.
use flate2::read::DeflateDecoder;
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
