//! Media › Requests (Seerr) and the subtitle service (Bazarr, Subgen). Only
//! counts, request state, display names and titles cross; no e-mail address,
//! avatar, permission, API key or provider credential.
use super::clock::days_since;
use super::projection::{text, Projection};
use serde_json::{json, Value};

/// How many recent requests get their title looked up.
pub const REQUESTS_SHOWN: usize = 8;

/// The typed argument of each title lookup: (`movie` | `tv`, TMDB id), in
/// request order. `None` makes no call. The reader builds
/// `/api/v1/{kind}/{id}` from these alone.
pub fn title_lookups(list: &[u8]) -> Vec<Option<(&'static str, u64)>> {
    let Ok(v) = serde_json::from_slice::<Value>(list) else {
        return vec![];
    };
    v["results"]
        .as_array()
        .into_iter()
        .flatten()
        .take(REQUESTS_SHOWN)
        .map(|r| {
            let kind = if r["type"] == "tv" { "tv" } else { "movie" };
            r["media"]["tmdbId"].as_u64().map(|id| (kind, id))
        })
        .collect()
}

fn title(reply: Option<&[u8]>) -> Option<String> {
    let b: Value = serde_json::from_slice(reply?).ok()?;
    let name = b["title"].as_str().or_else(|| b["name"].as_str())?;
    let date = b["releaseDate"]
        .as_str()
        .or_else(|| b["firstAirDate"].as_str())
        .unwrap_or("");
    let year: String = date.chars().take(4).collect();
    let name = daedalus_redact::redact(name);
    Some(if year.is_empty() {
        name
    } else {
        format!("{name} ({year})")
    })
}

/// status, request/count, request list and user list, then one title reply
/// per lookup in `title_lookups` order.
pub fn seerr(
    now: i64,
    offset_seconds: i32,
    replies: [Option<&[u8]>; 4],
    titles: &[Option<&[u8]>],
) -> Option<Value> {
    let [status, counts, list, users] = replies;
    let mut p = Projection::default();
    let (version, behind) = p
        .read("status", status, |v| {
            Some((text(&v["version"]), number(&v["commitsBehind"])))
        })
        .unwrap_or_default();
    let counts = p.read("counts", counts, |v| Some(v.clone()));
    let c = counts.as_ref().unwrap_or(&Value::Null);
    let count = |k: &str| number(&c[k]);
    let rows = p
        .read("requests", list, |v| {
            Some(v["results"].as_array().cloned().unwrap_or_default())
        })
        .unwrap_or_default();
    let requests: Vec<_> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let (label, tone) = match r["status"].as_i64() {
                Some(2) if r["media"]["status"] == 5 => ("available", "ok"),
                Some(1) => ("pending", "warn"),
                Some(2) => ("approved", "info"),
                Some(3) => ("declined", "bad"),
                Some(4) => ("failed", "bad"),
                Some(5) => ("available", "ok"),
                _ => ("unknown", "muted"),
            };
            let by = &r["requestedBy"];
            json!({
                "title": titles.get(i).copied().flatten().and_then(|t| title(Some(t)))
                    .unwrap_or_else(|| format!("#{}", r["media"]["tmdbId"].as_u64().unwrap_or(0))),
                "kind": if r["type"] == "tv" { "tv" } else { "movie" },
                "status": label, "tone": tone,
                "by": text(&by["displayName"]).or_else(|| text(&by["username"])).as_deref().unwrap_or("someone"),
                "ageDays": days_since(r["createdAt"].as_str(), now, offset_seconds),
            })
        })
        .collect();
    let mut people: Vec<(String, Value)> = p
        .read("users", users, |v| {
            Some(
                v["results"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|u| {
                        let name = text(&u["displayName"])
                            .or_else(|| text(&u["username"]))
                            .unwrap_or_else(|| "?".into());
                        (name, u.get("requestCount").map_or(json!(0), number))
                    })
                    .filter(|(_, n)| n.as_f64().is_some_and(|n| n > 0.))
                    .collect(),
            )
        })
        .unwrap_or_default();
    people.sort_by(|a, b| {
        b.1.as_f64()
            .partial_cmp(&a.1.as_f64())
            .unwrap_or(std::cmp::Ordering::Equal)
    });|a, b| b.1.as_f64().partial_cmp(&a.1.as_f64()).unwrap_or(std::cmp::Ordering::Equal));
    p.finish(json!({
        "version": version, "selfBehind": behind,
        "counts": {"total":count("total"),"pending":count("pending"),"approved":count("approved"),
            "processing":count("processing"),"available":count("available"),"declined":count("declined")},
        "requests": requests,
        "people": people.into_iter().map(|(name, requests)| json!({"name":name,"requests":requests})).collect::<Vec<_>>(),
    }))
}

/// A number as Seerr wrote it, or null: the app passes these through, and a
/// count read as f64 would answer `3.0` where the app answers `3`.
fn number(v: &Value) -> Value {
    match v {
        Value::Number(_) => v.clone(),
        _ => Value::Null,
    }
}

/// The leading version of Subgen's banner, `Subgen 2026.07.3, stable-ts …`.
fn subgen(banner: &str) -> Option<String> {
    let rest = banner.strip_prefix("Subgen")?;
    let rest = rest.trim_start_matches(char::is_whitespace);
    if rest.len() == banner.len() - "Subgen".len() {
        return None;
    }
    let run = rest.split(char::is_whitespace).next()?;
    let at = run.char_indices().skip(1).find(|(_, c)| *c == ',')?.0;
    Some(daedalus_redact::redact(&run[..at]))
}

/// Bazarr's system/status, episodes/wanted, movies/wanted and providers, then
/// Subgen's status.
pub fn bazarr(replies: [Option<&[u8]>; 5]) -> Option<Value> {
    let [status, episodes, movies, providers, sub] = replies;
    let mut p = Projection::default();
    let s = p
        .read("status", status, |v| Some(v["data"].clone()))
        .unwrap_or(Value::Null);
    let episodes = p
        .read("episodes", episodes, |v| Some(v["total"].as_f64()))
        .flatten();
    let movies = p
        .read("movies", movies, |v| Some(v["total"].as_f64()))
        .flatten();
    let providers: Vec<_> = p
        .read("providers", providers, |v| {
            Some(v["data"].as_array().cloned().unwrap_or_default())
        })
        .unwrap_or_default()
        .iter()
        .map(|r| {
            json!({
                "name": text(&r["name"]).as_deref().unwrap_or("?"),
                "status": text(&r["status"]).as_deref().unwrap_or("unknown"),
                "retry": text(&r["retry"]).as_deref().unwrap_or("-"),
                "ok": r["status"] == "Good",
            })
        })
        .collect();
    let sub = p
        .read("subgen", sub, |v| {
            Some(v["version"].as_str().and_then(subgen))
        })
        .flatten();
    p.finish(json!({
        "version": text(&s["bazarr_version"]),
        "wanted": {"episodes":episodes,"movies":movies},
        "linked": {"sonarr":text(&s["sonarr_version"]),"radarr":text(&s["radarr_version"])},
        "providers": providers, "subgen": sub,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn titles_and_banner() {
        assert_eq!(
            subgen("Subgen 2026.07.3, stable-ts 2.19.1").as_deref(),
            Some("2026.07.3")
        );
        assert_eq!(subgen("Subgen 1 2,"), None);
        assert_eq!(subgen("Subgen,1,"), None);
        assert_eq!(
            title_lookups(br#"{"results":[{"type":"tv","media":{"tmdbId":5}},{}]}"#),
            [Some(("tv", 5)), None]
        );
        let v = seerr(
            86_400_000,
            0,
            [None, None, Some(br#"{"results":[{"status":2,"media":{"status":5,"tmdbId":7},"requestedBy":{"email":"private@example.com"},"createdAt":"1970-01-01T00:00:00Z"}]}"#), None],
            &[Some(br#"{"name":"Show","firstAirDate":"2020-01-01"}"#)],
        )
        .unwrap();
        assert!(!v.to_string().contains("private"));
        assert_eq!(v["data"]["requests"][0]["title"], "Show (2020)");
        assert_eq!(v["data"]["requests"][0]["status"], "available");
        assert_eq!(v["data"]["requests"][0]["ageDays"], 1);
    }
    #[test]
    fn counts_keep_the_number_seerr_wrote() {
        let v = seerr(
            0,
            0,
            [
                Some(br#"{"version":"2.7.3","commitsBehind":3}"#),
                Some(br#"{"total":12,"declined":3,"pending":0}"#),
                Some(br#"{"results":[]}"#),
                Some(br#"{"results":[{"displayName":"a","requestCount":2},{"displayName":"b","requestCount":0},{"displayName":"c","requestCount":5}]}"#),
            ],
            &[],
        )
        .unwrap();
        let d = &v["data"];
        assert_eq!(d["selfBehind"].to_string(), "3");
        assert_eq!(d["counts"]["declined"].to_string(), "3");
        assert_eq!(d["counts"]["total"].to_string(), "12");
        assert_eq!(d["counts"]["approved"], Value::Null);
        assert_eq!(
            d["people"].to_string(),
            r#"[{"name":"c","requests":5},{"name":"a","requests":2}]"#
        );
    }
}
