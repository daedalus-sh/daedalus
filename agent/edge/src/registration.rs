//! Operator-only RDAP comparison. The operator supplies the applied base
//! domain, never a hostname or URL from a browser. Only .me is bound here.
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    io::{self, Read},
    time::{Duration, SystemTime},
};

const LIMIT: usize = 256 * 1024;
pub(crate) const REGISTRY_PATH: &str = "https://rdap.identitydigital.services/rdap/domain/";

fn label(s: &str) -> bool {
    (1..=63).contains(&s.len())
        && !s.starts_with('-')
        && !s.ends_with('-')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub(crate) fn endpoint(domain: &str) -> Option<String> {
    let (name, suffix) = domain.split_once('.')?;
    (suffix.eq_ignore_ascii_case("me") && label(name))
        .then(|| format!("{REGISTRY_PATH}{}", domain.to_ascii_lowercase()))
}

// For display only. No subsequent HTTP call follows links in the document.
fn registrar_link(href: &str) -> Option<String> {
    if href.len() > 2048
        || href.contains(['\\', '@'])
        || href.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let link = url::Url::parse(href).ok()?;
    let host = link.domain()?;
    (link.scheme() == "https"
        && link.port().is_none()
        && link.query().is_none()
        && link.fragment().is_none()
        && !host.contains("identitydigital")
        && host.contains('.')
        && host.split('.').all(label))
    .then(|| link.to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Domain {
    object_class_name: String,
    ldh_name: String,
    #[serde(default)]
    events: Vec<Event>,
    #[serde(default)]
    entities: Vec<Entity>,
    #[serde(default)]
    nameservers: Vec<Nameserver>,
    #[serde(default)]
    status: Vec<String>,
    #[serde(rename = "secureDNS")]
    secure_dns: Option<Security>,
}
#[derive(Deserialize)]
struct Security {
    #[serde(rename = "delegationSigned")]
    signed: Option<bool>,
}
#[derive(Deserialize)]
struct Nameserver {
    #[serde(rename = "ldhName")]
    name: String,
}
#[derive(Deserialize)]
struct Event {
    #[serde(rename = "eventAction")]
    action: String,
    #[serde(rename = "eventDate")]
    date: String,
}
#[derive(Deserialize)]
struct Entity {
    #[serde(default)]
    roles: Vec<String>,
    #[serde(rename = "vcardArray")]
    card: Option<Value>,
    #[serde(default)]
    links: Vec<Link>,
}
#[derive(Deserialize)]
struct Link {
    href: Option<String>,
}

fn name(entity: &Entity) -> Option<&str> {
    entity
        .card
        .as_ref()?
        .get(1)?
        .as_array()?
        .iter()
        .find_map(|field| {
            if field.get(0)?.as_str()? != "fn" {
                return None;
            }
            field
                .get(3)?
                .as_str()
                .filter(|s| !s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
        })
}

// Apply one clock to the whole response. expiresOn must use the controller's
// local day, not the reader container's timezone. The standalone check uses UTC.
pub(crate) fn project(
    domain: &str,
    bytes: &[u8],
    now_ms: i64,
    local_day: impl Fn(DateTime<Utc>) -> String,
) -> Option<Value> {
    if bytes.len() > LIMIT {
        return None;
    }
    let data: Domain = serde_json::from_slice(bytes).ok()?;
    if data.object_class_name != "domain" || !domain.eq_ignore_ascii_case(&data.ldh_name) {
        return None;
    }
    let when = |action: &str| {
        data.events
            .iter()
            .find(|event| event.action == action)
            .map(|event| DateTime::parse_from_rfc3339(&event.date).map(|d| d.to_utc()))
            .transpose()
            .ok()
    };
    let age = |date: DateTime<Utc>| (now_ms - date.timestamp_millis()) as f64 / 1000.;
    let expires = when("expiration")?;
    let registrar = data
        .entities
        .iter()
        .find(|e| e.roles.iter().any(|s| s == "registrar"));
    let link = registrar.and_then(|e| {
        e.links
            .iter()
            .find_map(|l| registrar_link(l.href.as_deref()?))
    });
    let mut servers = Vec::new();
    for server in data.nameservers {
        if server.name.len() > 253 || !server.name.split('.').all(label) {
            return None;
        }
        servers.push(server.name.to_ascii_lowercase());
    }
    servers.sort();
    Some(json!({
        "registrar": registrar.and_then(name),
        "registrarUrl": link,
        "expiresIn": expires.map(|d| -age(d)),
        "expiresOn": expires.map(local_day),
        "registeredAgo": when("registration")?.map(age),
        "changedAgo": when("last changed")?.map(age),
        "status": data.status,
        "signed": data.secure_dns.and_then(|s| s.signed),
        "nameservers": servers,
        "note": null
    }))
}

pub fn check() -> io::Result<()> {
    if std::env::args_os().len() != 2 {
        return Err(io::Error::other("unexpected registration parameters"));
    }
    let domain = std::env::var("BASE_DOMAIN").unwrap_or_default();
    let url =
        endpoint(&domain).ok_or_else(|| io::Error::other("unsupported registration domain"))?;
    let response = ureq::AgentBuilder::new()
        .https_only(true)
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout(Duration::from_secs(6))
        .build()
        .get(&url)
        .set("Accept", "application/rdap+json")
        .set("User-Agent", "daedalus-registration-reader")
        .call()
        .map_err(|_| io::Error::other("registry unavailable"))?;
    if response.status() != 200 {
        return Err(io::Error::other("unexpected registry status"));
    }
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    let now: DateTime<Utc> = SystemTime::now().into();
    let row = project(&domain, &bytes, now.timestamp_millis(), |d| {
        d.date_naive().to_string()
    })
    .ok_or_else(|| io::Error::other("invalid registry response"))?;
    println!("{row}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_applied_domain_can_be_a_registry_path_segment() {
        assert_eq!(
            endpoint("Ab-c.ME").unwrap(),
            format!("{REGISTRY_PATH}ab-c.me")
        );
        for bad in [
            "host.example.me",
            "example.com",
            ".me",
            "-x.me",
            "x-.me",
            "user@evil.me",
            "a/b.me",
            "a%2fb.me",
            "a.me#b.me",
            "a.me?b.me",
            "a.me\n",
            &format!("{}.me", "x".repeat(64)),
        ] {
            assert_eq!(endpoint(bad), None);
        }
    }

    #[test]
    fn only_registry_fields_and_https_links_survive() {
        let body = json!({
            "objectClassName":"domain", "ldhName":"EXAMPLE.me",
            "events":[
                {"eventAction":"expiration","eventDate":"1970-01-01T00:01:00.125Z"},
                {"eventAction":"registration","eventDate":"1970-01-01T01:00:00+01:00"}
            ],
            "entities":[
                {"roles":["registrant"],"vcardArray":["vcard",[["fn",{},"text","private"]]]},
                {"roles":["registrar"],"vcardArray":["vcard",[
                    ["email",{},"text","private"],["fn",{},"text","Registrar"]]],
                    "links":[{"href":"https://rdap.identitydigital.services/rdap/entity/1"},
                        {"href":"javascript:alert(1)"},{"href":"https://registrar.example/rdap/"}]}
            ],
            "status":["client transfer prohibited"], "secureDNS":{"delegationSigned":false},
            "nameservers":[{"ldhName":"c.example"},{"ldhName":"B.example"}]
        });
        assert_eq!(
            project("example.me", body.to_string().as_bytes(), 61_000, |d| (d
                - chrono::TimeDelta::hours(3))
            .date_naive()
            .to_string())
            .unwrap(),
            json!({
                "registrar":"Registrar", "registrarUrl":"https://registrar.example/rdap/",
                "expiresOn":"1969-12-31","expiresIn":-0.875,
                "registeredAgo":61.0,"changedAgo":null,
                "status":["client transfer prohibited"],"signed":false,
                "nameservers":["b.example","c.example"],"note":null
            })
        );
        for bad in [
            "http://link.example",
            "https://example.org@link.example/",
            "file:///etc",
            "https://127.0.0.1",
            "https://link.example:8000/",
            "https://link.example/?key=value",
            "https://link.example/\n",
            "https://link.example/#code",
        ] {
            assert!(registrar_link(bad).is_none());
        }
    }

    #[test]
    fn distinguish_missing_fields_from_invalid_evidence() {
        let read = |bytes: &[u8]| project("example.me", bytes, 0, |_| unreachable!());
        let row = read(br#"{"objectClassName":"domain","ldhName":"example.me"}"#).unwrap();
        for field in [
            "registrar",
            "expiresIn",
            "expiresOn",
            "signed",
            "changedAgo",
        ] {
            assert_eq!(row.get(field), Some(&Value::Null));
        }
        assert_eq!(row["nameservers"], json!([]));
        assert!(read(br#"{"objectClassName":"domain","ldhName":"other.me"}"#).is_none());
        assert!(read(br#"{"objectClassName":"entity","ldhName":"example.me"}"#).is_none());
        assert!(read(br#"{"objectClassName":"domain","ldhName":"example.me","events":[{"eventAction":"expiration","eventDate":"broken"}]}"#).is_none());
        let mut excess = br#"{"objectClassName":"domain","ldhName":"example.me"}"#.to_vec();
        excess.resize(LIMIT + 1, b' ');
        assert!(read(&excess).is_none());
    }
}
