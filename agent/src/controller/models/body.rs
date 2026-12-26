//! The model's name inside a request: apps ask for a name, a computer knows
//! its own model's. Everything else in the request passes as it came.
use serde_json::value::RawValue;
use std::collections::BTreeMap;

/// The same request, for `model`; None when it cannot be read.
pub fn for_model(kind: &str, body: &[u8], model: &str) -> Option<Vec<u8>> {
    match kind.split_once(';') {
        Some(("multipart/form-data", more)) => form(boundary(more)?, body, model),
        _ => json(body, model),
    }
}

/// The model a request names.
pub fn model(kind: &str, body: &[u8]) -> Option<String> {
    let name = match kind.split_once(';') {
        Some(("multipart/form-data", more)) => named(boundary(more)?, body)?,
        _ => {
            #[derive(serde::Deserialize)]
            struct Names {
                model: String,
            }
            serde_json::from_slice::<Names>(body).ok()?.model
        }
    };
    (!name.is_empty() && name.len() <= 256).then_some(name)
}

fn named(boundary: &str, body: &[u8]) -> Option<String> {
    let mark = format!("--{boundary}");
    let end = format!("\r\n{mark}");
    let mut rest = &body[find(body, mark.as_bytes())? + mark.len()..];
    while !rest.starts_with(b"--") {
        let head = find(rest, b"\r\n\r\n")? + 4;
        let until = head - 2 + find(&rest[head - 2..], end.as_bytes())?;
        if names_model(&rest[..head]) {
            return String::from_utf8(rest[head..until.max(head)].to_vec()).ok();
        }
        rest = &rest[until + end.len()..];
    }
    None
}

fn json(body: &[u8], model: &str) -> Option<Vec<u8>> {
    let mut all: BTreeMap<String, Box<RawValue>> = serde_json::from_slice(body).ok()?;
    let name = serde_json::value::to_raw_value(model).ok()?;
    all.insert("model".into(), name);
    serde_json::to_vec(&all).ok()
}

fn boundary(more: &str) -> Option<&str> {
    let mut all = more.split(';').filter_map(|p| p.trim().split_once('='));
    let (_, value) = all.find(|(n, _)| n.eq_ignore_ascii_case("boundary"))?;
    Some(value.trim_matches('"')).filter(|v| !v.is_empty())
}

fn find(all: &[u8], what: &[u8]) -> Option<usize> {
    all.windows(what.len()).position(|w| w == what)
}

/// A form (a recording, a picture): the part called `model`.
fn form(boundary: &str, body: &[u8], model: &str) -> Option<Vec<u8>> {
    let mark = format!("--{boundary}");
    let end = format!("\r\n{mark}");
    let mut out = Vec::with_capacity(body.len() + model.len());
    let mut rest = body;
    let start = find(rest, mark.as_bytes())? + mark.len();
    out.extend_from_slice(&rest[..start]);
    rest = &rest[start..];
    // Each turn starts right after a mark.
    while !rest.starts_with(b"--") {
        let head = find(rest, b"\r\n\r\n")? + 4;
        let until = head - 2 + find(&rest[head - 2..], end.as_bytes())?;
        out.extend_from_slice(&rest[..head]);
        match names_model(&rest[..head]) {
            true => out.extend_from_slice(model.as_bytes()),
            false => out.extend_from_slice(&rest[head..until.max(head)]),
        }
        out.extend_from_slice(end.as_bytes());
        rest = &rest[until + end.len()..];
    }
    out.extend_from_slice(rest);
    Some(out)
}

fn names_model(head: &[u8]) -> bool {
    let head = String::from_utf8_lossy(head);
    head.lines().any(|l| {
        let mut parts = l.split(';').map(str::trim);
        let what = parts.next().unwrap_or_default().to_ascii_lowercase();
        what.starts_with("content-disposition:")
            && parts.any(|p| matches!(p, "name=\"model\"" | "name=model"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_name_changes() {
        let body = br#"{"messages":[{"role":"user","content":"model \u00e9"}],"model":"chat","seed":12345678901234567890}"#;
        let made = for_model("application/json", body, "Big-GGUF").unwrap();
        let made = String::from_utf8(made).unwrap();
        assert_eq!(
            made,
            String::from_utf8_lossy(body).replace("\"chat\"", "\"Big-GGUF\"")
        );
        assert_eq!(for_model("application/json", b"[1]", "m"), None);
        assert_eq!(model("application/json", body).as_deref(), Some("chat"));
        assert_eq!(model("application/json", br#"{"model":""}"#), None);
        assert_eq!(model("application/json", br#"{"model":7}"#), None);
    }

    #[test]
    fn a_form_keeps_its_file() {
        let form = |model: &str| {
            let mut v = b"--xx\r\nContent-Disposition: form-data; name=\"file\"; filename=\"model\"\r\nContent-Type: audio/wav\r\n\r\n".to_vec();
            v.extend_from_slice(&[0, 255, 13, 10, 45, 45, 120, 13, 10]);
            v.extend_from_slice(b"\r\n--xx\r\nContent-Disposition: form-data; name=\"empty\"\r\n\r\n\r\n--xx\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\n");
            v.extend_from_slice(model.as_bytes());
            v.extend_from_slice(b"\r\n--xx--\r\n");
            v
        };
        let kind = "multipart/form-data; boundary=\"xx\"";
        assert_eq!(
            for_model(kind, &form("stt"), "whisper-1"),
            Some(form("whisper-1"))
        );
        assert_eq!(model(kind, &form("stt")).as_deref(), Some("stt"));
        assert_eq!(model(kind, b"--xx\r\nhalf"), None);
        assert_eq!(for_model(kind, b"--xx\r\nhalf", "m"), None);
        assert_eq!(for_model("multipart/form-data", b"", "m"), None);
    }
}
