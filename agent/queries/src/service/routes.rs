//! The gateway's routing table and this box's subgen, as AI › Gateway and
//! AI › Providers read them (6.1.2):
//!
//! - `routes`: LiteLLM's `/model/info` as `gatewayRoutes` decodes it
//!   (`app/src/host/providers/gateway.ts`): `{configured, routes, error}`,
//!   every route projected to the seven fields the pages read, and a reply
//!   that does not decode answered with no routes and the decoder's own
//!   sentence (`lib/contract/decode.ts`, which names the path that failed).
//! - `subgen`: whether subgen answered its `/status` (`readSubgen`,
//!   `host/providers/read.ts`), the one fact the Providers tab takes from it.
//!
//! Only these fields cross: never `litellm_params` whole (it can carry a
//! route's own key), never a reply.
use serde_json::{json, Map, Value};

/// What `gatewayRoutes` says when the gateway gives no JSON body.
pub const UNANSWERED: &str = "the gateway did not answer /model/info";

/// `kind` in `decode.ts`: what a value is, in the decoder's words. An absent
/// key is JavaScript's `undefined`.
fn kind(v: Option<&Value>) -> &'static str {
    match v {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
        Some(Value::String(_)) => "string",
        Some(Value::Number(_)) => "number",
        Some(Value::Bool(_)) => "boolean",
    }
}

/// A `DecodeError`'s message: the path (`$` for the document) and the
/// sentence.
fn fail(path: &str, expected: &str, got: Option<&Value>) -> String {
    let at = if path.is_empty() { "$" } else { path };
    format!("{at}: expected {expected}, got {}", kind(got))
}

fn child(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

type Decoded<T> = Result<T, String>;

fn object<'a>(v: Option<&'a Value>, path: &str) -> Decoded<&'a Map<String, Value>> {
    v.and_then(Value::as_object)
        .ok_or_else(|| fail(path, "an object", v))
}

fn string(v: Option<&Value>, path: &str) -> Decoded<String> {
    v.and_then(Value::as_str)
        .map(daedalus_redact::redact)
        .ok_or_else(|| fail(path, "a string", v))
}

/// `optional(str, fallback)`: absent is the fallback, `null` is refused.
fn string_or(v: Option<&Value>, path: &str, fallback: &str) -> Decoded<String> {
    match v {
        None => Ok(fallback.to_owned()),
        v => string(v, path),
    }
}

/// `optional(nullable(str), null)`.
fn nullable_string(v: Option<&Value>, path: &str) -> Decoded<Value> {
    match v {
        None | Some(Value::Null) => Ok(Value::Null),
        v => string(v, path).map(Value::String),
    }
}

/// `new URL(base)`'s `hostname[:port]`, the base itself when it is no URL.
fn host_of(base: &str) -> String {
    match url::Url::parse(base) {
        Ok(u) => {
            let host = u.host_str().unwrap_or_default();
            match u.port() {
                Some(port) => format!("{host}:{port}"),
                None => host.to_owned(),
            }
        }
        Err(_) => base.to_owned(),
    }
}

/// The host a provider's base is dialled at, as `routedBy` reads it
/// (`modules/ai/data/providers.ts`).
pub fn base_host(base: &str) -> String {
    host_of(base)
}

/// `upstream.replace(/^[^/]+\//, '')`: the id without its transport.
pub fn upstream_id(upstream: &str) -> &str {
    match upstream.find('/') {
        Some(i) if i > 0 => &upstream[i + 1..],
        _ => upstream,
    }
}

/// One element of `data`, decoded as `routeDecoder` and mapped as
/// `gatewayRoutes` maps it.
fn route(v: &Value, path: &str) -> Decoded<Value> {
    let r = object(Some(v), path)?;
    let alias = string(r.get("model_name"), &child(path, "model_name"))?;
    let at = child(path, "litellm_params");
    let params = object(r.get("litellm_params"), &at)?;
    let upstream = string_or(params.get("model"), &child(&at, "model"), "")?;
    let base = nullable_string(params.get("api_base"), &child(&at, "api_base"))?;
    let (id, mode, db, daedalus) = match r.get("model_info") {
        None => (Value::Null, Value::Null, false, Value::Null),
        info => {
            let at = child(path, "model_info");
            let info = object(info, &at)?;
            let id = nullable_string(info.get("id"), &child(&at, "id"))?;
            let mode = nullable_string(info.get("mode"), &child(&at, "mode"))?;
            let db = match info.get("db_model") {
                None => false,
                Some(Value::Bool(b)) => *b,
                other => return Err(fail(&child(&at, "db_model"), "a boolean", other)),
            };
            let daedalus = match info.get("daedalus") {
                None | Some(Value::Null) => Value::Null,
                other => {
                    let at = child(&at, "daedalus");
                    let d = object(other, &at)?;
                    let node = string(d.get("node"), &child(&at, "node"))?;
                    let kind = string(d.get("kind"), &child(&at, "kind"))?;
                    let id = string(d.get("id"), &child(&at, "id"))?;
                    json!({"node": node, "kind": kind, "id": id})
                }
            };
            (id, mode, db, daedalus)
        }
    };
    let host = base
        .as_str()
        .map(host_of)
        .map_or(Value::Null, Value::String);
    Ok(json!({
        "id": id,
        "inDb": db,
        "alias": alias,
        "upstream": upstream,
        "host": host,
        "mode": mode,
        "daedalus": daedalus,
    }))
}

fn routes_of(doc: &Value) -> Decoded<Vec<Value>> {
    let top = object(Some(doc), "")?;
    let list = top
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| fail("data", "an array", top.get("data")))?;
    list.iter()
        .enumerate()
        .map(|(i, r)| route(r, &format!("data[{i}]")))
        .collect()
}

/// `gatewayRoutes` for a gateway this box has: `{configured: true, routes,
/// error}` from `/model/info`'s reply (`None`: it gave no JSON body).
pub fn routes(reply: Option<&[u8]>) -> Option<Value> {
    // `getJson` answers null for no body, a body that is not JSON and the
    // JSON `null` alike.
    let doc = reply
        .and_then(|b| serde_json::from_slice::<Value>(b).ok())
        .filter(|v| !v.is_null());
    let (data, unavailable) = match doc {
        None => (
            json!({"configured": true, "routes": [], "error": UNANSWERED}),
            vec!["routes"],
        ),
        Some(doc) => match routes_of(&doc) {
            Ok(routes) => (
                json!({"configured": true, "error": null, "routes": routes}),
                vec![],
            ),
            Err(e) => (
                json!({"configured": true, "routes": [], "error": e}),
                vec!["routes"],
            ),
        },
    };
    Some(json!({"data": data, "unavailable": unavailable}))
}

/// `readSubgen`'s one fact: subgen gave a JSON body (`getJson` not null).
pub fn subgen(reply: Option<&[u8]>) -> Option<Value> {
    let answered = reply
        .and_then(|b| serde_json::from_slice::<Value>(b).ok())
        .is_some_and(|v| !v.is_null());
    let unavailable: &[&str] = if answered { &[] } else { &["subgen"] };
    Some(json!({"data": {"subgen": answered}, "unavailable": unavailable}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(reply: &str) -> Value {
        routes(Some(reply.as_bytes())).unwrap()["data"].clone()
    }

    #[test]
    fn a_route_is_its_seven_fields() {
        let reply = r#"{"data":[{"model_name":"smart","litellm_params":{"model":"openai/qwen","api_base":"http://gpu.lan:8000/api/v1","api_key":"sk-x"},
            "model_info":{"id":"r1","mode":"chat","db_model":true,"daedalus":{"node":"pc","kind":"lemonade","id":"qwen","rev":"9"}}}]}"#;
        assert_eq!(
            data(reply),
            json!({"configured": true, "error": null, "routes": [{
                "id": "r1", "inDb": true, "alias": "smart", "upstream": "openai/qwen",
                "host": "gpu.lan:8000", "mode": "chat",
                "daedalus": {"node": "pc", "kind": "lemonade", "id": "qwen"}}]})
        );
    }

    #[test]
    fn a_reply_that_does_not_decode_names_its_path() {
        for (reply, error) in [
            ("[]", "$: expected an object, got array"),
            ("{}", "data: expected an array, got undefined"),
            (r#"{"data":[1]}"#, "data[0]: expected an object, got number"),
            (
                r#"{"data":[{"model_name":"a"}]}"#,
                "data[0].litellm_params: expected an object, got undefined",
            ),
            (
                r#"{"data":[{"model_name":"a","litellm_params":{"model":null}}]}"#,
                "data[0].litellm_params.model: expected a string, got null",
            ),
            (
                r#"{"data":[{"model_name":"a","litellm_params":{},"model_info":{"db_model":1}}]}"#,
                "data[0].model_info.db_model: expected a boolean, got number",
            ),
        ] {
            assert_eq!(
                data(reply),
                json!({"configured": true, "routes": [], "error": error}),
                "{reply}"
            );
        }
        for reply in [None, Some(&b"null"[..]), Some(b"not json")] {
            assert_eq!(routes(reply).unwrap()["data"]["error"], UNANSWERED);
        }
    }

    #[test]
    fn hosts_and_ids_are_node_s() {
        assert_eq!(host_of("http://gpu.lan:8000/v1"), "gpu.lan:8000");
        assert_eq!(host_of("https://gpu.lan/v1"), "gpu.lan");
        assert_eq!(host_of("http://GPU.lan:80/v1"), "gpu.lan");
        assert_eq!(host_of("http://[::1]:9/"), "[::1]:9");
        assert_eq!(host_of("not a url"), "not a url");
        assert_eq!(upstream_id("openai/a/b"), "a/b");
        assert_eq!(upstream_id("/a"), "/a");
        assert_eq!(upstream_id("plain"), "plain");
    }

    #[test]
    fn subgen_answered_is_any_json_but_null() {
        for (reply, answered) in [
            (None, false),
            (Some(&b"null"[..]), false),
            (Some(b"<html>"), false),
            (Some(b"{}"), true),
            (Some(b"false"), true),
        ] {
            assert_eq!(subgen(reply).unwrap()["data"]["subgen"], answered);
        }
    }
}
