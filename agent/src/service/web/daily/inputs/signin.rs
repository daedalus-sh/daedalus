//! Home › Sign-in (`home/data/signin.ts`): who can sign in to this house, and
//! to what. Pocket ID's clients, accounts, groups, settings and audit log,
//! read with its own key by the services reader (`daedalus_queries::services`),
//! and the clients nix declares (the export's `sso.json`), shaped as the app's
//! `loadIdp` shaped them before 6.1.6 removed its reads (`git show
//! f5ec0709:app/src/modules/home/data/signin.ts`).
use super::{routes::client_host, services::read, Path, Result, Value};
use crate::service::web::nodes::locale_cmp;
use daedalus_queries::services::{Read, AUDIT_PAGES};
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

/// How far back the activity columns go, a column per day.
const DAYS: i64 = 14;
const DAY_MS: f64 = 86_400_000.0;
/// The id Pocket ID gives the principal behind its static API key.
const STATIC_KEY_USER_ID: &str = "00000000-0000-0000-0000-000000000000";
/// The individual authorizations a client's row carries.
const OPENS: usize = 8;
const AUTHORIZED: [&str; 2] = ["CLIENT_AUTHORIZATION", "NEW_CLIENT_AUTHORIZATION"];
const SIGNED_IN: [&str; 2] = ["SIGN_IN", "TOKEN_SIGN_IN"];

pub(super) async fn idp(data: &mut Value, socket: &Path) -> Result<()> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0);
    let since = now - DAYS as f64 * DAY_MS;
    let (clients, users, groups, settings, log, declared) = tokio::join!(
        read(socket, Read::Clients),
        read(socket, Read::Users),
        read(socket, Read::Groups),
        read(socket, Read::Settings),
        audit_log(socket, since),
        declared(),
    );
    let reads = Reads {
        clients: list(&clients?["data"]),
        users: list(&users?["data"]),
        groups: list(&groups?["data"]),
        settings: settings?,
        log: log?,
        declared,
    };
    fill(data, &reads, now, &local_day);
    Ok(())
}

/// What the tab is shaped from.
struct Reads {
    clients: Vec<Value>,
    users: Vec<Value>,
    groups: Vec<Value>,
    settings: Value,
    /// The audit log back as far as the window, and whether it went further.
    log: (Vec<Value>, bool),
    /// The export's declared clients (`id`, `displayName`), none unpublished.
    declared: Option<Vec<(String, String)>>,
}

fn list(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

/// `idpAuditLog`: newest first, a page at a time, until a page is empty,
/// is the last, or reaches past the window; past six pages, truncated.
async fn audit_log(socket: &Path, since: f64) -> Result<(Vec<Value>, bool)> {
    let mut events = Vec::new();
    for page in 1..=AUDIT_PAGES {
        let body = read(socket, Read::Audit(page)).await?;
        let rows = list(&body["data"]);
        events.extend(rows.iter().cloned());
        let Some(last) = rows.last() else {
            return Ok((events, false));
        };
        let total = body["pagination"]["totalPages"].as_f64();
        if f64::from(page) >= total.unwrap_or(f64::from(page)) {
            return Ok((events, false));
        }
        if parse_ms(&last["createdAt"]).is_some_and(|oldest| oldest < since) {
            return Ok((events, false));
        }
    }
    Ok((events, true))
}

/// `declaredSsoClients`: the export's `sso.json` (schema 1), or none when it
/// is not published, which empties the diff.
async fn declared() -> Option<Vec<(String, String)>> {
    let dir = std::env::var_os("DAEDALUS_CONTROLLER_EXPORT")?;
    crate::service::web::feeds::snapshot(
        &Path::new(&dir).join("sso.json"),
        Some(&[1.0]),
        |data: Option<&Value>| {
            let Some(clients) = data?.get("clients") else {
                return Some(vec![]);
            };
            clients
                .as_array()?
                .iter()
                .map(|c| {
                    Some((
                        c.get("id")?.as_str()?.to_owned(),
                        c.get("displayName")?.as_str()?.to_owned(),
                    ))
                })
                .collect()
        },
    )
    .await
}

/// `Date.parse` of a Pocket ID timestamp (RFC 3339), none when unreadable.
fn parse_ms(v: &Value) -> Option<f64> {
    let t = chrono::DateTime::parse_from_rfc3339(v.as_str()?).ok()?;
    Some(t.timestamp_millis() as f64)
}

/// `localDay(ms)`: the day in the controller's own zone, `YYYY-MM-DD`.
fn local_day(ms: f64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(ms.floor() as i64)
        .single()
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// JavaScript's `Math.round`.
fn js_round(x: f64) -> i64 {
    (x + 0.5).floor() as i64
}

/// `since(seconds)` (lib/format.ts): a relative time in words.
fn ago(ms: f64) -> String {
    let s = ms / 1000.0;
    let r = |unit: f64| js_round(s / unit);
    if !s.is_finite() {
        "—".into()
    } else if s < 45.0 {
        "just now".into()
    } else if s < 5400.0 {
        format!("{} min ago", r(60.0))
    } else if s < 172_800.0 {
        format!("{}h ago", r(3600.0))
    } else if s < 63_072_000.0 {
        format!("{}d ago", r(86_400.0))
    } else {
        format!("{}y ago", r(31_536_000.0))
    }
}

/// A string field, none when absent or not a string (`??` falls through).
fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// `(e.device ?? '').trim() || 'unknown device'`.
fn device(e: &Value) -> String {
    let d = text(e, "device").unwrap_or("").trim();
    if d.is_empty() { "unknown device" } else { d }.to_owned()
}

/// A count and the newest instant behind it, kept in first-seen order as a
/// JavaScript `Map` keeps its keys.
#[derive(Default)]
struct Hits<T> {
    keys: Vec<String>,
    rows: Vec<(u64, f64, Vec<T>)>,
}

impl<T> Hits<T> {
    fn hit(&mut self, key: &str, at: f64) -> &mut Vec<T> {
        let i = match self.keys.iter().position(|k| k == key) {
            Some(i) => i,
            None => {
                self.keys.push(key.to_owned());
                self.rows.push((0, 0.0, Vec::new()));
                self.keys.len() - 1
            }
        };
        let row = &mut self.rows[i];
        row.0 += 1;
        row.1 = row.1.max(at);
        &mut row.2
    }
    fn get(&self, key: &str) -> Option<&(u64, f64, Vec<T>)> {
        self.keys
            .iter()
            .position(|k| k == key)
            .map(|i| &self.rows[i])
    }
}

/// `forwardAuthClient`: the registration the proxy's gate signs in with.
fn forward_auth(c: &Value, host: &str) -> bool {
    match c["callbackURLs"].as_array() {
        Some(urls) if urls.len() == 1 => urls[0] == format!("https://{host}/oidc/callback"),
        _ => false,
    }
}

fn fill(data: &mut Value, r: &Reads, now: f64, day_of: &dyn Fn(f64) -> String) {
    let start = now - DAYS as f64 * DAY_MS;
    let recent: Vec<(&Value, f64)> = r
        .log
        .0
        .iter()
        .filter_map(|e| parse_ms(&e["createdAt"]).map(|at| (e, at)))
        .filter(|&(_, at)| at >= start)
        .collect();
    let event = |e: &Value| text(e, "event").unwrap_or("").to_owned();
    let authorized = |e: &Value| AUTHORIZED.contains(&event(e).as_str());
    let signed_in = |e: &Value| SIGNED_IN.contains(&event(e).as_str());

    // Keyed by client NAME, the only thing the audit log records.
    let mut used: Hits<Value> = Hits::default();
    for &(e, at) in &recent {
        let Some(name) = e["data"]["clientName"].as_str() else {
            continue;
        };
        if !authorized(e) {
            continue;
        }
        let opens = used.hit(name, at);
        if opens.len() < OPENS {
            let id = text(e, "id").map_or_else(|| format!("{name}-{at}"), str::to_owned);
            opens.push(json!({
                "id": id,
                "ago": ago(now - at),
                "username": text(e, "username").unwrap_or("?"),
                "device": device(e),
                "consent": event(e) == "NEW_CLIENT_AUTHORIZATION",
            }));
        }
    }
    let mut devices: Hits<()> = Hits::default();
    let mut sign_ins: Hits<()> = Hits::default();
    for &(e, at) in &recent {
        if signed_in(e) {
            devices.hit(&device(e), at);
            sign_ins.hit(text(e, "username").unwrap_or(""), at);
        }
    }

    let hosts: Vec<Option<String>> = r.clients.iter().map(client_host).collect();
    let on_host = |host: &str| hosts.iter().flatten().filter(|h| *h == host).count();

    let mut clients: Vec<(f64, String, Value)> = r
        .clients
        .iter()
        .zip(&hosts)
        .map(|(c, host)| {
            let name = text(c, "name").unwrap_or("?").to_owned();
            let hit = used.get(&name);
            let shared = host.as_deref().map_or(0, on_host);
            let role = match host.as_deref() {
                Some(h) if shared >= 2 => json!(if forward_auth(c, h) { "gate" } else { "app" }),
                _ => Value::Null,
            };
            let row = json!({
                "id": text(c, "id").unwrap_or(&name),
                "name": name,
                "host": host,
                "used": hit.map_or(0, |h| h.0),
                "lastAgo": hit.map(|h| ago(now - h.1)),
                "restricted": c["isGroupRestricted"] == true,
                "sharesHost": shared > 1,
                "role": role,
                "opens": hit.map_or_else(Vec::new, |h| h.2.clone()),
            });
            (hit.map_or(0.0, |h| h.1), name, row)
        })
        .collect();
    clients.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| locale_cmp(&a.1, &b.1)));

    let mut users: Vec<(f64, Value)> = r
        .users
        .iter()
        .map(|u| {
            let username = text(u, "username");
            let hit = sign_ins.get(username.unwrap_or(""));
            let groups: Vec<&str> = u["userGroups"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|g| text(g, "friendlyName").or(text(g, "name")).unwrap_or("?"))
                .collect();
            let row = json!({
                "username": username.unwrap_or("?"),
                "displayName": text(u, "displayName").or(username).unwrap_or("?"),
                "admin": u["isAdmin"] == true,
                "disabled": u["disabled"] == true,
                "service": text(u, "id") == Some(STATIC_KEY_USER_ID),
                "groups": groups,
                "signIns": hit.map_or(0, |h| h.0),
                "lastSignInAgo": hit.map(|h| ago(now - h.1)),
            });
            (hit.map_or(0.0, |h| h.1), row)
        })
        .collect();
    users.sort_by(|a, b| b.0.total_cmp(&a.0));
    let people = r
        .users
        .iter()
        .filter(|u| text(u, "id") != Some(STATIC_KEY_USER_ID))
        .count();

    let groups: Vec<Value> = r
        .groups
        .iter()
        .map(|g| {
            json!({
                "name": text(g, "friendlyName").or(text(g, "name")).unwrap_or("?"),
                "members": g["userCount"].as_f64().map_or(json!(0), super::services::num),
            })
        })
        .collect();

    let mut device_rows: Vec<(f64, Value)> = devices
        .keys
        .iter()
        .zip(&devices.rows)
        .map(|(name, (n, last, _))| {
            (
                *last,
                json!({"name": name, "signIns": n, "lastAgo": ago(now - last)}),
            )
        })
        .collect();
    device_rows.sort_by(|a, b| b.0.total_cmp(&a.0));

    // The window's days, oldest first, each once: a clock change can name one
    // twice, and a `Map` keeps it where it first stood.
    let mut days: Vec<(String, u64)> = Vec::new();
    for i in (0..DAYS).rev() {
        let day = day_of(now - i as f64 * DAY_MS);
        if !days.iter().any(|(d, _)| *d == day) {
            days.push((day, 0));
        }
    }
    for &(e, at) in &recent {
        if authorized(e) {
            let day = day_of(at);
            if let Some((_, n)) = days.iter_mut().find(|(d, _)| *d == day) {
                *n += 1;
            }
        }
    }

    let signups = r
        .settings
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["value"].is_string())
        .rfind(|s| s["key"] == "allowUserSignups")
        .map_or(Value::Null, |s| s["value"].clone());

    data["clients"] = Value::Array(clients.into_iter().map(|c| c.2).collect());
    data["users"] = Value::Array(users.into_iter().map(|u| u.1).collect());
    data["groups"] = Value::Array(groups);
    data["devices"] = Value::Array(device_rows.into_iter().map(|d| d.1).collect());
    data["daily"] = Value::Array(
        days.into_iter()
            .map(|(date, n)| json!({"date": date, "authorizations": n}))
            .collect(),
    );
    data["window"] = json!({
        "days": DAYS,
        "signIns": recent.iter().filter(|(e, _)| signed_in(e)).count(),
        "authorizations": recent.iter().filter(|(e, _)| authorized(e)).count(),
        "consents": recent.iter().filter(|(e, _)| event(e) == "NEW_CLIENT_AUTHORIZATION").count(),
        "people": people,
    });
    data["signups"] = signups;
    data["truncated"] = json!(r.log.1);
    data["nix"] = nix(&r.clients, r.declared.as_deref());
}

/// Declared against live, keyed on the client id. Only once both sides
/// answered: either one missing empties the diff.
fn nix(clients: &[Value], declared: Option<&[(String, String)]>) -> Value {
    let available = declared.is_some();
    let both = available && !clients.is_empty();
    let declared = declared.unwrap_or_default();
    let by_name = |a: &Value, b: &Value| {
        locale_cmp(
            a["name"].as_str().unwrap_or(""),
            b["name"].as_str().unwrap_or(""),
        )
    };
    let (mut orphans, mut unsynced) = (Vec::new(), Vec::new());
    if both {
        for c in clients {
            if let Some(id) = text(c, "id") {
                if !declared.iter().any(|(d, _)| d == id) {
                    orphans.push(json!({"id": id, "name": text(c, "name").unwrap_or("?")}));
                }
            }
        }
        for (id, name) in declared {
            if !clients.iter().any(|c| text(c, "id").unwrap_or("") == id) {
                unsynced.push(json!({"id": id, "name": name}));
            }
        }
    }
    orphans.sort_by(by_name);
    unsynced.sort_by(by_name);
    json!({
        "available": available,
        "declared": declared.len(),
        "orphans": orphans,
        "unsynced": unsynced,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: f64 = 1_797_000_000_000.0;

    fn at(minutes_ago: f64) -> String {
        chrono::DateTime::from_timestamp_millis((NOW - minutes_ago * 60_000.0) as i64)
            .unwrap()
            .to_rfc3339()
    }

    /// Days by the UTC calendar, so the test does not depend on the zone.
    fn utc_day(ms: f64) -> String {
        chrono::DateTime::from_timestamp_millis(ms as i64)
            .unwrap()
            .format("%Y-%m-%d")
            .to_string()
    }

    fn reads(declared: Option<Vec<(String, String)>>) -> Reads {
        Reads {
            clients: vec![
                json!({"id": "c-gate", "name": "web gate", "callbackURLs": ["https://web.example/oidc/callback"]}),
                json!({"id": "c-app", "name": "Web", "launchURL": "https://web.example/", "callbackURLs": ["https://web.example/auth"], "isGroupRestricted": true}),
                json!({"id": "c-old", "name": "old", "callbackURLs": ["https://old.example/cb"]}),
                json!({"name": "native", "callbackURLs": ["app.immich:///oauth-callback"]}),
            ],
            users: vec![
                json!({"id": STATIC_KEY_USER_ID, "username": "static", "isAdmin": true}),
                json!({"id": "u1", "username": "ana", "displayName": "Ana", "userGroups": [{"name": "admins", "friendlyName": "Admins"}, {"name": "x"}]}),
            ],
            groups: vec![
                json!({"name": "admins", "friendlyName": "Admins", "userCount": 1}),
                json!({}),
            ],
            settings: json!([{"key": "allowUserSignups", "value": "disabled"}, {"key": "other", "value": "y"}]),
            log: (
                vec![
                    json!({"id": "e1", "createdAt": at(10.0), "event": "NEW_CLIENT_AUTHORIZATION", "username": "ana", "device": " Firefox ", "data": {"clientName": "Web"}}),
                    json!({"createdAt": at(20.0), "event": "CLIENT_AUTHORIZATION", "data": {"clientName": "Web"}}),
                    json!({"id": "e3", "createdAt": at(30.0), "event": "SIGN_IN", "username": "ana", "device": "Firefox"}),
                    json!({"id": "e4", "createdAt": at(40.0), "event": "TOKEN_SIGN_IN", "username": "ana"}),
                    json!({"id": "e5", "createdAt": "not a date", "event": "SIGN_IN"}),
                    json!({"id": "e6", "createdAt": at(60.0 * 24.0 * 20.0), "event": "SIGN_IN", "username": "ana"}),
                ],
                false,
            ),
            declared,
        }
    }

    #[test]
    fn the_tab_is_shaped_as_the_app_shaped_it() {
        let declared = Some(vec![
            ("c-gate".into(), "web gate".into()),
            ("c-app".into(), "Web".into()),
            ("c-new".into(), "New".into()),
        ]);
        let mut data = json!({"tab": "signin", "url": "kept"});
        fill(&mut data, &reads(declared), NOW, &utc_day);
        assert_eq!(data["url"], "kept");
        let clients = data["clients"].as_array().unwrap();
        // The used one first, then by name.
        let names: Vec<_> = clients
            .iter()
            .map(|c| c["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["Web", "native", "old", "web gate"]);
        assert_eq!(
            clients[0],
            json!({
                "id": "c-app", "name": "Web", "host": "web.example", "used": 2,
                "lastAgo": "10 min ago", "restricted": true, "sharesHost": true, "role": "app",
                "opens": [
                    {"id": "e1", "ago": "10 min ago", "username": "ana", "device": "Firefox", "consent": true},
                    {"id": format!("Web-{}", NOW - 20.0 * 60_000.0), "ago": "20 min ago", "username": "?", "device": "unknown device", "consent": false}
                ]
            })
        );
        assert_eq!(clients[1]["host"], "");
        assert_eq!(clients[1]["id"], "native");
        assert_eq!(clients[1]["role"], Value::Null);
        assert_eq!(clients[3]["role"], "gate");
        assert_eq!(clients[2]["sharesHost"], false);
        assert_eq!(
            data["users"],
            json!([
                {"username": "ana", "displayName": "Ana", "admin": false, "disabled": false, "service": false,
                 "groups": ["Admins", "x"], "signIns": 2, "lastSignInAgo": "30 min ago"},
                {"username": "static", "displayName": "static", "admin": true, "disabled": false, "service": true,
                 "groups": [], "signIns": 0, "lastSignInAgo": null}
            ])
        );
        assert_eq!(
            data["groups"],
            json!([{"name": "Admins", "members": 1}, {"name": "?", "members": 0}])
        );
        assert_eq!(
            data["devices"],
            json!([
                {"name": "Firefox", "signIns": 1, "lastAgo": "30 min ago"},
                {"name": "unknown device", "signIns": 1, "lastAgo": "40 min ago"}
            ])
        );
        let daily = data["daily"].as_array().unwrap();
        assert_eq!(daily.len(), 14);
        assert_eq!(
            daily[13],
            json!({"date": utc_day(NOW), "authorizations": 2})
        );
        assert_eq!(
            data["window"],
            json!({"days": 14, "signIns": 2, "authorizations": 2, "consents": 1, "people": 1})
        );
        assert_eq!(data["signups"], "disabled");
        assert_eq!(data["truncated"], false);
        assert_eq!(
            data["nix"],
            json!({
                "available": true, "declared": 3,
                "orphans": [{"id": "c-old", "name": "old"}],
                "unsynced": [{"id": "c-new", "name": "New"}]
            })
        );
    }

    #[test]
    fn a_missing_side_empties_the_diff() {
        let mut data = json!({});
        fill(&mut data, &reads(None), NOW, &utc_day);
        assert_eq!(
            data["nix"],
            json!({"available": false, "declared": 0, "orphans": [], "unsynced": []})
        );
        let mut r = reads(Some(vec![("c".into(), "C".into())]));
        r.clients.clear();
        r.settings = Value::Null;
        fill(&mut data, &r, NOW, &utc_day);
        assert_eq!(
            data["nix"],
            json!({"available": true, "declared": 1, "orphans": [], "unsynced": []})
        );
        assert_eq!(data["signups"], Value::Null);
    }

    #[test]
    fn relative_times_read_as_the_app_writes_them() {
        assert_eq!(ago(44_000.0), "just now");
        assert_eq!(ago(89_000.0), "1 min ago");
        assert_eq!(ago(90_000.0), "2 min ago");
        assert_eq!(ago(5_400_000.0), "2h ago");
        assert_eq!(ago(172_800_000.0), "2d ago");
        assert_eq!(ago(63_072_000_000.0), "2y ago");
    }
}
