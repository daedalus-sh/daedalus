use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};

const LIMIT: usize = 1024 * 1024;
const ROWS: usize = 1024;

#[derive(Deserialize)]
struct Status {
    version: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Health {
    r#type: Option<String>,
    source: Option<String>,
    message: Option<String>,
    wiki_url: Option<String>,
}
pub(super) fn parse<T: DeserializeOwned>(bytes: Option<&[u8]>) -> Option<T> {
    let bytes = bytes?;
    if bytes.len() > LIMIT {
        return None;
    }
    // Serde also accepts positional arrays for structs. These APIs only
    // return objects, including each row of the two list endpoints.
    let raw: Value = serde_json::from_slice(bytes).ok()?;
    let valid = |rows: &Vec<Value>| rows.len() <= ROWS && rows.iter().all(Value::is_object);
    match &raw {
        Value::Array(rows) if valid(rows) => (),
        Value::Object(obj)
            if ["indexers", "records"]
                .iter()
                .all(|key| obj.get(*key).and_then(Value::as_array).is_none_or(valid)) => {}
        _ => return None,
    }
    serde_json::from_value(raw).ok()
}
pub(super) fn object(bytes: Option<&[u8]>) -> Option<&[u8]> {
    bytes.filter(|v| v.len() <= LIMIT && v.trim_ascii_start().starts_with(b"{"))
}
pub(super) fn safe(s: &str) -> bool {
    s.len() <= 512 && !s.chars().any(char::is_control) && daedalus_redact::redact(s) == s
}
fn wiki(app: &str, s: &str) -> bool {
    s.len() < 1024
        && s.strip_prefix("https://wiki.servarr.com/")
            .and_then(|p| p.strip_prefix(app)?.strip_prefix('/'))
            .is_some_and(|path| {
                path.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_/#.".contains(&b))
                    && !path.split('/').any(|part| matches!(part, "." | ".."))
            })
}

pub(super) fn common(
    app: &str,
    status: Option<&[u8]>,
    health: Option<&[u8]>,
    unavailable: &mut Vec<&'static str>,
) -> Option<(Option<String>, Vec<Value>)> {
    let version = parse::<Status>(object(status))
        .and_then(|s| s.version)
        .filter(|s| !s.is_empty() && safe(s));
    if version.is_none() {
        unavailable.push("status");
    }
    let warnings = parse::<Vec<Health>>(health).unwrap_or_else(|| {
        unavailable.push("health");
        vec![]
    });
    let mut health = vec![];
    for row in warnings {
        let level = match row.r#type.as_deref().unwrap_or_default() {
            "warning" => "warn",
            "error" => "bad",
            _ => continue,
        };
        let source = row.source.as_deref().unwrap_or_default();
        let message = row.message.unwrap_or_default();
        if !safe(source) || message.len() > 4096 {
            return None;
        }
        let url = row.wiki_url.filter(|s| wiki(app, s));
        health.push(
            json!({"level":level,"source":source.strip_suffix("Check").unwrap_or(source),
           "message":daedalus_redact::redact(&message),"url":url}),
        );
    }
    Some((version, health))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_is_bounded() {
        let bytes =
            serde_json::to_vec(&json!({"indexers":[],"records":vec![json!({});ROWS+1]})).unwrap();
        assert!(parse::<Value>(Some(&bytes)).is_none());
        assert!(parse::<Value>(Some(&vec![b' '; LIMIT + 1])).is_none());
        assert!(!wiki("sonarr", "https://wiki.servarr.com/radarr/health"));
    }
}
