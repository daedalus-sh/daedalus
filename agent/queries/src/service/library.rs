//! Jellyfin and Calibre-Web service fields only. Metrics, image identity
//! and release feeds are separate reads with their own failure states.
use super::projection::{rows, text, Projection};
use base64::{engine::general_purpose::STANDARD, Engine};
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

/// How many films show a picture, and how large one may be: three fit the
/// reply (`Projection::finish`).
const PICTURED: usize = 3;
const PICTURE: usize = 60 * 1024;

/// What is on, in the order Jellyfin gives it.
fn on(sessions: &[u8]) -> Vec<Value> {
    let all: Value = serde_json::from_slice(sessions).unwrap_or_default();
    let all = rows(&all).unwrap_or_default().iter();
    all.filter(|s| s["NowPlayingItem"].is_object())
        .take(8)
        .cloned()
        .collect()
}
/// Where the picture of each film is, one per film: its own wide one, its
/// series', or its cover.
pub fn pictures(sessions: &[u8]) -> Vec<Option<(String, &'static str)>> {
    let of = |item: &Value, id: &str, tags: &str, kind| {
        let some = item[tags].as_array().is_some_and(|t| !t.is_empty())
            || item[tags]["Primary"].is_string();
        let id = item[id].as_str().filter(|_| some)?;
        let sound = id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit());
        sound.then(|| (id.to_owned(), kind))
    };
    on(sessions)
        .iter()
        .take(PICTURED)
        .map(|s| {
            let i = &s["NowPlayingItem"];
            of(i, "Id", "BackdropImageTags", "Backdrop")
                .or_else(|| {
                    of(
                        i,
                        "ParentBackdropItemId",
                        "ParentBackdropImageTags",
                        "Backdrop",
                    )
                })
                .or_else(|| of(i, "Id", "ImageTags", "Primary"))
        })
        .collect()
}
fn picture(bytes: &[u8]) -> Option<String> {
    let kind = match bytes {
        [0xff, 0xd8, 0xff, ..] => "jpeg",
        [0x89, b'P', b'N', b'G', ..] => "png",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
        _ => return None,
    };
    let data = (bytes.len() <= PICTURE).then(|| STANDARD.encode(bytes))?;
    Some(format!("data:image/{kind};base64,{data}"))
}
/// What is on, for Home: who watches stays on Jellyfin's own page. The
/// pictures came back for the films that have one, in order.
pub fn films(sessions: Option<&[u8]>, answered: &[Option<&[u8]>]) -> Option<Value> {
    let mut p = Projection::default();
    let shown = p.read("sessions", sessions, |v| rows(v).map(|_| ()));
    let bytes = sessions.filter(|_| shown.is_some()).unwrap_or_default();
    let mut answered = answered.iter().copied();
    let mut pictures: Vec<Option<String>> = pictures(bytes)
        .into_iter()
        .map(|at| at.and_then(|_| answered.next().flatten()).and_then(picture))
        .collect();
    let films: Vec<Value> = on(bytes)
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let mut film = playing(s)?;
            let runtime = s["NowPlayingItem"]["RunTimeTicks"].as_u64().unwrap_or(0);
            let position = s["PlayState"]["PositionTicks"].as_u64().unwrap_or(0);
            Some(json!({
                "title": film["title"].take(), "part": film["sub"].take(),
                "device": film["device"].take(), "paused": film["paused"].take(),
                "done": film["pct"].as_f64().map(|n| (n / 100.).min(1.)),
                "left": (runtime > 0).then(|| runtime.saturating_sub(position) / 10_000_000),
                "picture": pictures.get_mut(i).and_then(Option::take),
            }))
        })
        .collect();
    p.finish(json!(films))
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
    fn a_film_on_home_has_its_picture_and_names_nobody() {
        let id = "0123456789abcdef0123456789abcdef";
        let sessions = json!([
            {"UserName":"private","DeviceName":"idle"},
            {"UserName":"private","DeviceName":"Living room",
             "PlayState":{"PositionTicks":600_000_000,"IsPaused":false},
             "NowPlayingItem":{"Id":"../x","Name":"One","SeriesName":"A show","RunTimeTicks":1_200_000_000,
               "BackdropImageTags":[],"ParentBackdropItemId":id,"ParentBackdropImageTags":["t"]}},
            {"NowPlayingItem":{"Id":"../x","Name":"Two","BackdropImageTags":["t"]}}
        ])
        .to_string();
        assert_eq!(
            pictures(sessions.as_bytes()),
            [Some((id.to_owned(), "Backdrop")), None]
        );
        let v = films(
            Some(sessions.as_bytes()),
            &[Some(&[0xff, 0xd8, 0xff, 0xe0])],
        )
        .unwrap();
        assert!(!v.to_string().contains("private"));
        let one = &v["data"][0];
        assert_eq!(
            (&one["title"], &one["part"], &one["left"], &one["done"]),
            (&json!("A show"), &json!("One"), &json!(60), &json!(0.5))
        );
        assert_eq!(one["picture"], "data:image/jpeg;base64,/9j/4A==");
        assert_eq!(v["data"][1]["picture"], Value::Null);
        assert_eq!(
            films(None, &[]).unwrap()["unavailable"],
            json!(["sessions"])
        );
        assert_eq!(picture(b"<html>"), None);
    }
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
