//! The check of a candidate Cloudflare token (wave 6.5.6): Settings ›
//! Integrations › Cloudflare › Replace token, the app's
//! `core/settings/cloudflare-token.ts` `check`, asked of the sealed reader
//! (agent/edge/src/cloudflare.rs), which alone may dial Cloudflare.
//!
//! The candidate crosses the reader's socket once, after its frame, and is
//! used for these calls and nothing else: it is never stored, logged or
//! answered. The calls are the box's own uses of a token, in the app's
//! order, so a token that would break the box is refused before anything
//! changes: verify it, list the zones and find this box's, write a TXT record
//! and take it away again (a certificate renewal's two calls), read the
//! tunnel. The write and the removal are made with the candidate, never with
//! the box's own token, and neither is ever repeated: a lost answer to a
//! write is reported as uncertain, with the record's name to check.
use super::{hex_id, tunnel_id, Ids};
use serde_json::{json, Value};

/// The frame that asks for a check; the candidate follows it, then EOF.
pub const FRAME: [u8; 16] = *b"CF\ncandidate\0\0\0\0";
/// The longest candidate read (lib/cloudflare-token.ts allows 256).
pub const MAX_TOKEN: usize = 256;
/// What the reply is, at most.
pub const REPLY: usize = 64 * 1024;

/// One call the check makes.
#[derive(Debug, PartialEq, Eq)]
pub enum Call {
    /// GET `user/tokens/verify`.
    Verify,
    /// GET `zones?per_page=50`.
    Zones,
    /// POST `zones/<zone>/dns_records` with `body`.
    Create { zone: String, body: String },
    /// DELETE `zones/<zone>/dns_records/<record>`.
    Delete { zone: String, record: String },
    /// GET `accounts/<account>/cfd_tunnel/<tunnel>`.
    Tunnel { account: String, tunnel: String },
}
impl Call {
    pub fn method(&self) -> &'static str {
        match self {
            Self::Create { .. } => "POST",
            Self::Delete { .. } => "DELETE",
            _ => "GET",
        }
    }
    /// Whether the call changes something at Cloudflare (given more time,
    /// and never retried).
    pub fn writes(&self) -> bool {
        matches!(self, Self::Create { .. } | Self::Delete { .. })
    }
    pub fn path(&self) -> String {
        const API: &str = "/client/v4";
        match self {
            Self::Verify => format!("{API}/user/tokens/verify"),
            Self::Zones => format!("{API}/zones?per_page=50"),
            Self::Create { zone, .. } => format!("{API}/zones/{zone}/dns_records"),
            Self::Delete { zone, record } => format!("{API}/zones/{zone}/dns_records/{record}"),
            Self::Tunnel { account, tunnel } => {
                format!("{API}/accounts/{account}/cfd_tunnel/{tunnel}")
            }
        }
    }
    pub fn body(&self) -> Option<&str> {
        match self {
            Self::Create { body, .. } => Some(body),
            _ => None,
        }
    }
}

/// How a call went, as the app's `getJsonResult` classes it.
#[derive(Debug, PartialEq)]
pub enum Got {
    /// A 2xx answer that is JSON.
    Json(Value),
    /// Another status.
    Status(u16),
    /// No answer, a timeout or one that is no JSON (`status: null`).
    Nothing,
}

/// The calls, made by whoever holds the network.
pub trait Provider {
    fn call(&mut self, call: Call) -> Got;
}

/// `tokenShapeError`, on the trimmed candidate.
pub fn shape_error(value: &str) -> Option<&'static str> {
    let v = value.trim();
    if v.is_empty() {
        return Some("paste the new token.");
    }
    if v.chars().any(char::is_whitespace) {
        return Some("a token has no spaces or line breaks.");
    }
    let ok = (32..=256).contains(&v.len())
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    (!ok).then_some("that does not look like a Cloudflare API token.")
}

fn record_id(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// The app's `check`: the zone names the token can see, sorted, or the
/// sentence saying which permission it lacks.
pub fn check(p: &mut impl Provider, ids: &Ids) -> Result<Vec<String>, String> {
    match p.call(Call::Verify) {
        Got::Json(v) => {
            let status = v["result"]["status"].as_str();
            if status != Some("active") {
                return Err(format!(
                    "Cloudflare says this token is {}.",
                    status.unwrap_or("not active")
                ));
            }
        }
        Got::Status(_) => return Err("Cloudflare does not recognise this token.".into()),
        Got::Nothing => return Err("Cloudflare did not answer; nothing was changed.".into()),
    }

    let Got::Json(zones) = p.call(Call::Zones) else {
        return Err("The token cannot list zones: it needs Zone › Zone › Read.".into());
    };
    let list: Vec<&Value> = zones["result"]
        .as_array()
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    let mut names: Vec<String> = list
        .iter()
        .filter_map(|z| z["name"].as_str())
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .collect();
    // JavaScript's default sort: UTF-16 code units.
    names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    let zone_id = ids.zone.clone().unwrap_or_default();
    let zone = list
        .iter()
        .find(|z| z["id"].as_str() == Some(zone_id.as_str()));
    if !zone_id.is_empty() && zone.is_none() {
        return Err(
            "The token cannot see this box’s zone. Include it under Zone Resources.".into(),
        );
    }

    if let Some(zone_name) = zone.and_then(|z| z["name"].as_str()) {
        // Only a bound id ever reaches a path (the reader's own rule).
        if !hex_id(&zone_id) {
            return Err(
                "The token cannot see this box’s zone. Include it under Zone Resources.".into(),
            );
        }
        let name = format!("_daedalus-token-check.{zone_name}");
        let uncertain = |action: &str| {
            format!(
                "Could not confirm {action}. Check {name} in Cloudflare and remove any leftover check record before retrying."
            )
        };
        let body = json!({
            "type": "TXT",
            "name": name,
            "content": "\"daedalus token check, removed at once\"",
            "ttl": 60,
        })
        .to_string();
        let created = p.call(Call::Create {
            zone: zone_id.clone(),
            body,
        });
        if matches!(created, Got::Status(401 | 403)) {
            return Err("The token cannot write DNS records: it needs Zone › DNS › Edit.".into());
        }
        let record = match &created {
            Got::Json(v) if v["success"] != false => v["result"]["id"].as_str().map(str::to_owned),
            _ => None,
        };
        let Some(record) = record.filter(|r| record_id(r)) else {
            return Err(uncertain("creation of the DNS check record"));
        };
        let removed = p.call(Call::Delete {
            zone: zone_id.clone(),
            record: record.clone(),
        });
        let confirmed = matches!(&removed, Got::Json(v)
            if v["success"] != false && v["result"]["id"].as_str() == Some(record.as_str()));
        if !confirmed {
            return Err(uncertain("removal of the DNS check record"));
        }
    }

    if let (Some(account), Some(tunnel)) = (
        ids.account.as_deref().filter(|a| !a.is_empty()),
        ids.tunnel.as_deref().filter(|t| !t.is_empty()),
    ) {
        let read = if hex_id(account) && tunnel_id(tunnel) {
            p.call(Call::Tunnel {
                account: account.into(),
                tunnel: tunnel.into(),
            })
        } else {
            Got::Nothing
        };
        if !matches!(read, Got::Json(_)) {
            return Err("The token cannot read the tunnel: it needs Account › Cloudflare One Connector: cloudflared › Read.".into());
        }
    }
    Ok(names)
}

/// The reply crossing the socket: `{"ok":true,"zones":[…]}` or
/// `{"ok":false,"reason":"…"}`. It never holds the candidate.
pub fn reply(outcome: &Result<Vec<String>, String>) -> Vec<u8> {
    let v = match outcome {
        Ok(zones) => json!({"ok": true, "zones": zones}),
        Err(reason) => json!({"ok": false, "reason": reason}),
    };
    serde_json::to_vec(&v).unwrap_or_else(|_| b"null".to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZONE: &str = "0123456789abcdef0123456789abcdef";
    const ACCOUNT: &str = "fedcba9876543210fedcba9876543210";
    const TUNNEL: &str = "0f0e0d0c-1111-4222-8333-444455556666";

    struct Fake(Vec<Got>, Vec<Call>);
    impl Provider for Fake {
        fn call(&mut self, call: Call) -> Got {
            self.1.push(call);
            if self.0.is_empty() {
                Got::Nothing
            } else {
                self.0.remove(0)
            }
        }
    }
    fn ids() -> Ids {
        Ids {
            zone: Some(ZONE.into()),
            account: Some(ACCOUNT.into()),
            tunnel: Some(TUNNEL.into()),
        }
    }
    fn zones() -> Got {
        Got::Json(json!({"result":[{"id":ZONE,"name":"example.org"},{"id":"x","name":"b.org"}]}))
    }
    fn active() -> Got {
        Got::Json(json!({"result":{"status":"active"}}))
    }

    #[test]
    fn a_good_token_is_checked_in_the_apps_order() {
        let mut p = Fake(
            vec![
                active(),
                zones(),
                Got::Json(json!({"success":true,"result":{"id":"rec_1"}})),
                Got::Json(json!({"result":{"id":"rec_1"}})),
                Got::Json(json!({"result":{}})),
            ],
            vec![],
        );
        assert_eq!(
            check(&mut p, &ids()).unwrap(),
            vec!["b.org".to_owned(), "example.org".to_owned()]
        );
        assert_eq!(p.1[0], Call::Verify);
        assert_eq!(p.1[1], Call::Zones);
        let Call::Create { zone, body } = &p.1[2] else {
            panic!()
        };
        assert_eq!(zone, ZONE);
        assert!(body.contains("_daedalus-token-check.example.org"));
        assert_eq!(p.1[2].method(), "POST");
        assert_eq!(
            p.1[3].path(),
            format!("/client/v4/zones/{ZONE}/dns_records/rec_1")
        );
        assert_eq!(p.1[3].method(), "DELETE");
        assert_eq!(
            p.1[4].path(),
            format!("/client/v4/accounts/{ACCOUNT}/cfd_tunnel/{TUNNEL}")
        );
    }

    #[test]
    fn each_missing_permission_has_its_sentence() {
        let refused = |gots: Vec<Got>| check(&mut Fake(gots, vec![]), &ids()).unwrap_err();
        assert_eq!(
            refused(vec![]),
            "Cloudflare did not answer; nothing was changed."
        );
        assert_eq!(
            refused(vec![Got::Status(401)]),
            "Cloudflare does not recognise this token."
        );
        assert_eq!(
            refused(vec![Got::Json(json!({"result":{"status":"expired"}}))]),
            "Cloudflare says this token is expired."
        );
        assert_eq!(
            refused(vec![active(), Got::Status(403)]),
            "The token cannot list zones: it needs Zone › Zone › Read."
        );
        assert_eq!(
            refused(vec![active(), Got::Json(json!({"result":[]}))]),
            "The token cannot see this box’s zone. Include it under Zone Resources."
        );
        assert_eq!(
            refused(vec![active(), zones(), Got::Status(403)]),
            "The token cannot write DNS records: it needs Zone › DNS › Edit."
        );
        assert!(refused(vec![active(), zones(), Got::Nothing])
            .starts_with("Could not confirm creation of the DNS check record."));
        assert!(refused(vec![
            active(),
            zones(),
            Got::Json(json!({"result":{"id":"../x"}}))
        ])
        .starts_with("Could not confirm creation"));
        assert!(refused(vec![
            active(),
            zones(),
            Got::Json(json!({"result":{"id":"r"}})),
            Got::Json(json!({"result":{"id":"other"}})),
        ])
        .starts_with("Could not confirm removal of the DNS check record."));
        assert!(refused(vec![
            active(),
            zones(),
            Got::Json(json!({"result":{"id":"r"}})),
            Got::Json(json!({"result":{"id":"r"}})),
            Got::Status(403),
        ])
        .starts_with("The token cannot read the tunnel"));
    }

    #[test]
    fn a_box_with_no_zone_or_tunnel_only_verifies_and_lists() {
        let mut p = Fake(vec![active(), zones()], vec![]);
        assert_eq!(check(&mut p, &Ids::default()).unwrap().len(), 2);
        assert_eq!(p.1.len(), 2);
    }

    #[test]
    fn shapes_and_replies() {
        assert_eq!(shape_error("  "), Some("paste the new token."));
        assert_eq!(
            shape_error("abc def"),
            Some("a token has no spaces or line breaks.")
        );
        assert_eq!(
            shape_error("short"),
            Some("that does not look like a Cloudflare API token.")
        );
        assert_eq!(shape_error(&"a".repeat(40)), None);
        let r: Value = serde_json::from_slice(&reply(&Err("no".into()))).unwrap();
        assert_eq!(r, json!({"ok":false,"reason":"no"}));
        assert_eq!(&FRAME[..12], b"CF\ncandidate");
    }
}
