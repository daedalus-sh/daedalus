//! The services reader's reads: healthchecks' roster, Grafana's ruler and
//! counts, and Pocket ID's admin lists, each read on the reader's private
//! bridge with that service's own key (`app/src/modules/monitoring/data/`:
//! `jobs.ts`, `alerts.ts`; `app/src/core/identity/pocket-id.ts`), and each
//! VPN exit's control server on its control link (`network/data/outbound.ts`:
//! the exit address and the forwarded port; no credential). A fixed
//! frame per read, a fixed service, path and credential kind, and a closed
//! projection cut to the fields the app reads. An answer that is missing,
//! not JSON or of another shape is `null`, as `getJson` gives.
use crate::host::{keep, Shape, Shape::*};
use serde_json::Value;

/// The reply crossing the reader's socket, at most.
pub const REPLY: usize = 256 * 1024;
/// One service's answer, at most.
pub const BODY: usize = 4 * 1024 * 1024;

/// The service a read goes to, on the reader's bridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Healthchecks,
    Grafana,
    PocketId,
    /// A VPN exit's control server, by its place in the reader's list of
    /// exits (`DAEDALUS_SERVICES_EXITS`), on that exit's control link.
    Exit(u8),
}

/// The exits one reader may know, at most.
pub const EXITS: u8 = 4;
/// Gluetun's control server, on every exit's control link.
pub const EXIT_PORT: u16 = 8000;

impl Service {
    /// The container's name and port on the bridge; an exit's comes from the
    /// reader's list.
    pub const fn address(self) -> Option<&'static str> {
        match self {
            Self::Healthchecks => Some("healthchecks:8000"),
            Self::Grafana => Some("grafana:3000"),
            Self::PocketId => Some("pocket-id:1411"),
            Self::Exit(_) => None,
        }
    }
}

/// An exit's name as the reader and the controller take it from their
/// environment: a container name, a DNS label on its control link.
pub fn exit_name(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty()
        && b.len() <= 63
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// The exits named in `list` (comma-separated), in order; `None` when one is
/// not a name or there are more than `EXITS`.
pub fn exits(list: &str) -> Option<Vec<String>> {
    let names: Vec<String> = list
        .split(',')
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .collect();
    (names.len() <= EXITS as usize && names.iter().all(|n| exit_name(n))).then_some(names)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    /// healthchecks' `/api/v1/checks/` (`loadJobs`).
    Checks,
    /// Grafana's ruler (`loadAlerts`).
    Rules,
    Stats,
    /// The contact points, kept as their count.
    Contacts,
    Health,
    /// Pocket ID's admin lists (`idpClients` … `idpSettings`).
    Clients,
    Users,
    Groups,
    /// The application configuration, cut to `allowUserSignups`.
    Settings,
    /// One page of the audit log, newest first (`idpAuditLog`: 1 to 6).
    Audit(u8),
    /// An exit's address as its public-IP lookup found it (`loadTunnel`).
    PublicIp(u8),
    /// An exit's forwarded port.
    PortForward(u8),
}

pub const AUDIT_PAGES: u8 = 6;

pub const ALL: [Read; 23] = [
    Read::Checks,
    Read::Rules,
    Read::Stats,
    Read::Contacts,
    Read::Health,
    Read::Clients,
    Read::Users,
    Read::Groups,
    Read::Settings,
    Read::Audit(1),
    Read::Audit(2),
    Read::Audit(3),
    Read::Audit(4),
    Read::Audit(5),
    Read::Audit(6),
    Read::PublicIp(0),
    Read::PublicIp(1),
    Read::PublicIp(2),
    Read::PublicIp(3),
    Read::PortForward(0),
    Read::PortForward(1),
    Read::PortForward(2),
    Read::PortForward(3),
];

/// The settings the app reads (`signin.ts`: `signups`).
const SETTINGS: &[&str] = &["allowUserSignups"];

const CHECK: Shape = Obj(&[
    ("name", Str),
    ("slug", Str),
    ("status", Str),
    ("last_ping", Str),
    ("next_ping", Str),
    ("n_pings", Num),
]);
const RULE: Shape = Obj(&[
    ("name", Str),
    ("state", Str),
    (
        "annotations",
        Obj(&[("summary", Prose), ("description", Prose)]),
    ),
    (
        "alerts",
        First(&Obj(&[("labels", Obj(&[("severity", Str)]))])),
    ),
]);
const GROUP: Shape = Obj(&[("file", Str), ("name", Str), ("rules", List(&RULE))]);
const NAMED: Shape = Obj(&[("name", Str), ("friendlyName", Str)]);
const CLIENT: Shape = Obj(&[
    ("id", Str),
    ("name", Str),
    ("launchURL", Prose),
    ("callbackURLs", List(&Prose)),
    ("isGroupRestricted", Bool),
]);
const USER: Shape = Obj(&[
    ("id", Str),
    ("username", Str),
    ("displayName", Str),
    ("isAdmin", Bool),
    ("disabled", Bool),
    ("userGroups", List(&NAMED)),
]);
const USER_GROUP: Shape = Obj(&[("name", Str), ("friendlyName", Str), ("userCount", Num)]);
const EVENT: Shape = Obj(&[
    ("id", Str),
    ("createdAt", Str),
    ("event", Str),
    ("username", Str),
    ("device", Str),
    ("city", Str),
    ("country", Str),
    ("data", Obj(&[("clientName", Str)])),
]);

impl Read {
    pub fn frame(self) -> [u8; 16] {
        let mut frame = *b"SVC\n\0\0\0\0\0\0\0\0\0\0\0\0";
        let name: &[u8] = match self {
            Self::Checks => b"checks",
            Self::Rules => b"rules",
            Self::Stats => b"stats",
            Self::Contacts => b"contacts",
            Self::Health => b"health",
            Self::Clients => b"clients",
            Self::Users => b"users",
            Self::Groups => b"groups",
            Self::Settings => b"settings",
            Self::Audit(_) => b"audit",
            Self::PublicIp(_) => b"publicip",
            Self::PortForward(_) => b"portforward",
        };
        frame[4..4 + name.len()].copy_from_slice(name);
        if let Self::Audit(n) | Self::PublicIp(n) | Self::PortForward(n) = self {
            frame[15] = n;
        }
        frame
    }
    pub fn decode(frame: [u8; 16]) -> Option<Self> {
        ALL.into_iter().find(|r| r.frame() == frame)
    }
    pub const fn service(self) -> Service {
        match self {
            Self::Checks => Service::Healthchecks,
            Self::Rules | Self::Stats | Self::Contacts | Self::Health => Service::Grafana,
            Self::PublicIp(n) | Self::PortForward(n) => Service::Exit(n),
            _ => Service::PocketId,
        }
    }
    /// The fixed path (brackets percent-encoded: the same query to the server).
    pub fn path(self) -> String {
        const PAGE: &str = "pagination%5Blimit%5D=100";
        match self {
            Self::Checks => "/api/v1/checks/".into(),
            Self::Rules => "/api/prometheus/grafana/api/v1/rules".into(),
            Self::Stats => "/api/admin/stats".into(),
            Self::Contacts => "/api/v1/provisioning/contact-points".into(),
            Self::Health => "/api/health".into(),
            Self::Clients => format!("/api/admin/clients?{PAGE}"),
            Self::Users => format!("/api/admin/users?{PAGE}"),
            Self::Groups => format!("/api/admin/user-groups?{PAGE}"),
            Self::Settings => "/api/admin/application-configuration".into(),
            Self::Audit(page) => format!(
                "/api/admin/audit-logs?{PAGE}&pagination%5Bpage%5D={page}\
                 &sort%5Bcolumn%5D=createdAt&sort%5Bdirection%5D=desc"
            ),
            Self::PublicIp(_) => "/v1/publicip/ip".into(),
            Self::PortForward(_) => "/v1/portforward".into(),
        }
    }
    const fn shape(self) -> Shape {
        match self {
            Self::Checks => Obj(&[("checks", List(&CHECK))]),
            Self::Rules => Obj(&[("data", Obj(&[("groups", List(&GROUP))]))]),
            Self::Stats => Obj(&[("dashboards", Num), ("datasources", Num)]),
            Self::Contacts => Len,
            Self::Health => Obj(&[("version", Str)]),
            Self::Clients => Obj(&[("data", List(&CLIENT))]),
            Self::Users => Obj(&[("data", List(&USER))]),
            Self::Groups => Obj(&[("data", List(&USER_GROUP))]),
            Self::Settings => List(&Obj(&[("key", Str), ("value", Str)])),
            Self::Audit(_) => Obj(&[
                ("data", List(&EVENT)),
                ("pagination", Obj(&[("totalPages", Num)])),
            ]),
            Self::PublicIp(_) => Obj(&[
                ("public_ip", Str),
                ("country", Str),
                ("city", Str),
                ("region", Str),
                ("organization", Str),
                ("timezone", Str),
            ]),
            Self::PortForward(_) => Obj(&[("port", Num)]),
        }
    }
    /// The reply for this read's answer (`None`: no answer).
    pub fn project(self, body: Option<&[u8]>) -> Vec<u8> {
        let reply = body
            .and_then(|b| serde_json::from_slice::<Value>(b).ok())
            .and_then(|v| keep(&v, &self.shape()))
            .map(|v| match (self, v) {
                (Self::Settings, Value::Array(rows)) => Value::Array(
                    rows.into_iter()
                        .filter(|r| {
                            r.get("key")
                                .and_then(Value::as_str)
                                .is_some_and(|k| SETTINGS.contains(&k))
                        })
                        .collect(),
                ),
                (_, v) => v,
            })
            .unwrap_or(Value::Null);
        serde_json::to_vec(&reply).unwrap_or_else(|_| b"null".to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn frames_are_distinct_and_decode() {
        for r in ALL {
            assert_eq!(Read::decode(r.frame()), Some(r));
            assert!(r.path().starts_with('/'));
            assert!(r
                .path()
                .bytes()
                .all(|b| b.is_ascii_graphic() && !b"[]{}|\\^`\"<>".contains(&b)));
        }
        let mut frames: Vec<_> = ALL.iter().map(|r| r.frame()).collect();
        frames.sort();
        frames.dedup();
        assert_eq!(frames.len(), ALL.len());
        assert_eq!(Read::decode(Read::Audit(7).frame()), None);
        assert_eq!(Read::decode(Read::Audit(0).frame()), None);
        assert_eq!(Read::decode(Read::PublicIp(EXITS).frame()), None);
        assert_eq!(Read::PublicIp(2).service(), Service::Exit(2));
        assert_eq!(Service::Exit(0).address(), None);
    }

    #[test]
    fn exits_are_container_names() {
        assert_eq!(
            exits("gluetun,gluetun-argus"),
            Some(vec!["gluetun".into(), "gluetun-argus".into()])
        );
        assert_eq!(exits(""), Some(vec![]));
        for bad in [
            "Gluetun",
            "gluetun:8000",
            "a,b,c,d,e",
            "1x",
            "g/../x",
            "gluetun.example",
        ] {
            assert_eq!(exits(bad), None, "{bad}");
        }
    }

    #[test]
    fn an_exit_answer_is_its_address_and_port() {
        let ip = json!({"public_ip": "203.0.113.9", "country": "Netherlands", "city": "Amsterdam",
                        "region": "North Holland", "organization": "AS9009 M247", "timezone": "Europe/Amsterdam",
                        "hostname": "x", "location": "52.3,4.9"});
        assert_eq!(
            serde_json::from_slice::<Value>(
                &Read::PublicIp(0).project(Some(ip.to_string().as_bytes()))
            )
            .unwrap(),
            json!({"public_ip": "203.0.113.9", "country": "Netherlands", "city": "Amsterdam",
                   "region": "North Holland", "organization": "AS9009 M247", "timezone": "Europe/Amsterdam"})
        );
        assert_eq!(
            Read::PortForward(1).project(Some(br#"{"port":51413}"#)),
            br#"{"port":51413}"#
        );
    }

    #[test]
    fn answers_are_cut_to_what_the_app_reads() {
        let checks = json!({"checks": [
            {"name": "backup", "slug": "backup", "status": "up", "last_ping": "2026-12-17T10:00:00+00:00",
             "next_ping": null, "n_pings": 4, "ping_url": "https://hc/ping/secret-uuid", "update_url": "x"}
        ]});
        assert_eq!(
            serde_json::from_slice::<Value>(
                &Read::Checks.project(Some(checks.to_string().as_bytes()))
            )
            .unwrap(),
            json!({"checks": [{"name": "backup", "slug": "backup", "status": "up",
                               "last_ping": "2026-12-17T10:00:00+00:00", "n_pings": 4}]})
        );
        let rules = json!({"status": "success", "data": {"groups": [{"file": "Box", "name": "g", "interval": 60,
            "rules": [{"name": "Down", "state": "firing", "query": "up == 0",
                       "annotations": {"summary": "s", "runbook": "r"},
                       "alerts": [{"labels": {"severity": "critical", "instance": "x"}, "value": "1"},
                                  {"labels": {"severity": "warning"}}]}]}]}});
        assert_eq!(
            serde_json::from_slice::<Value>(
                &Read::Rules.project(Some(rules.to_string().as_bytes()))
            )
            .unwrap(),
            json!({"data": {"groups": [{"file": "Box", "name": "g", "rules": [{"name": "Down", "state": "firing",
                "annotations": {"summary": "s"}, "alerts": [{"labels": {"severity": "critical"}}]}]}]}})
        );
        assert_eq!(
            Read::Contacts.project(Some(
                br#"[{"name":"mail","settings":{"addresses":"a@b"}},{}]"#
            )),
            b"2"
        );
        assert_eq!(Read::Contacts.project(Some(b"{}")), b"null");
        let settings = json!([{"key": "allowUserSignups", "value": "withInviteOnly"},
                              {"key": "smtpPassword", "value": "hunter2"}]);
        assert_eq!(
            Read::Settings.project(Some(settings.to_string().as_bytes())),
            br#"[{"key":"allowUserSignups","value":"withInviteOnly"}]"#
        );
        assert_eq!(Read::Stats.project(None), b"null");
        assert_eq!(Read::Stats.project(Some(b"<html>")), b"null");
    }
}
