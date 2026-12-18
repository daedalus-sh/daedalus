//! `site/network.json` in the Apply (wave 6.6.5, on the 6.5 path): the draft's
//! network edits laid over the committed file, the words the bar shows for
//! them and the bytes an Apply writes.
//!
//! The draft is the site draft: beside the site document's fields it may hold
//! one member, `networkFile`, with the two parts of `network.json` the screen
//! edits, whole: `exits` and `overrides` (each run's or app's exit, each
//! direct client's forward proxy, each web app's reach). Everything else in
//! the file (`allocations`) comes from the committed one, so an old draft can
//! never pin an allocation the configuration moved. No member is no edit:
//! the file is neither read for the plan nor written.
//!
//! Mirrors the app's core/site/network-file.ts: the same desired body, the
//! same words, the same bytes (the managed form, `site_modules::render`).
//! Pure: bytes in, bytes out.
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// The draft's member.
pub const MEMBER: &str = "networkFile";

/// The bar's entry name.
pub const NAME: &str = "network";

/// Why an Apply carrying a network edit cannot be planned.
pub const UNREADABLE: &str = "Cannot read network.json. Check file access before applying.";
pub const INVALID: &str = "Invalid network.json, or a network edit that does not decode. Check the file, or discard the draft, before applying.";

/// What the committed file is to the plan.
#[derive(Clone, Copy)]
pub enum Committed<'a> {
    Missing,
    Read(&'a [u8]),
    Unreadable,
}

/// The planned file: its bytes and the bar's words.
#[derive(Debug, PartialEq, Eq)]
pub struct Planned {
    pub render: String,
    pub fields: Vec<String>,
}

/// None: the draft holds no network edit, or one that changes nothing.
/// Err: the edit cannot be laid over the file (`UNREADABLE`, `INVALID`).
pub fn plan(
    committed: Committed<'_>,
    draft: Option<&Value>,
) -> Result<Option<Planned>, &'static str> {
    let Some(edit) = draft.and_then(|d| d.get(MEMBER)) else {
        return Ok(None);
    };
    let edit = decode_edit(edit).ok_or(INVALID)?;
    let before = match committed {
        Committed::Missing => Map::new(),
        Committed::Read(bytes) => body(bytes).ok_or(INVALID)?,
        Committed::Unreadable => return Err(UNREADABLE),
    };
    let mut after = before.clone();
    after.insert("exits".into(), Value::Object(edit.0));
    after.insert("overrides".into(), Value::Object(edit.1));
    let fields = words(&before, &after);
    if fields.is_empty() {
        return Ok(None);
    }
    Ok(Some(Planned {
        render: crate::site_modules::render(&after),
        fields,
    }))
}

/// The member: exactly `exits` and `overrides`, both objects.
fn decode_edit(v: &Value) -> Option<(Map<String, Value>, Map<String, Value>)> {
    let o = v.as_object()?;
    if o.len() != 2 {
        return None;
    }
    Some((
        o.get("exits")?.as_object()?.clone(),
        o.get("overrides")?.as_object()?.clone(),
    ))
}

/// A managed file's body: the header line checked, its two fields removed.
pub fn body(bytes: &[u8]) -> Option<Map<String, Value>> {
    let text = std::str::from_utf8(bytes).ok()?;
    if !text.starts_with("{\"managedBy\":\"daedalus\",\"version\":1,") {
        return None;
    }
    let Value::Object(mut body) = serde_json::from_str(text).ok()? else {
        return None;
    };
    body.remove("managedBy");
    body.remove("version");
    for part in ["exits", "overrides"] {
        if !body.get(part).is_none_or(Value::is_object) {
            return None;
        }
    }
    Some(body)
}

fn section(body: &Map<String, Value>, key: &str) -> Map<String, Value> {
    body.get(key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

fn keys<'a>(a: &'a Map<String, Value>, b: &'a Map<String, Value>) -> BTreeSet<&'a String> {
    a.keys().chain(b.keys()).collect()
}

/// The bar's words, in one order: exits, then each override section by name,
/// each by id.
pub fn words(before: &Map<String, Value>, after: &Map<String, Value>) -> Vec<String> {
    let mut out = Vec::new();
    let (ea, eb) = (section(before, "exits"), section(after, "exits"));
    for k in keys(&ea, &eb) {
        match (ea.get(k), eb.get(k)) {
            (None, Some(_)) => out.push(format!("exit {k} added")),
            (Some(_), None) => out.push(format!("exit {k} removed")),
            (Some(x), Some(y)) if x != y => out.push(format!("exit {k} changed")),
            _ => {}
        }
    }
    let (oa, ob) = (section(before, "overrides"), section(after, "overrides"));
    for s in keys(&oa, &ob) {
        let (sa, sb) = (oa.get(s), ob.get(s));
        if sa == sb {
            continue;
        }
        let (ma, mb) = (
            sa.and_then(Value::as_object).cloned(),
            sb.and_then(Value::as_object).cloned(),
        );
        let (Some(ma), Some(mb)) = (
            ma.or_else(|| sa.is_none().then(Map::new)),
            mb.or_else(|| sb.is_none().then(Map::new)),
        ) else {
            out.push(format!("overrides.{s} changed"));
            continue;
        };
        for id in keys(&ma, &mb) {
            let (x, y) = (ma.get(id), mb.get(id));
            if x == y {
                continue;
            }
            out.push(match (s.as_str(), y) {
                ("runs", None) => format!("{id} on its default exit"),
                ("runs", Some(v)) => match v.get("exit").and_then(Value::as_str) {
                    Some(e) => format!("{id} through {e}"),
                    None => format!("{id} changed"),
                },
                ("apps", None) => format!("{id} (all its containers) on their default exit"),
                ("apps", Some(v)) => match v.get("exit").and_then(Value::as_str) {
                    Some(e) => format!("{id} (all its containers) through {e}"),
                    None => format!("{id} changed"),
                },
                ("proxies", None) => format!("{id} without a forward proxy"),
                ("proxies", Some(Value::String(p))) => format!("{id} through {p}"),
                _ => format!("{id} changed"),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const FILE: &str = "{\"managedBy\":\"daedalus\",\"version\":1,\n  \"allocations\": {\n    \"a\": {\n      \"subnet\": \"10.0.0.0/24\"\n    }\n  },\n  \"exits\": {\n    \"gluetun\": {\n      \"keyExpiry\": \"2027-04-03\",\n      \"reminderDates\": [\n        \"2027-03-04\"\n      ],\n      \"vault\": \"downloads\"\n    }\n  },\n  \"overrides\": {}\n}\n";

    fn draft(exits: Value, overrides: Value) -> Value {
        json!({"identity": {}, MEMBER: {"exits": exits, "overrides": overrides}})
    }

    fn gluetun() -> Value {
        json!({"gluetun": {"keyExpiry": "2027-04-03", "reminderDates": ["2027-03-04"], "vault": "downloads"}})
    }

    #[test]
    fn no_member_no_file() {
        assert_eq!(
            plan(Committed::Unreadable, Some(&json!({"identity": {}}))),
            Ok(None)
        );
        assert_eq!(plan(Committed::Read(FILE.as_bytes()), None), Ok(None));
    }

    #[test]
    fn an_edit_equal_to_the_file_changes_nothing() {
        let d = draft(gluetun(), json!({}));
        assert_eq!(plan(Committed::Read(FILE.as_bytes()), Some(&d)), Ok(None));
    }

    #[test]
    fn the_file_renders_unchanged_when_laid_over_itself() {
        let body = body(FILE.as_bytes()).unwrap();
        assert_eq!(crate::site_modules::render(&body), FILE);
    }

    #[test]
    fn moves_proxies_and_exits_are_worded_and_rendered() {
        let mut exits = gluetun();
        exits["test"] = json!({"keyExpiry": "2028-01-02", "reminderDates": ["2027-12-01"], "vault": "test-vpn"});
        let d = draft(
            exits,
            json!({
                "runs": {"sonarr": {"exit": "test"}},
                "apps": {"argus": {"exit": "gluetun"}},
                "proxies": {"fetcher": "egress"}
            }),
        );
        let p = plan(Committed::Read(FILE.as_bytes()), Some(&d))
            .unwrap()
            .unwrap();
        assert_eq!(
            p.fields,
            [
                "exit test added",
                "argus (all its containers) through gluetun",
                "fetcher through egress",
                "sonarr through test",
            ]
        );
        assert!(p
            .render
            .starts_with("{\"managedBy\":\"daedalus\",\"version\":1,\n  \"allocations\""));
        assert!(p
            .render
            .contains("\"proxies\": {\n      \"fetcher\": \"egress\"\n    }"));
        // And back: the committed file's words, the reverse.
        let back = body(p.render.as_bytes()).unwrap();
        let committed = body(FILE.as_bytes()).unwrap();
        assert_eq!(
            words(&back, &committed),
            [
                "exit test removed",
                "argus (all its containers) on their default exit",
                "fetcher without a forward proxy",
                "sonarr on its default exit",
            ]
        );
    }

    #[test]
    fn refuses_what_does_not_decode() {
        let d = json!({MEMBER: {"exits": {}, "overrides": {}, "allocations": {}}});
        assert_eq!(
            plan(Committed::Read(FILE.as_bytes()), Some(&d)),
            Err(INVALID)
        );
        let d = draft(json!({}), json!({}));
        assert_eq!(plan(Committed::Read(b"{}"), Some(&d)), Err(INVALID));
        assert_eq!(plan(Committed::Unreadable, Some(&d)), Err(UNREADABLE));
        // No file yet: the edit is the whole body.
        let p = plan(Committed::Missing, Some(&draft(gluetun(), json!({}))))
            .unwrap()
            .unwrap();
        assert_eq!(p.fields, ["exit gluetun added"]);
    }
}
