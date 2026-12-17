//! `app/src/lib/dns-zone.ts` over the records the Cloudflare reader gives:
//! which records point home, which are mail, which are debris, and what no
//! rule claimed; and `loadZone`'s assembly of them into Network › DNS's zone.
//! Names sort as the app's `localeCompare` sorts them (`locale_cmp`).
use super::super::{feeds, put, Path};
use super::value;
use serde_json::{json, Value};
use std::{cmp::Ordering, collections::BTreeSet};

/// The comment the cloudflared reconciler stamps on the records it owns
/// (`MANAGED`).
const MANAGED: &str = "Managed by fleet.cloudflareRoutes";

/// The primary order of the ASCII the app's collator (ICU's root, `en-US`)
/// gives: punctuation and symbols, then digits, then letters, case aside.
const PRIMARY: &str = " _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$0123456789abcdefghijklmnopqrstuvwxyz";

fn primary(c: char) -> u32 {
    let lower = c.to_ascii_lowercase();
    match PRIMARY.find(lower) {
        Some(i) => i as u32,
        None => 1000 + c as u32,
    }
}

/// `a.localeCompare(b)` for the names a zone holds: the letters' order first
/// (case aside), then lowercase before uppercase, then the code points.
pub(super) fn locale_cmp(a: &str, b: &str) -> Ordering {
    let key = |s: &str| s.chars().map(primary).collect::<Vec<_>>();
    key(a)
        .cmp(&key(b))
        .then_with(|| {
            let case = |s: &str| {
                s.chars()
                    .map(|c| c.is_ascii_uppercase())
                    .collect::<Vec<_>>()
            };
            case(a).cmp(&case(b))
        })
        .then_with(|| a.cmp(b))
}

/// One record, as `toRecord` gives it.
#[derive(Clone, Debug, PartialEq)]
struct Record {
    short: String,
    fqdn: String,
    kind: String,
    content: String,
    proxied: bool,
    comment: Option<String>,
    changed_ago: Option<f64>,
}

impl Record {
    fn json(&self) -> Value {
        json!({
            "short": self.short,
            "fqdn": self.fqdn,
            "type": self.kind,
            "content": self.content,
            "proxied": self.proxied,
            "comment": self.comment,
            "changedAgo": self.changed_ago.map_or(Value::Null, super::num),
        })
    }
    /// `recordKey`: name, type and content.
    fn key(&self) -> (String, String, String) {
        (self.fqdn.clone(), self.kind.clone(), self.content.clone())
    }
}

/// `toRecord(domain)(r)` at the clock `now` (milliseconds).
fn to_record(domain: &str, r: &Value, now: f64) -> Record {
    let fqdn = r["name"].as_str().unwrap_or_default().to_owned();
    let short = if fqdn == domain {
        "@".to_owned()
    } else {
        fqdn.strip_suffix(&format!(".{domain}"))
            .unwrap_or(&fqdn)
            .to_owned()
    };
    let content = r["content"].as_str().unwrap_or_default();
    let content = content.strip_prefix('"').unwrap_or(content);
    let content = content.strip_suffix('"').unwrap_or(content);
    Record {
        short,
        fqdn,
        kind: r["type"].as_str().unwrap_or("?").to_owned(),
        content: content.to_owned(),
        proxied: r["proxied"] == true,
        comment: r["comment"].as_str().map(str::to_owned),
        changed_ago: r["modified_on"]
            .as_str()
            .and_then(super::parse)
            .map(|t| (now - t) / 1000.0),
    }
}

fn by_short(a: &Record, b: &Record) -> Ordering {
    locale_cmp(&a.short, &b.short)
}

/// `isDebris`: a leftover ACME challenge, or a record entered twice.
fn is_debris(r: &Record, all: &[Record]) -> bool {
    r.short.starts_with("_acme-challenge")
        || all
            .iter()
            .filter(|o| o.fqdn == r.fqdn && o.kind == r.kind && o.content == r.content)
            .count()
            > 1
}

/// `isMail`: MX and TXT at a mail domain, its DMARC and its DKIM selectors.
fn is_mail(r: &Record, domains: &[String]) -> bool {
    (domains.contains(&r.fqdn) && (r.kind == "MX" || r.kind == "TXT"))
        || domains.iter().any(|d| {
            r.fqdn == format!("_dmarc.{d}") || r.fqdn.ends_with(&format!("._domainkey.{d}"))
        })
}

/// `/include:(\S+)/g`'s captures.
fn includes(spf: &str) -> Vec<String> {
    let mut found = vec![];
    let mut rest = spf;
    while let Some(i) = rest.find("include:") {
        rest = &rest[i + "include:".len()..];
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        if end > 0 {
            found.push(rest[..end].to_owned());
            rest = &rest[end..];
        }
    }
    found
}

/// `/([-~?+])all/.exec(spf)?.[1]`.
fn qualifier(spf: &str) -> Option<String> {
    let b = spf.as_bytes();
    (1..b.len())
        .find(|&i| b"-~?+".contains(&b[i - 1]) && spf[i..].starts_with("all"))
        .map(|i| (b[i - 1] as char).to_string())
}

/// `/\bp=(\w+)/.exec(dmarc)?.[1]`.
fn policy(dmarc: &str) -> Option<String> {
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let b = dmarc.as_bytes();
    (0..b.len()).find_map(|i| {
        let boundary = i == 0 || !word(b[i - 1]);
        if !(boundary && dmarc[i..].starts_with("p=")) {
            return None;
        }
        let tail = &dmarc[i + 2..];
        let end = tail.bytes().position(|c| !word(c)).unwrap_or(tail.len());
        (end > 0).then(|| tail[..end].to_owned())
    })
}

/// `mailPosture(domain, records)`.
fn mail_posture(domain: &str, records: &[Record]) -> Value {
    let at = |fqdn: &str, kind: &str| {
        records
            .iter()
            .filter(move |r| r.fqdn == fqdn && r.kind == kind)
            .cloned()
            .collect::<Vec<_>>()
    };
    let spf = at(domain, "TXT")
        .into_iter()
        .find(|r| r.content.starts_with("v=spf1"));
    let dmarc = at(&format!("_dmarc.{domain}"), "TXT")
        .into_iter()
        .find(|r| r.content.starts_with("v=DMARC1"));
    const ORDER: [&str; 3] = ["MX", "TXT", "CNAME"];
    let place = |k: &str| ORDER.iter().position(|o| *o == k).map_or(-1, |p| p as i64);
    let mine_of = [domain.to_owned()];
    let mut mine: Vec<Record> = records
        .iter()
        .filter(|r| is_mail(r, &mine_of))
        .cloned()
        .collect();
    mine.sort_by(|a, b| {
        place(&a.kind)
            .cmp(&place(&b.kind))
            .then_with(|| by_short(a, b))
    });
    let mut mx: Vec<String> = at(domain, "MX").into_iter().map(|r| r.content).collect();
    mx.sort();
    json!({
        "records": mine.iter().map(Record::json).collect::<Vec<_>>(),
        "domain": domain,
        "mx": mx,
        "spf": spf.map(|s| json!({"include": includes(&s.content), "qualifier": qualifier(&s.content)})),
        "dkim": records.iter().filter(|r| r.fqdn.ends_with(&format!("._domainkey.{domain}"))).count(),
        "dmarc": dmarc.map(|d| json!({"policy": policy(&d.content)})),
    })
}

/// The export's published names (`publishingFacts().webApps[*].hostname`).
pub(super) async fn published() -> BTreeSet<String> {
    let Some(dir) = std::env::var_os("DAEDALUS_CONTROLLER_EXPORT") else {
        return BTreeSet::new();
    };
    feeds::snapshot(
        &Path::new(&dir).join("publishing.json"),
        Some(&[1.0]),
        |data| {
            Some(
                data?["webApps"]
                    .as_object()?
                    .values()
                    .filter_map(|w| w["hostname"].as_str().map(str::to_owned))
                    .collect::<BTreeSet<_>>(),
            )
        },
    )
    .await
    .unwrap_or_default()
}

/// The zone's records into `data` (`loadZone`, and `loadDns`'s
/// `lan[].public`), at the clock `now`.
pub(super) fn fill(data: &mut Value, reply: &Value, published: &BTreeSet<String>, now: f64) {
    let domain = data["zone"]["domain"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let raw: Option<&Vec<Value>> = value(reply)["result"].as_array();
    let records: Vec<Record> = raw
        .into_iter()
        .flatten()
        .map(|r| to_record(&domain, r, now))
        .collect();
    let lan: Vec<String> = data["lan"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|h| h["fqdn"].as_str().map(str::to_owned))
        .collect();
    let lan_set: BTreeSet<&str> = lan.iter().map(String::as_str).collect();

    // classifyRecords
    let tunnel: BTreeSet<String> = records
        .iter()
        .filter(|r| r.kind == "CNAME" && r.content.ends_with(".cfargotunnel.com"))
        .map(|r| r.fqdn.clone())
        .collect();
    let wan: BTreeSet<String> = records
        .iter()
        .filter(|r| r.kind == "A")
        .map(|r| r.fqdn.clone())
        .collect();
    let home = |r: &Record| tunnel.contains(&r.fqdn) || wan.contains(&r.fqdn);
    let mut names: Vec<&Record> = records.iter().filter(|r| home(r)).collect();
    names.sort_by(|a, b| by_short(a, b));
    let names: Vec<Value> = names
        .into_iter()
        .map(|r| {
            json!({
                "short": r.short,
                "fqdn": r.fqdn,
                "atHome": lan_set.contains(r.fqdn.as_str()),
                "away": if tunnel.contains(&r.fqdn) { "tunnel" } else { "wan" },
                "proxied": r.proxied,
                "managed": r.comment.as_deref() == Some(MANAGED),
                "changedAgo": r.changed_ago.map_or(Value::Null, super::num),
            })
        })
        .collect();
    let mut mail_names: Vec<String> = vec![];
    for r in records.iter().filter(|r| r.kind == "MX") {
        if !mail_names.contains(&r.fqdn) {
            mail_names.push(r.fqdn.clone());
        }
    }
    mail_names.sort();
    let mail: Vec<Value> = mail_names
        .iter()
        .map(|d| mail_posture(d, &records))
        .collect();
    let rest: Vec<&Record> = records
        .iter()
        .filter(|r| !home(r) && !is_mail(r, &mail_names))
        .collect();
    let mut elsewhere: Vec<&Record> = rest
        .iter()
        .copied()
        .filter(|r| !is_debris(r, &records))
        .collect();
    elsewhere.sort_by(|a, b| by_short(a, b));
    let mut leftovers: Vec<&Record> = rest
        .iter()
        .copied()
        .filter(|r| is_debris(r, &records))
        .collect();
    leftovers.sort_by(|a, b| by_short(a, b));
    let mut claimed: BTreeSet<(String, String, String)> = elsewhere
        .iter()
        .chain(&leftovers)
        .map(|r| r.key())
        .collect();
    for r in records.iter().filter(|r| {
        mail_names
            .iter()
            .any(|d| is_mail(r, std::slice::from_ref(d)))
    }) {
        claimed.insert(r.key());
    }
    let unclassified: Vec<&Record> = records
        .iter()
        .filter(|r| !home(r) && !claimed.contains(&r.key()))
        .collect();

    // recentlyChanged
    let mut changed: Vec<&Record> = records.iter().filter(|r| r.changed_ago.is_some()).collect();
    changed.sort_by(|a, b| {
        a.changed_ago
            .unwrap_or(0.0)
            .partial_cmp(&b.changed_ago.unwrap_or(0.0))
            .unwrap_or(Ordering::Equal)
    });
    let changed: Vec<Value> = changed
        .into_iter()
        .take(6)
        .map(|r| {
            let mut v = r.json();
            if r.content.ends_with(".cfargotunnel.com") {
                v["content"] = json!("the tunnel");
            }
            v
        })
        .collect();

    let list = |rows: &[&Record]| json!(rows.iter().map(|r| r.json()).collect::<Vec<_>>());
    let total = raw.map(|r| json!(r.len())).unwrap_or(Value::Null);
    let mail_count: usize = mail
        .iter()
        .map(|m| m["records"].as_array().map_or(0, Vec::len))
        .sum();
    let lan_only = lan_set
        .iter()
        .filter(|h| !tunnel.contains(**h) && !wan.contains(**h))
        .count();
    let mut without_app: Vec<&String> = tunnel.iter().filter(|h| !published.contains(*h)).collect();
    without_app.sort();
    let note = match raw {
        Some(_) => Value::Null,
        None if reply["error"] == "token" => {
            json!("No Cloudflare token in this container. See daedalus-dashboard-keys.")
        }
        None => json!("Cloudflare did not answer for this zone."),
    };
    put(data, "/zone/cf/records", total.clone());
    put(
        data,
        "/zone/tally",
        json!({
            "total": total,
            "house": names.len(),
            "mail": mail_count,
            "elsewhere": elsewhere.len(),
            "leftovers": leftovers.len(),
            "unclassified": unclassified.len(),
        }),
    );
    let fqdns: BTreeSet<String> = names
        .iter()
        .filter_map(|n| n["fqdn"].as_str().map(str::to_owned))
        .collect();
    put(data, "/zone/names", json!(names));
    put(data, "/zone/elsewhere", list(&elsewhere));
    put(data, "/zone/leftovers", list(&leftovers));
    put(data, "/zone/mail", json!(mail));
    put(data, "/zone/unclassified", list(&unclassified));
    put(data, "/zone/changed", json!(changed));
    put(data, "/zone/lanOnly", json!(lan_only));
    put(data, "/zone/drift/tunnelWithoutApp", json!(without_app));
    put(data, "/zone/note", note);
    for name in data["lan"].as_array_mut().into_iter().flatten() {
        let public = name["fqdn"].as_str().is_some_and(|f| fqdns.contains(f));
        name["public"] = json!(public);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_sort_as_node_s_locale_compare() {
        // `[...].sort((a, b) => a.localeCompare(b))` in node:24 (ICU, en-US).
        let mut words = vec![
            "a.example.org",
            "a-b.example.org",
            "a_b",
            "ab",
            "a",
            "@",
            "_dmarc",
            "_acme-challenge",
            "*",
            "www",
            "Www",
            "a1",
            "a10",
            "a2",
            "x.y",
            "x-y",
            "xy",
        ];
        words.sort_by(|a, b| locale_cmp(a, b));
        assert_eq!(
            words,
            [
                "_acme-challenge",
                "_dmarc",
                "@",
                "*",
                "a",
                "a_b",
                "a-b.example.org",
                "a.example.org",
                "a1",
                "a10",
                "a2",
                "ab",
                "www",
                "Www",
                "x-y",
                "x.y",
                "xy"
            ]
        );
    }

    #[test]
    fn the_mail_readings_are_the_app_s_regexes() {
        assert_eq!(
            includes("v=spf1 include:_spf.protonmail.ch include:x.y  mx ~all"),
            ["_spf.protonmail.ch", "x.y"]
        );
        assert_eq!(qualifier("v=spf1 mx ~all").as_deref(), Some("~"));
        assert_eq!(qualifier("v=spf1 -all").as_deref(), Some("-"));
        assert_eq!(qualifier("v=spf1 all"), None);
        assert_eq!(
            policy("v=DMARC1; p=quarantine; sp=none").as_deref(),
            Some("quarantine")
        );
        assert_eq!(policy("v=DMARC1; sp=none"), None);
        assert_eq!(policy("v=DMARC1;p=reject").as_deref(), Some("reject"));
    }

    fn record(name: &str, kind: &str, content: &str, modified: Option<&str>) -> Value {
        json!({"name": name, "type": kind, "content": content, "proxied": kind == "CNAME",
               "comment": if kind == "CNAME" { json!(MANAGED) } else { Value::Null },
               "modified_on": modified})
    }

    #[test]
    fn the_zone_is_load_zone_s() {
        let now = super::super::parse("2026-12-17T00:00:00Z").unwrap();
        let tunnel = "f67bc172-3096-4b17-961e-3cb3d1b5b523.cfargotunnel.com";
        let reply = json!({"status": null, "error": null, "value": {"result": [
            record("app.example.org", "CNAME", tunnel, Some("2026-12-16T00:00:00Z")),
            record("stray.example.org", "CNAME", tunnel, None),
            record("s2.example.org", "A", "203.0.113.9", Some("2026-12-16T23:00:00Z")),
            record("example.org", "MX", "mail.protonmail.ch", None),
            record("example.org", "TXT", "\"v=spf1 include:_spf.protonmail.ch ~all\"", None),
            record("_dmarc.example.org", "TXT", "v=DMARC1; p=quarantine", None),
            record("protonmail._domainkey.example.org", "CNAME", "dkim.proton.ch", None),
            record("example.org", "CNAME", "pages.example.net", None),
            record("_acme-challenge.example.org", "TXT", "token", None),
            record("dup.example.org", "TXT", "x", None),
            record("dup.example.org", "TXT", "x", None),
        ]}});
        let mut data = json!({"zone": {"domain": "example.org", "drift": {"publishedWithoutLan": []}},
            "lan": [{"fqdn": "app.example.org"}, {"fqdn": "nas.example.org"}]});
        let published: BTreeSet<String> = ["app.example.org".to_owned()].into();
        fill(&mut data, &reply, &published, now);
        let z = &data["zone"];
        assert_eq!(
            z["tally"],
            json!({"total": 11, "house": 3, "mail": 4, "elsewhere": 1,
                                      "leftovers": 3, "unclassified": 0})
        );
        assert_eq!(
            z["names"],
            json!([
                {"short": "app", "fqdn": "app.example.org", "atHome": true, "away": "tunnel",
                 "proxied": true, "managed": true, "changedAgo": 86400},
                {"short": "s2", "fqdn": "s2.example.org", "atHome": false, "away": "wan",
                 "proxied": false, "managed": false, "changedAgo": 3600},
                {"short": "stray", "fqdn": "stray.example.org", "atHome": false, "away": "tunnel",
                 "proxied": true, "managed": true, "changedAgo": null}])
        );
        assert_eq!(z["mail"][0]["domain"], json!("example.org"));
        assert_eq!(
            z["mail"][0]["spf"],
            json!({"include": ["_spf.protonmail.ch"], "qualifier": "~"})
        );
        assert_eq!(z["mail"][0]["dkim"], json!(1));
        assert_eq!(z["mail"][0]["dmarc"], json!({"policy": "quarantine"}));
        let types: Vec<&str> = z["mail"][0]["records"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, ["MX", "TXT", "TXT", "CNAME"]);
        assert_eq!(z["elsewhere"][0]["short"], json!("@"));
        let left: Vec<&str> = z["leftovers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["short"].as_str().unwrap())
            .collect();
        assert_eq!(left, ["_acme-challenge", "dup", "dup"]);
        assert_eq!(z["changed"][0]["short"], json!("s2"));
        assert_eq!(z["changed"][1]["content"], json!("the tunnel"));
        assert_eq!(z["changed"].as_array().unwrap().len(), 2);
        assert_eq!(z["lanOnly"], json!(1));
        assert_eq!(
            z["drift"],
            json!({"publishedWithoutLan": [], "tunnelWithoutApp": ["stray.example.org"]})
        );
        assert_eq!(z["note"], Value::Null);
        assert_eq!(z["cf"]["records"], json!(11));
        assert_eq!(
            data["lan"],
            json!([{"fqdn": "app.example.org", "public": true},
                                       {"fqdn": "nas.example.org", "public": false}])
        );
    }

    #[test]
    fn a_failed_read_leaves_an_empty_zone_and_says_why() {
        let mut data =
            json!({"zone": {"domain": "example.org"}, "lan": [{"fqdn": "a.example.org"}]});
        fill(
            &mut data,
            &json!({"status": null, "error": "token", "value": null}),
            &BTreeSet::new(),
            0.0,
        );
        assert_eq!(
            data["zone"]["note"],
            json!("No Cloudflare token in this container. See daedalus-dashboard-keys.")
        );
        assert_eq!(data["zone"]["tally"]["total"], Value::Null);
        assert_eq!(data["zone"]["cf"]["records"], Value::Null);
        assert_eq!(data["zone"]["lanOnly"], json!(1));
        let mut data = json!({"zone": {"domain": "example.org"}, "lan": []});
        fill(
            &mut data,
            &json!({"status": 403, "error": null, "value": null}),
            &BTreeSet::new(),
            0.0,
        );
        assert_eq!(
            data["zone"]["note"],
            json!("Cloudflare did not answer for this zone.")
        );
    }
}
