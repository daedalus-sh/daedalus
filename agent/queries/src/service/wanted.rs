//! Sonarr and Radarr read-only comparison. The caller supplies the clock
//! and library mount allowlist. No filesystem or service access here.
use super::arr::{common, object, parse};
use serde_json::{json, Value};
const DAY: i64 = 86_400_000;

fn stamp(text: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|d| d.timestamp_millis())
        .or_else(|| {
            chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d")
                .ok()?
                .and_hms_opt(0, 0, 0)
                .map(|d| d.and_utc().timestamp_millis())
        })
}
fn text(v: &Value, default: &str) -> String {
    daedalus_redact::redact(v.as_str().unwrap_or(default))
}
fn queue_row(row: &Value) -> Value {
    let size = row["size"].as_u64().unwrap_or_default();
    let left = row["sizeleft"].as_u64().unwrap_or_default();
    let pct = if size == 0 {
        0.
    } else {
        (size as f64 - left as f64) / size as f64 * 100.
    };
    let issue = row["errorMessage"]
        .as_str()
        .or_else(|| row["statusMessages"][0]["title"].as_str())
        .or_else(|| {
            row["trackedDownloadStatus"]
                .as_str()
                .filter(|s| matches!(*s, "warning" | "error"))
        });
    json!({"title":text(&row["title"],"?"),"status":text(&row["status"],"unknown"),
        "pct":pct,"sizeBytes":size,"issue":issue.map(daedalus_redact::redact)})
}
fn event(row: &Value, now: i64) -> Value {
    let (name, tone) = match row["eventType"].as_str().unwrap_or_default() {
        "downloadFolderImported" | "movieFolderImported" => ("imported", "muted"),
        "downloadFailed" => ("download failed", "bad"),
        "importFailed" => ("import failed", "bad"),
        "episodeFileDeleted" | "movieFileDeleted" => ("file deleted", "warn"),
        "episodeFileRenamed" | "movieFileRenamed" => ("renamed", "muted"),
        "" => ("unknown", "muted"),
        name => (name, "muted"),
    };
    let title = ["series", "movie", "episode"]
        .iter()
        .find_map(|k| row[*k]["title"].as_str())
        .or_else(|| row["sourceTitle"].as_str())
        .unwrap_or("?");
    let age = row["date"]
        .as_str()
        .and_then(stamp)
        .map(|t| now.saturating_sub(t).max(0) / DAY);
    json!({"event":daedalus_redact::redact(name),"tone":tone,"title":daedalus_redact::redact(title),"ageDays":age})
}
fn airing(row: &Value, now: i64) -> Option<Value> {
    let when = row["airDateUtc"].as_str().or_else(|| {
        ["digitalRelease", "physicalRelease", "inCinemas"]
            .iter()
            .filter_map(|k| row[*k].as_str())
            .min()
    })?;
    let date = when.get(..10)?;
    let days = stamp(when)?
        .saturating_sub(now)
        .saturating_add(DAY / 2)
        .div_euclid(DAY);
    let title = row["series"]["title"]
        .as_str()
        .or_else(|| row["seriesTitle"].as_str())
        .or_else(|| row["title"].as_str())
        .unwrap_or("?");
    let sub = row["seasonNumber"]
        .as_u64()
        .zip(row["episodeNumber"].as_u64())
        .map(|(s, e)| {
            format!("S{s:02}E{e:02} · {}", text(&row["title"], ""))
                .trim()
                .to_owned()
        });
    let have = row["hasFile"] == true || row["episodeFileId"].as_u64().unwrap_or_default() > 0;
    Some(
        json!({"title":daedalus_redact::redact(title),"sub":sub,"date":date,"inDays":days,"have":have}),
    )
}

fn records(v: &Value) -> Option<&Vec<Value>> {
    v["records"].as_array()
}

pub fn project(
    app: &str,
    now: i64,
    replies: [Option<&[u8]>; 8],
    library_paths: &[&str],
) -> Option<Value> {
    if !matches!(app, "sonarr" | "radarr") {
        return None;
    }
    let [status, health, items, wanted, queue, calendar, history, disk] = replies;
    let mut missing = vec![];
    let (version, health) = common(app, status, health, &mut missing)?;
    let items = parse::<Vec<Value>>(items);
    let wanted = parse::<Value>(object(wanted)).and_then(|v| v["totalRecords"].as_u64());
    let queue = parse::<Value>(object(queue)).unwrap_or_default();
    let queued = queue["totalRecords"].as_u64();
    let calendar = parse::<Vec<Value>>(calendar);
    let history = parse::<Value>(object(history)).unwrap_or_default();
    let disk = parse::<Vec<Value>>(disk);
    for (key, absent) in [
        ("items", items.is_none()),
        ("wanted", wanted.is_none()),
        ("queue", queued.is_none() || records(&queue).is_none()),
        ("calendar", calendar.is_none()),
        ("history", records(&history).is_none()),
        ("disk", disk.is_none()),
    ] {
        if absent {
            missing.push(key);
        }
    }
    let library = items.as_ref().map(Vec::len);
    let monitored = items
        .as_ref()
        .map(|v| v.iter().filter(|i| i["monitored"] == true).count());
    let size = match items {
        Some(v) => Some(v.iter().try_fold(0u64, |n, i| {
            n.checked_add(i["statistics"]["sizeOnDisk"].as_u64().unwrap_or_default())
        })?),
        None => None,
    };
    let queue: Vec<_> = records(&queue)
        .into_iter()
        .flatten()
        .map(queue_row)
        .collect();
    let mut upcoming: Vec<_> = calendar
        .iter()
        .flatten()
        .filter_map(|row| airing(row, now))
        .collect();
    upcoming.sort_by_key(|v| v["inDays"].as_i64());
    upcoming.truncate(12);
    let history: Vec<_> = records(&history)
        .into_iter()
        .flatten()
        .map(|row| event(row, now))
        .collect();
    let disk: Vec<_> = disk
        .iter()
        .flatten()
        .filter_map(|row| {
            let path = row["path"].as_str()?;
            library_paths.contains(&path).then(|| {
                json!({"path":path,"freeBytes":row["freeSpace"].as_u64().unwrap_or_default(),
        "totalBytes":row["totalSpace"].as_u64().unwrap_or_default()})
            })
        })
        .collect();
    let out = json!({"data":{"app":app,"version":version,"health":health,
        "counts":{"library":library,"monitored":monitored,"wanted":wanted,"queued":queued,"sizeBytes":size},
        "queue":queue,"upcoming":upcoming,"history":history,"disk":disk},"unavailable":missing});
    (serde_json::to_vec(&out).ok()?.len() <= 256 * 1024).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_is_not_unavailable() {
        let mut replies: [Option<&[u8]>; 8] = [None; 8];
        replies[2] = Some(b"[]");
        replies[7] = Some(br#"[{"path":"/config"},{"path":"/library"}]"#);
        let out = project("sonarr", 0, replies, &["/library"]).unwrap();
        assert_eq!(out["data"]["counts"]["library"], 0);
        assert!(out["data"]["counts"]["wanted"].is_null());
        assert_eq!(out["data"]["disk"].as_array().unwrap().len(), 1);
        assert!(!out.to_string().contains("/config"));
        assert!(project("other", 0, replies, &[]).is_none());
    }
    #[test]
    fn rounding_matches_js_and_preserves_midnight() {
        let now = stamp("2024-02-29T12:00:00Z").unwrap();
        let row = json!({"digitalRelease":"2024-03-01","inCinemas":"2024-02-29"});
        assert_eq!(airing(&row, now).unwrap()["inDays"], 0);
        assert_eq!(airing(&row, now + 1).unwrap()["inDays"], -1);
    }
}
