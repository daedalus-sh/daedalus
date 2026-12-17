//! Read-only Home service fields. Do not forward state attributes, private
//! network settings, storage paths, API responses or database build banners.
use super::projection::{rows, text, Projection};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

fn number(v: &Value) -> Option<f64> {
    match v.as_str().map(str::trim) {
        Some("") => Some(0.),
        Some(s) => s.parse::<f64>().ok().filter(|v| v.is_finite()),
        None => v.as_f64(),
    }
}

#[derive(Default)]
struct Tally<'a>(BTreeMap<&'a str, (usize, usize)>);
impl<'a> Tally<'a> {
    fn add(&mut self, domain: &'a str) {
        let position = self.0.len();
        self.0.entry(domain).or_insert((0, position)).0 += 1;
    }
    fn top(self, limit: usize) -> Vec<Value> {
        // JS Map preserves the first appearance of each domain on ties.
        let mut entries: Vec<_> = self.0.into_iter().collect();
        entries.sort_by_key(|(_, (count, first))| (std::cmp::Reverse(*count), *first));
        entries.into_iter().take(limit).map(|(domain,(count,_))|
            json!({"label":daedalus_redact::redact(domain),"value":count})
        ).collect()
    }
}

#[derive(Default)]
struct House {
    entities: usize,
    lights: usize,
    lights_on: usize,
    switches_on: usize,
    automations: usize,
    automations_on: usize,
    unavailable: usize,
    dead: Vec<Value>,
    domains: Vec<Value>,
    temperatures: Vec<Value>,
    people: Vec<Value>,
}

fn summarize(v: &Value) -> Option<House> {
    let states = rows(v)?;
    let mut all = Tally::default();
    let mut dead = Tally::default();
    let mut house = House {
        entities: states.len(),
        ..Default::default()
    };
    for row in states {
        let id = row["entity_id"].as_str()?;
        let state = row["state"].as_str()?;
        let mut parts = id.split('.');
        let domain = parts.next()?;
        let fallback = parts.next().unwrap_or(id);
        let attr = &row["attributes"];
        let name =
            || text(&attr["friendly_name"]).unwrap_or_else(|| daedalus_redact::redact(fallback));
        all.add(domain);
        if matches!(state, "unknown" | "unavailable") {
            dead.add(domain);
            house.unavailable += 1;
        }
        let on = usize::from(state == "on");
        match domain {
            "person" => house
                .people
                .push(json!({"name":name(),"home":state=="home"})),
            "light" => {
                house.lights += 1;
                house.lights_on += on;
            }
            "switch" => house.switches_on += on,
            "automation" => {
                house.automations += 1;
                house.automations_on += on;
            }
            _ => (),
        }
        if house.temperatures.len() < 6 && attr["device_class"] == "temperature" {
            if let Some(value) = number(&row["state"]) {
                house
                    .temperatures
                    .push(json!({"label":name(),"value":value}));
            }
        }
    }
    house.dead = dead.top(6);
    house.domains = all.top(8);
    Some(house)
}

pub fn assistant(states: Option<&[u8]>, config: Option<&[u8]>) -> Option<Value> {
    let mut p = Projection::default();
    let state = p.read("states", states, summarize);
    let reachable = state.is_some();
    let h = state.unwrap_or_default();
    let (cfg, integrations) = p
        .read("config", config, |v| {
            v.as_object()?;
            let integrations = match v.get("components") {
                None => None,
                Some(value) => {
                    let mut unique = BTreeSet::new();
                    for s in value.as_array()? {
                        unique.insert(s.as_str()?.split('.').next()?);
                    }
                    Some(unique.len())
                }
            };
            Some((v.clone(), integrations))
        })
        .unwrap_or_default();
    p.finish(json!({
        "version":text(&cfg["version"]),"reachable":reachable,
        "place":{"name":text(&cfg["location_name"]),"country":text(&cfg["country"]),
            "timeZone":text(&cfg["time_zone"]),"state":text(&cfg["state"])},
        "integrations":integrations,"people":h.people,"lightsOn":h.lights_on,
        "lightsTotal":h.lights,"switchesOn":h.switches_on,"entities":h.entities,
        "automations":{"total":h.automations,"on":h.automations_on},
        "unavailable":h.unavailable,"unavailableBy":h.dead,
        "domains":h.domains,"temperatures":h.temperatures
    }))
}

fn user(u: &Value) -> Value {
    json!({
        "name":text(&u["userName"]).as_deref().unwrap_or("?"),
        "photos":u["photos"].as_u64().unwrap_or(0),
        "videos":u["videos"].as_u64().unwrap_or(0),
        "usageBytes":u["usage"].as_u64().unwrap_or(0),
        "quotaBytes":u["quotaSizeInBytes"].as_u64().filter(|&n|n!=0)
    })
}

pub fn immich(stats: Option<&[u8]>, version: Option<&[u8]>) -> Option<Value> {
    let mut p = Projection::default();
    let (stats, users) = p
        .read("statistics", stats, |v| {
            v.as_object()?;
            let users = if v["usageByUser"].is_null() {
                vec![]
            } else {
                rows(&v["usageByUser"])?.iter().map(user).collect()
            };
            Some((v.clone(), users))
        })
        .unwrap_or_default();
    let version = p.read("version", version, |v| {
        let major = v["major"].as_u64()?;
        let minor = v["minor"].as_u64().unwrap_or(0);
        let patch = v["patch"].as_u64().unwrap_or(0);
        Some(format!("{major}.{minor}.{patch}"))
    });
    p.finish(json!({
        "version":version,"photos":stats["photos"].as_u64(),"videos":stats["videos"].as_u64(),
        "usageBytes":stats["usage"].as_u64(),"usagePhotos":stats["usagePhotos"].as_u64(),
        "usageVideos":stats["usageVideos"].as_u64(),"users":users
    }))
}

pub fn nextcloud(info: Option<&[u8]>) -> Option<Value> {
    let mut p = Projection::default();
    let d = p
        .read("info", info, |v| {
            v["ocs"]["data"]
                .as_object()
                .map(|data| Value::Object(data.clone()))
        })
        .unwrap_or_default();
    let nc = &d["nextcloud"];
    let system = &nc["system"];
    let storage = &nc["storage"];
    let shares = &nc["shares"];
    let active = &d["activeUsers"];
    let db = &d["server"]["database"];
    let php = &d["server"]["php"];
    let banner = text(&db["version"])
        .map(|s| s.split(' ').take(2).collect::<Vec<_>>().join(" "))
        .filter(|s| !s.is_empty());
    p.finish(json!({
        "version":text(&system["version"]),"freeBytes":system["freespace"].as_i64(),
        "numFiles":storage["num_files"].as_u64(),"storages":storage["num_storages"].as_u64(),
        "users":{"total":storage["num_users"].as_u64(),"disabled":storage["num_disabled_users"].as_u64()},
        "shares":{"total":shares["num_shares"].as_u64(),"link":shares["num_shares_link"].as_u64(),
            "linkNoPassword":shares["num_shares_link_no_password"].as_u64(),"user":shares["num_shares_user"].as_u64(),
            "group":shares["num_shares_groups"].as_u64(),"mail":shares["num_shares_mail"].as_u64()},
        "active":{"m5":active["last5minutes"].as_u64(),"h1":active["last1hour"].as_u64(),
            "d1":active["last24hours"].as_u64(),"d7":active["last7days"].as_u64()},
        "db":{"type":text(&db["type"]),"version":banner,"sizeBytes":number(&db["size"])},
        "php":{"version":text(&php["version"]),"opcacheHitRate":php["opcache"]["opcache_statistics"]["opcache_hit_rate"].as_f64()},
        "cache":text(&system["memcache.distributed"])
    }))
}

pub fn stirling(status: Option<&[u8]>) -> Option<Value> {
    let mut p = Projection::default();
    let (version, status) = p
        .read("status", status, |v| {
            v.is_object()
                .then(|| (text(&v["version"]), text(&v["status"])))
        })
        .unwrap_or_default();
    p.finish(json!({"version":version,"status":status}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_and_empty_stay_distinct() {
        let empty = assistant(Some(b"[]"), Some(br#"{"components":[42]}"#)).unwrap();
        assert_eq!(empty["data"]["reachable"], true);
        assert_eq!(empty["unavailable"], json!(["config"]));
        let bad = assistant(Some(b"[{}]"), Some(br#"{"latitude":42}"#)).unwrap();
        assert_eq!(bad["data"]["reachable"], false);
        assert_eq!(bad["unavailable"], json!(["states"]));
        assert!(!bad.to_string().contains("latitude"));
        assert_eq!(
            nextcloud(Some(b"{}")).unwrap()["unavailable"],
            json!(["info"])
        );
        assert_eq!(
            stirling(Some(b"[]")).unwrap()["unavailable"],
            json!(["status"])
        );
        assert_eq!(
            immich(Some(br#"{"usageByUser":[[]]}"#), None).unwrap()["unavailable"],
            json!(["statistics", "version"])
        );
    }
}
