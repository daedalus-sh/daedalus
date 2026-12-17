//! Network › Proxy: Traefik's own API, `/api/version` and `/api/overview`
//! (`app/src/modules/network/data/proxy.ts`, `loadTraefik`). A fixed frame
//! per path and a closed projection: the three version strings, and the
//! total and error count of each of the three HTTP tables. A Traefik that
//! does not answer, or answers no JSON, is `null`, as `getJson` gives.
use serde_json::{json, Map, Value};

pub const VERSION: [u8; 16] = *b"TRAEFIK\nversion\0";
pub const OVERVIEW: [u8; 16] = *b"TRAEFIK\noverview";
/// Every host name either router table serves (`servedHosts`,
/// `network/data/dns-zone.ts`).
pub const SERVED: [u8; 16] = *b"TRAEFIK\nserved\0\0";
/// The served names' reply, at most.
pub const SERVED_REPLY: usize = crate::service::ROUTER_REPLY;
/// The HTTP routers as the routing table reads them (`buildRoutes`,
/// `network/data/proxy.ts`).
pub const ROUTES: [u8; 16] = *b"TRAEFIK\nroutes\0\0";
/// The routes' reply, at most.
pub const ROUTES_REPLY: usize = crate::service::ROUTER_REPLY;
/// What crosses the reader's socket, at most.
pub const REPLY: usize = 4 * 1024;
/// A string longer than this is not one these fields hold.
const TEXT: usize = 128;

/// `{Version, Codename, startDate}`, each kept only as a string.
pub fn version(bytes: Option<&[u8]>) -> Vec<u8> {
    let body = bytes.and_then(|b| serde_json::from_slice::<Value>(b).ok());
    let reply = match body {
        Some(Value::Object(o)) => {
            let mut kept = Map::new();
            for key in ["Version", "Codename", "startDate"] {
                if let Some(Value::String(s)) = o.get(key) {
                    if s.len() <= TEXT {
                        kept.insert(key.into(), json!(s));
                    }
                }
            }
            Value::Object(kept)
        }
        _ => Value::Null,
    };
    serde_json::to_vec(&reply).unwrap_or_else(|_| b"null".to_vec())
}

/// `{http: {routers, services, middlewares: {total, errors}}}`, numbers only.
pub fn overview(bytes: Option<&[u8]>) -> Vec<u8> {
    let body = bytes.and_then(|b| serde_json::from_slice::<Value>(b).ok());
    let reply = match body {
        Some(Value::Object(o)) => {
            let mut http = Map::new();
            if let Some(Value::Object(tables)) = o.get("http") {
                for table in ["routers", "services", "middlewares"] {
                    if let Some(Value::Object(t)) = tables.get(table) {
                        let mut kept = Map::new();
                        for key in ["total", "errors"] {
                            if let Some(n) = t.get(key).filter(|n| n.is_number()) {
                                kept.insert(key.into(), n.clone());
                            }
                        }
                        http.insert(table.into(), Value::Object(kept));
                    }
                }
            }
            json!({ "http": http })
        }
        _ => Value::Null,
    };
    serde_json::to_vec(&reply).unwrap_or_else(|_| b"null".to_vec())
}

/// The names in `Host(...)` and `HostSNI(...)` across the HTTP and TCP
/// tables, sorted; `null` when either table is missing or holds a router
/// without a rule, as `servedHosts` gives (a claim about what is NOT served
/// is never made from an empty list).
pub fn served(http: Option<&[u8]>, tcp: Option<&[u8]>) -> Vec<u8> {
    use crate::service::host_names;
    let reply = match (http.and_then(host_names), tcp.and_then(host_names)) {
        (Some(mut names), Some(other)) => {
            names.extend(other);
            json!(names)
        }
        _ => Value::Null,
    };
    match serde_json::to_vec(&reply) {
        Ok(bytes) if bytes.len() <= SERVED_REPLY => bytes,
        _ => b"null".to_vec(),
    }
}

/// `/Host\(`([^`]+)`\)/.exec(rule)?.[1]`: the first `Host()` whose name runs
/// to the closing backtick and parenthesis.
fn first_host(rule: &str) -> Option<&str> {
    let mut rest = rule;
    while let Some(at) = rest.find("Host(`") {
        rest = &rest[at + "Host(`".len()..];
        let end = rest.find('`')?;
        if end > 0 && rest[end..].starts_with("`)") {
            return Some(&rest[..end]);
        }
    }
    None
}

/// Each HTTP router with a `Host()`, in Traefik's order: its name, that
/// host, whether it is on the tunnel's entry point (`cfweb`), its first
/// `oidc-` middleware and whether it is enabled. `null` when Traefik gave
/// no table, as `getJson` gives (the app then reads it as no routers).
pub fn routes(http: Option<&[u8]>) -> Vec<u8> {
    let text = |v: &Value| v.as_str().filter(|s| s.len() <= 256).map(str::to_owned);
    let rows = http
        .filter(|b| b.len() <= crate::service::ROUTER_BODY)
        .and_then(|b| serde_json::from_slice::<Value>(b).ok())
        .and_then(|v| v.as_array().cloned())
        .filter(|rows| rows.len() <= 1024)
        .map(|rows| {
            rows.iter()
                .filter_map(|r| {
                    let host = first_host(r["rule"].as_str()?)?;
                    (host.len() <= 256).then_some(())?;
                    let strings = |key: &str| -> Vec<String> {
                        r[key]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    };
                    let oidc = strings("middlewares")
                        .into_iter()
                        .find(|m| m.starts_with("oidc-") && m.len() <= 256);
                    Some(json!({
                        "name": text(&r["name"]),
                        "host": host,
                        "remote": strings("entryPoints").iter().any(|e| e == "cfweb"),
                        "oidc": oidc,
                        // `status !== undefined && status !== 'enabled'`.
                        "disabled": r.get("status").is_some_and(|s| s != "enabled"),
                    }))
                })
                .collect::<Vec<_>>()
        });
    match serde_json::to_vec(&rows) {
        Ok(bytes) if bytes.len() <= ROUTES_REPLY => bytes,
        _ => b"null".to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routes_keep_what_the_table_reads() {
        let http = br#"[
            {"name":"a@file","rule":"Host(`a.example`) || Host(`b.example`)","entryPoints":["websecure","cfweb"],
             "middlewares":["headers@file","oidc-a@file"],"status":"enabled","service":"s","tls":{}},
            {"name":"api@internal","rule":"PathPrefix(`/api`)"},
            {"name":"x","rule":"Host(`bad`b`) || Host(`c.example`)","status":"disabled"},
            {"rule":"Host(``)"}
        ]"#;
        let reply: Value = serde_json::from_slice(&routes(Some(http))).unwrap();
        assert_eq!(
            reply,
            json!([
                {"name": "a@file", "host": "a.example", "remote": true, "oidc": "oidc-a@file", "disabled": false},
                {"name": "x", "host": "c.example", "remote": false, "oidc": null, "disabled": true}
            ])
        );
        assert_eq!(routes(None), b"null");
        assert_eq!(routes(Some(b"{}")), b"null");
    }
    #[test]
    fn served_is_both_tables_names_or_nothing() {
        let http =
            br#"[{"name":"a@file","rule":"Host(`b.example`) || Host(`a.example`)","service":"x"}]"#;
        let tcp = br#"[{"rule":"HostSNI(`pg.example`)"}]"#;
        assert_eq!(
            served(Some(http), Some(tcp)),
            br#"["a.example","b.example","pg.example"]"#
        );
        assert_eq!(served(Some(http), None), b"null");
        assert_eq!(
            served(Some(http), Some(br#"[{"name":"no rule"}]"#)),
            b"null"
        );
        assert_eq!(served(Some(b"[]"), Some(b"[]")), b"[]");
    }
    #[test]
    fn projections_are_closed_and_null_without_an_answer() {
        assert_eq!(version(None), b"null");
        assert_eq!(version(Some(b"<html>")), b"null");
        let v: Value = serde_json::from_slice(&version(Some(
            br#"{"Version":"3.6.4","Codename":"ramequin","startDate":"2026-12-17T10:00:00.5Z","pilot":{"x":1},"Extra":"y"}"#,
        )))
        .unwrap();
        assert_eq!(
            v,
            json!({"Version":"3.6.4","Codename":"ramequin","startDate":"2026-12-17T10:00:00.5Z"})
        );
        let o: Value = serde_json::from_slice(&overview(Some(
            br#"{"http":{"routers":{"total":40,"warnings":1,"errors":2},"services":{"total":30},"other":{}},"tcp":{"routers":{"total":1}},"features":{"tracing":""}}"#,
        )))
        .unwrap();
        assert_eq!(
            o,
            json!({"http":{"routers":{"total":40,"errors":2},"services":{"total":30}}})
        );
        assert_eq!(overview(Some(b"[]")), b"null");
        assert!(version(Some(&[b'x'; 10])).len() <= REPLY);
    }
}
