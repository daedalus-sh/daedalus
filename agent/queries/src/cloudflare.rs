//! The Cloudflare reader's reads (`app/src/modules/network/data/`:
//! `dns-zone.ts` for the zone, its records and DNSSEC; `general.ts` and
//! `wireguard.ts` for the tunnel and its ingress rules). The token can edit
//! the whole zone, so the reader that holds it is a container of its own
//! (`agent/edge/src/cloudflare.rs`): one host, `api.cloudflare.com`, GET
//! only, each path fixed here and built from the zone, account and tunnel
//! ids nix binds, never from a caller.
//!
//! The reply carries the outcome as the app's `getJsonResult` classes it
//! (`lib/http.ts`), so the pages' `cfReadError` reads the same either side:
//! `{"status": <HTTP status of a refused read>|null, "error":
//! "malformed"|"timeout"|"unreachable"|"token"|null, "value": <the answer cut
//! to the fields the app reads>|null}`. `"token"` is the reader holding no
//! token, which the app says as "No Cloudflare API token in this container".
pub mod candidate;

use crate::host::{keep, Shape, Shape::*};
use serde_json::{json, Value};

/// The only host the reader dials.
pub const HOST: &str = "api.cloudflare.com";
/// The reply crossing the reader's socket, at most.
pub const REPLY: usize = 1024 * 1024;
/// One Cloudflare answer, at most.
pub const BODY: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    /// `zones/<zone>`: its status, plan and age.
    Zone,
    /// `zones/<zone>/dns_records?per_page=500`.
    Records,
    /// `zones/<zone>/dnssec`.
    Dnssec,
    /// `accounts/<account>/cfd_tunnel/<tunnel>`: its health and connections.
    Tunnel,
    /// `accounts/<account>/cfd_tunnel/<tunnel>/configurations`: the ingress rules.
    Ingress,
    /// `zones?per_page=50`: every zone the token can see, Settings › General's
    /// domain list (core/settings/zones.ts). Needs no bound id.
    Zones,
    /// `user/tokens/verify`: the token's own status and expiry, Settings ›
    /// Integrations' check of it (core/settings/integrations.ts). Needs no
    /// bound id.
    Verify,
}

pub const ALL: [Read; 7] = [
    Read::Zone,
    Read::Records,
    Read::Dnssec,
    Read::Tunnel,
    Read::Ingress,
    Read::Zones,
    Read::Verify,
];

/// The ids the paths are built from, as nix binds them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ids {
    pub zone: Option<String>,
    pub account: Option<String>,
    pub tunnel: Option<String>,
}

/// A zone or account id: 32 lowercase hex digits.
pub fn hex_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A tunnel id: a lowercase UUID.
pub fn tunnel_id(id: &str) -> bool {
    let groups: Vec<&str> = id.split('-').collect();
    groups.len() == 5
        && groups.iter().zip([8, 4, 4, 4, 12]).all(|(g, n)| {
            g.len() == n
                && g.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

/// How a read went, before it is projected.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A 2xx answer's body.
    Answer(Vec<u8>),
    /// Any other status: the read was refused or failed there.
    Status(u16),
    Timeout,
    Unreachable,
    /// No token to read with: nothing was sent.
    NoToken,
}

const RECORD: Shape = Obj(&[
    ("name", Str),
    ("type", Str),
    ("content", Prose),
    ("proxied", Bool),
    ("comment", Opt(&Prose)),
    ("modified_on", Str),
]);
const CONNECTION: Shape = Obj(&[
    ("colo_name", Str),
    ("origin_ip", Str),
    ("opened_at", Str),
    ("client_version", Str),
]);

impl Read {
    pub fn frame(self) -> [u8; 16] {
        let mut frame = *b"CF\n\0\0\0\0\0\0\0\0\0\0\0\0\0";
        let name: &[u8] = match self {
            Self::Zone => b"zone",
            Self::Records => b"records",
            Self::Dnssec => b"dnssec",
            Self::Tunnel => b"tunnel",
            Self::Ingress => b"ingress",
            Self::Zones => b"zones",
            Self::Verify => b"verify",
        };
        frame[3..3 + name.len()].copy_from_slice(name);
        frame
    }
    pub fn decode(frame: [u8; 16]) -> Option<Self> {
        ALL.into_iter().find(|r| r.frame() == frame)
    }
    /// The fixed path under `https://api.cloudflare.com`, or `None` when an
    /// id it needs is not bound (or is not an id).
    pub fn path(self, ids: &Ids) -> Option<String> {
        const API: &str = "/client/v4";
        let zone = ids.zone.as_deref().filter(|z| hex_id(z));
        let tunnel = match (ids.account.as_deref(), ids.tunnel.as_deref()) {
            (Some(a), Some(t)) if hex_id(a) && tunnel_id(t) => Some((a, t)),
            _ => None,
        };
        match self {
            Self::Zone => zone.map(|z| format!("{API}/zones/{z}")),
            Self::Records => zone.map(|z| format!("{API}/zones/{z}/dns_records?per_page=500")),
            Self::Dnssec => zone.map(|z| format!("{API}/zones/{z}/dnssec")),
            Self::Tunnel => tunnel.map(|(a, t)| format!("{API}/accounts/{a}/cfd_tunnel/{t}")),
            Self::Ingress => {
                tunnel.map(|(a, t)| format!("{API}/accounts/{a}/cfd_tunnel/{t}/configurations"))
            }
            Self::Zones => Some(format!("{API}/zones?per_page=50")),
            Self::Verify => Some(format!("{API}/user/tokens/verify")),
        }
    }
    const fn shape(self) -> Shape {
        match self {
            Self::Zone => Obj(&[(
                "result",
                Obj(&[
                    ("name", Str),
                    ("status", Str),
                    ("plan", Obj(&[("name", Str)])),
                    ("created_on", Str),
                ]),
            )]),
            Self::Records => Obj(&[("result", List(&RECORD))]),
            Self::Dnssec => Obj(&[("result", Obj(&[("status", Str)]))]),
            Self::Tunnel => Obj(&[(
                "result",
                Obj(&[
                    ("name", Str),
                    ("status", Str),
                    ("connections", List(&CONNECTION)),
                ]),
            )]),
            Self::Ingress => Obj(&[(
                "result",
                Obj(&[(
                    "config",
                    Obj(&[(
                        "ingress",
                        List(&Obj(&[("hostname", Str), ("service", Prose)])),
                    )]),
                )]),
            )]),
            Self::Zones => Obj(&[
                ("success", Bool),
                (
                    "result",
                    List(&Obj(&[("id", Str), ("name", Str), ("status", Opt(&Str))])),
                ),
            ]),
            Self::Verify => Obj(&[
                ("success", Bool),
                ("result", Obj(&[("status", Str), ("expires_on", Opt(&Str))])),
                ("errors", First(&Obj(&[("message", Prose)]))),
            ]),
        }
    }
    /// The reply for this read's outcome. An answer that is not JSON is
    /// `malformed`, as the app's `res.json()` throws on it; JSON of another
    /// shape keeps what matches (an object with none of the fields is `{}`).
    pub fn project(self, outcome: Outcome) -> Vec<u8> {
        let (status, error, value) = match outcome {
            Outcome::Answer(body) => match serde_json::from_slice::<Value>(&body) {
                Ok(v) => (
                    Value::Null,
                    Value::Null,
                    keep(&v, &self.shape()).unwrap_or(json!({})),
                ),
                Err(_) => (Value::Null, json!("malformed"), Value::Null),
            },
            Outcome::Status(s) => (json!(s), Value::Null, Value::Null),
            Outcome::Timeout => (Value::Null, json!("timeout"), Value::Null),
            Outcome::Unreachable => (Value::Null, json!("unreachable"), Value::Null),
            Outcome::NoToken => (Value::Null, json!("token"), Value::Null),
        };
        let reply = json!({"status": status, "error": error, "value": value});
        serde_json::to_vec(&reply).unwrap_or_else(|_| b"null".to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZONE: &str = "0123456789abcdef0123456789abcdef";
    const ACCOUNT: &str = "fedcba9876543210fedcba9876543210";
    const TUNNEL: &str = "f67bc172-3096-4b17-961e-3cb3d1b5b523";

    fn ids() -> Ids {
        Ids {
            zone: Some(ZONE.into()),
            account: Some(ACCOUNT.into()),
            tunnel: Some(TUNNEL.into()),
        }
    }

    #[test]
    fn frames_are_distinct_and_paths_fixed() {
        for r in ALL {
            assert_eq!(Read::decode(r.frame()), Some(r));
            let path = r.path(&ids()).unwrap();
            assert!(path.starts_with("/client/v4/"));
            assert!(path
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/_-?=".contains(&b)));
        }
        assert_eq!(
            Read::Records.path(&ids()).unwrap(),
            format!("/client/v4/zones/{ZONE}/dns_records?per_page=500")
        );
        assert_eq!(
            Read::Ingress.path(&ids()).unwrap(),
            format!("/client/v4/accounts/{ACCOUNT}/cfd_tunnel/{TUNNEL}/configurations")
        );
        assert_eq!(Read::decode(*b"CF\nzone/../x\0\0\0\0"), None);
    }

    #[test]
    fn only_bound_ids_make_a_path() {
        for bad in [
            "",
            "0123456789ABCDEF0123456789ABCDEF",
            "0123456789abcdef0123456789abcde",
            "../../user/tokens/verifyxxxxxxxxx",
            "0123456789abcdef0123456789abcdef?x",
        ] {
            let ids = Ids {
                zone: Some(bad.into()),
                account: Some(bad.into()),
                ..ids()
            };
            assert_eq!(Read::Zone.path(&ids), None, "{bad}");
            assert_eq!(Read::Tunnel.path(&ids), None, "{bad}");
        }
        for bad in [
            "",
            "f67bc172",
            "F67BC172-3096-4B17-961E-3CB3D1B5B523",
            "f67bc172-3096-4b17-961e-3cb3d1b5b52/",
        ] {
            let ids = Ids {
                tunnel: Some(bad.into()),
                ..ids()
            };
            assert_eq!(Read::Ingress.path(&ids), None, "{bad}");
        }
        assert_eq!(Read::Dnssec.path(&Ids::default()), None);
    }

    fn reply(read: Read, outcome: Outcome) -> Value {
        serde_json::from_slice(&read.project(outcome)).unwrap()
    }

    #[test]
    fn the_outcome_class_crosses_with_the_answer() {
        assert_eq!(
            reply(Read::Tunnel, Outcome::Status(403)),
            json!({"status": 403, "error": null, "value": null})
        );
        assert_eq!(
            reply(Read::Tunnel, Outcome::Answer(b"<html>".to_vec())),
            json!({"status": null, "error": "malformed", "value": null})
        );
        for (outcome, error) in [
            (Outcome::Timeout, "timeout"),
            (Outcome::Unreachable, "unreachable"),
            (Outcome::NoToken, "token"),
        ] {
            assert_eq!(reply(Read::Zone, outcome)["error"], json!(error));
        }
        let tunnel = json!({"success": true, "result": {"id": "x", "status": "healthy",
            "credentials_file": "secret", "connections": [
            {"colo_name": "eze01", "origin_ip": "203.0.113.9", "opened_at": "2026-12-17T10:00:00.123456Z",
             "client_version": "2026.12.1", "uuid": "u", "id": "c"}]}});
        assert_eq!(
            reply(
                Read::Tunnel,
                Outcome::Answer(tunnel.to_string().into_bytes())
            ),
            json!({"status": null, "error": null, "value": {"result": {"status": "healthy", "connections": [
                {"colo_name": "eze01", "origin_ip": "203.0.113.9", "opened_at": "2026-12-17T10:00:00.123456Z",
                 "client_version": "2026.12.1"}]}}})
        );
        let records = json!({"result": [{"id": "r", "name": "a.example.org", "type": "TXT",
            "content": "\"v=spf1 -all\"", "proxied": false, "comment": null, "modified_on": "2026-01-01T00:00:00Z",
            "ttl": 1, "meta": {}}], "result_info": {}});
        assert_eq!(
            reply(
                Read::Records,
                Outcome::Answer(records.to_string().into_bytes())
            )["value"],
            json!({"result": [{"name": "a.example.org", "type": "TXT", "content": "\"v=spf1 -all\"",
                "proxied": false, "comment": null, "modified_on": "2026-01-01T00:00:00Z"}]})
        );
        assert_eq!(
            reply(Read::Dnssec, Outcome::Answer(b"[]".to_vec()))["value"],
            json!({})
        );
    }
}
