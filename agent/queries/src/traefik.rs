//! Network › Proxy: Traefik's own API, `/api/version` and `/api/overview`
//! (`app/src/modules/network/data/proxy.ts`, `loadTraefik`). A fixed frame
//! per path and a closed projection: the three version strings, and the
//! total and error count of each of the three HTTP tables. A Traefik that
//! does not answer, or answers no JSON, is `null`, as `getJson` gives.
use serde_json::{json, Map, Value};

pub const VERSION: [u8; 16] = *b"TRAEFIK\nversion\0";
pub const OVERVIEW: [u8; 16] = *b"TRAEFIK\noverview";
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

#[cfg(test)]
mod tests {
    use super::*;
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
