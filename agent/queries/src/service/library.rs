//! Jellyfin and Calibre-Web service fields only. Metrics, image identity
//! and release feeds are separate reads with their own failure states.
use super::projection::{rows, text, Projection};
use serde_json::{json, Value};

fn days(stamp: &Value, now: i64) -> Option<i64> {
    let s = stamp.as_str()?;
    let then = chrono::DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|t| t.timestamp_millis())
        .or_else(|| {
            chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
                .ok()?
                .and_hms_opt(0, 0, 0)
                .map(|t| t.and_utc().timestamp_millis())
        })?;
    Some(now.saturating_sub(then).max(0) / 86_400_000)
}

fn playing(row: &Value) -> Option<Value> {
    let item = &row["NowPlayingItem"];
    if !item.is_object() {
        return None;
    }
    let state = &row["PlayState"];
    let runtime = item["RunTimeTicks"].as_u64().unwrap_or(0);
    let position = state["PositionTicks"].as_u64().unwrap_or(0);
    let series = text(&item["SeriesName"]);
    let name = text(&item["Name"]);
    let sub = series.as_ref().and(name.as_ref());
    let title = series.as_deref().or(name.as_deref()).unwrap_or("something");
    Some(json!({
        "user": text(&row["UserName"]).as_deref().unwrap_or("someone"),
        "title":title, "sub":sub,
        "pct":(runtime>0).then(|| position as f64 / runtime as f64 * 100.),
        "paused":state["IsPaused"]==true,
        "device":text(&row["DeviceName"]), "method":text(&state["PlayMethod"])
    }))
}

/// The four fixed GET results in System/Info, Items/Counts, Sessions, Users order.
pub fn jellyfin(now: i64, replies: [Option<&[u8]>; 4]) -> Option<Value> {
    let [info, counts, sessions, users] = replies;
    let mut p = Projection::default();
    let (version, name, restart) = p
        .read("info", info, |v| {
            v.is_object().then(|| {
                (
                    text(&v["Version"]),
                    text(&v["ServerName"]),
                    v["HasPendingRestart"] == true,
                )
            })
        })
        .unwrap_or_default();
    let (movies, series, episodes) = p
        .read("counts", counts, |v| {
            v.is_object().then(|| {
                (
                    v["MovieCount"].as_u64(),
                    v["SeriesCount"].as_u64(),
                    v["EpisodeCount"].as_u64(),
                )
            })
        })
        .unwrap_or_default();
    let sessions = p
        .read("sessions", sessions, |v| {
            rows(v)?
                .iter()
                .filter(|s| s.get("NowPlayingItem").is_some())
                .map(playing)
                .collect::<Option<Vec<_>>>()
        })
        .unwrap_or_default();
    let mut people = p
        .read("users", users, |v| {
            Some(
                rows(v)?
                    .iter()
                    .map(|u| {
                        json!({
                            "name":text(&u["Name"]).as_deref().unwrap_or("?"),
                            "lastSeenDays":days(&u["LastActivityDate"],now),
                            "lastLoginDays":days(&u["LastLoginDate"],now)
                        })
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .unwrap_or_default();
    people.sort_by_key(|u| u["lastSeenDays"].as_i64().unwrap_or(i64::MAX));
    p.finish(json!({
        "version":version,"serverName":name,"pendingRestart":restart,"playing":sessions,
        "counts":{"movies":movies,"series":series,"episodes":episodes},"people":people
    }))
}

/// Calibre-Web's /opds/stats response.
pub fn calibre(stats: Option<&[u8]>) -> Option<Value> {
    let mut p = Projection::default();
    let (books, authors, series, categories) = p
        .read("stats", stats, |v| {
            v.is_object().then(|| {
                (
                    v["books"].as_u64(),
                    v["authors"].as_u64(),
                    v["series"].as_u64(),
                    v["categories"].as_u64(),
                )
            })
        })
        .unwrap_or_default();
    p.finish(json!({"books":books,"authors":authors,"series":series,"categories":categories}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_raw_sessions_or_login_details() {
        let v = jellyfin(0, [
            Some(b"[]"), Some(br#"{"MovieCount":0}"#),
            Some(br#"[{"DeviceName":"private"},{"NowPlayingItem":{"Name":"Authorization: Bearer private","Path":"private"}}]"#),
            Some(br#"[{"Name":"one","LastActivityDate":"1970-01-01T00:00:00Z","Policy":{"admin":"private"}}]"#)
        ]).unwrap();
        assert_eq!(v["unavailable"], json!(["info"]));
        assert_eq!(v["data"]["counts"]["movies"], 0);
        assert_eq!(v["data"]["people"][0]["lastSeenDays"], 0);
        assert_eq!(v["data"]["playing"].as_array().unwrap().len(), 1);
        assert!(!v.to_string().contains("private"));
    }
    #[test]
    fn malformed_rows_stay_unavailable() {
        let v = jellyfin(
            0,
            [
                None,
                None,
                Some(br#"[{"NowPlayingItem":[]}]"#),
                Some(b"[[]]"),
            ],
        )
        .unwrap();
        assert_eq!(
            v["unavailable"],
            json!(["info", "counts", "sessions", "users"])
        );
        assert_eq!(
            calibre(Some(b"[1,2]")).unwrap()["unavailable"],
            json!(["stats"])
        );
    }
}
