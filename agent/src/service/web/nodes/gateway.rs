//! 6.3.4 (dormant): the gateway sync's work, while Rust owns the machines.
//! Node's `syncGateway` (host/gateway-sync.ts): every offered provider's
//! downloaded models as LiteLLM routes, through LiteLLM's own model table.
//! The choice and the writes are `daedalus_controller_core::litellm`
//! (`plan`, `reconcile`), checked against Node's recorded runs; when a run
//! happens is `controller::decisions::exec::gateway`. Here, what they need:
//!
//! - the providers (`readFleetProviders`): this box's subgen when the `tv`
//!   module runs, offered as the box's policy says, read at its `/status`;
//!   then every approved machine that is not a phone, one per provider kind
//!   its policy knows, read from what its agent last reported
//!   (`nodes.providers`);
//! - the operator's model policies (`policiesOf`): the box's subgen policy,
//!   and each machine's `policy.providers[kind].models`;
//! - the gateway: `DAEDALUS_GATEWAY_URL` and the key in
//!   `DAEDALUS_GATEWAY_KEY_FILE` (a bare key, or a `LITELLM_API_KEY=` line).
//!   Without both, every run is "no gateway on this box", as Node's is.
use super::super::machines::call;
use super::super::operations::OpError;
use super::super::reports::date_parse;
use super::{box_providers, js_string, lan_domain, light, net_name, rows, NodeRec};
use crate::api::wire::{ApiRequest, NodeId};
use crate::controller::decisions::exec::gateway as slot;
use daedalus_controller_core::litellm::{
    self, inventory, node_reading, subgen_reading, Gateway, Policies, Provider, Read, Row, Summary,
};
use daedalus_controller_core::nodes_file::NODE_PROVIDER_KINDS;
use daedalus_store::{ownership::Executor, Store};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Each call to the gateway (`TIMEOUT_MS`).
const TIMEOUT: Duration = Duration::from_secs(15);
/// The publishing export (`publishingFacts`) and its one accepted version.
const PUBLISHING: &str = "publishing.json";

/// Start the thread that runs the sync, for the life of the process. It
/// syncs only while Rust owns the machines; Node's loop stands down then.
pub(in crate::service) fn start() {
    let spawned = std::thread::Builder::new()
        .name("gateway-sync".into())
        .spawn(|| {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(r) => r,
                Err(error) => {
                    tracing::error!(%error, "the gateway sync has no runtime");
                    return;
                }
            };
            slot::run(&|| false, &mut || {
                owns().then(|| {
                    let summary = runtime.block_on(sync_once());
                    if let Some(error) = &summary.error {
                        tracing::warn!(error, "gateway sync stopped");
                    }
                    summary
                })
            });
        });
    if let Err(error) = spawned {
        tracing::error!(%error, "gateway sync thread");
    }
}

/// Rust owns the machines, unpaused: the store says so.
pub(crate) fn owns() -> bool {
    let Some(file) = std::env::var_os("DAEDALUS_CONTROLLER_STORE") else {
        return false;
    };
    Store::open(Path::new(&file))
        .and_then(|s| s.machines_owner())
        .ok()
        .flatten()
        .is_some_and(|o| o.executor == Executor::Rust && !o.paused)
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// One sync (`syncGateway`): a run that stops carries its error.
async fn sync_once() -> Summary {
    let now = now_ms();
    let Some(mut gw) = Http::from_env() else {
        return Summary::failed(now, "no gateway on this box".into());
    };
    let export = std::env::var_os("DAEDALUS_CONTROLLER_EXPORT").map(PathBuf::from);
    let (readings, policies) = match inputs(export.as_deref(), now as f64).await {
        Ok(read) => (read.reads, read.policies),
        Err(e) => return Summary::failed(now, e),
    };
    let run = tokio::task::spawn_blocking(move || {
        let policies = |p: &Provider| policies.get(&format!("{}/{}", p.machine, p.kind)).cloned();
        litellm::reconcile(&mut gw, &readings, &policies, now)
    })
    .await;
    match run {
        Ok(Ok(summary)) => summary,
        Ok(Err(e)) => Summary::failed(now, e),
        Err(e) => Summary::failed(now, format!("the sync did not finish: {e}")),
    }
}

/// `models` of one provider's policy, as the plan reads it; a value it
/// cannot read is no policy.
fn policies_of(v: Option<&Value>) -> Option<Policies> {
    serde_json::from_value(v?.clone()).ok()
}

/// `hosts.service('subgen')`: where this box's subgen answers, from the
/// publishing export. A missing or invalid one fails the run, as in Node.
pub(in crate::service::web) async fn subgen_base(export: Option<&Path>) -> Result<String, String> {
    let bad = || "Missing or invalid service dependency: subgen".to_owned();
    let dir = export.ok_or_else(bad)?;
    let target = super::super::feeds::snapshot(&dir.join(PUBLISHING), Some(&[1.0]), |data| {
        data?.get("services")?.get("subgen").cloned()
    })
    .await
    .ok_or_else(bad)?;
    let host = target.get("host").and_then(Value::as_str).ok_or_else(bad)?;
    let port = target.get("port").and_then(Value::as_u64).ok_or_else(bad)?;
    let mut chars = host.chars();
    let valid = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !valid || !(1..=65535).contains(&port) {
        return Err(bad());
    }
    Ok(format!("http://{host}:{port}"))
}

/// `readSubgen`: whether its `/status` answered with JSON.
async fn subgen_answered(base: String) -> bool {
    tokio::task::spawn_blocking(move || {
        let url = format!("{}/status", base.trim_end_matches('/'));
        ureq::AgentBuilder::new()
            .timeout(TIMEOUT)
            .redirects(0)
            .build()
            .get(&url)
            .call()
            .ok()
            .filter(|r| (200..300).contains(&r.status()))
            .and_then(|r| r.into_json::<Value>().ok())
            .is_some_and(|v| !v.is_null())
    })
    .await
    .unwrap_or(false)
}

/// What the sync reads, and when each machine last reported its providers
/// (the placement view, nodes/placement.rs, shows that).
pub(super) struct Inputs {
    pub(super) reads: Vec<Read>,
    /// By `machine/kind`.
    pub(super) policies: HashMap<String, Policies>,
    /// `received_at` of each machine's `nodes.providers`, by machine id.
    pub(super) received: HashMap<String, String>,
}

/// `readFleetProviders` and `policiesOf`: the readings, this box first,
/// then the machines in the copy's order; the policies by `machine/kind`.
pub(super) async fn inputs(export: Option<&Path>, now: f64) -> Result<Inputs, String> {
    fn failed(what: &'static str) -> impl Fn(OpError) -> String {
        move |_| format!("{what} could not be read")
    }
    let (tv, box_policy) = box_providers::box_policy(export)
        .await
        .map_err(failed("the box's provider policy"))?;
    let nodes: Vec<NodeRec> = rows().await.map_err(failed("the machines"))?;
    let domain = lan_domain(export).await;
    let mut reads = vec![];
    let mut policies = HashMap::new();
    let mut received_at = HashMap::new();
    if tv {
        let subgen = box_policy.as_ref().and_then(|p| p.get("subgen"));
        let base = subgen_base(export).await?;
        let provider = Provider {
            machine: "box".into(),
            kind: "subgen".into(),
            base: base.clone(),
            offered: subgen.and_then(|s| s.get("offer")) == Some(&Value::Bool(true)),
        };
        if let Some(p) = policies_of(subgen.and_then(|s| s.get("models"))) {
            policies.insert("box/subgen".to_owned(), p);
        }
        reads.push(Read {
            provider,
            reading: subgen_reading(subgen_answered(base).await),
        });
    }
    for n in nodes
        .iter()
        .filter(|n| n.state == "approved" && !light(&n.os))
    {
        let policy = box_providers::value_of(&n.policy);
        let name = js_string(&net_name(n)).unwrap_or_default();
        // One `nodes.providers` per machine.
        let answer = match call(ApiRequest::NodesProviders(NodeId { id: n.id.clone() })).await {
            Ok(Ok(raw)) => Ok(serde_json::from_str::<Value>(raw.get())
                .map_err(|_| "the controller's answer could not be read".to_owned())?),
            Ok(Err(e)) => Err(e.msg),
            Err(_) => Err("the controller could not be asked".to_owned()),
        };
        let received = answer
            .as_ref()
            .ok()
            .and_then(|a| a.get("received_at"))
            .and_then(Value::as_str);
        if let Some(at) = received {
            received_at.insert(n.id.clone(), at.to_owned());
        }
        let received = received.and_then(date_parse);
        for (kind, default_port) in NODE_PROVIDER_KINDS {
            let p = policy.pointer(&format!("/providers/{kind}"));
            let port = p
                .and_then(|p| p.get("port"))
                .and_then(Value::as_u64)
                .unwrap_or(u64::from(*default_port));
            let provider = Provider {
                machine: n.id.clone(),
                kind: (*kind).to_owned(),
                base: format!("http://{name}.{domain}:{port}"),
                offered: p.and_then(|p| p.get("offer")) == Some(&Value::Bool(true)),
            };
            if let Some(m) = policies_of(p.and_then(|p| p.get("models"))) {
                policies.insert(format!("{}/{kind}", n.id), m);
            }
            let reading =
                node_reading(kind, answer.as_ref().map_err(String::as_str), now, received)?;
            reads.push(Read { provider, reading });
        }
    }
    Ok(Inputs {
        reads,
        policies,
        received: received_at,
    })
}

/// LiteLLM's model table over HTTP (`litellmClient`).
pub(super) struct Http {
    base: String,
    key: String,
    timeout: Duration,
}

impl Http {
    pub(super) fn from_env() -> Option<Self> {
        let base = std::env::var("DAEDALUS_GATEWAY_URL")
            .ok()
            .filter(|b| !b.is_empty())?;
        let file = std::env::var_os("DAEDALUS_GATEWAY_KEY_FILE")?;
        let text = std::fs::read_to_string(file).ok()?;
        let key = text
            .lines()
            .find_map(|l| l.strip_prefix("LITELLM_API_KEY="))
            .unwrap_or(text.trim())
            .trim()
            .to_owned();
        if key.is_empty() {
            return None;
        }
        Some(Self::new(
            base.trim_end_matches('/').to_owned(),
            key,
            TIMEOUT,
        ))
    }

    fn new(base: String, key: String, timeout: Duration) -> Self {
        Self { base, key, timeout }
    }
}

mod http;

impl Gateway for Http {
    fn info(&mut self) -> Result<Vec<Row>, String> {
        inventory(&self.call("/model/info", None)?)
    }
    fn add(&mut self, route: &Value) -> Result<(), String> {
        self.call("/model/new", Some(route)).map(drop)
    }
    fn remove(&mut self, id: &str) -> Result<(), String> {
        self.call("/model/delete", Some(&json!({ "id": id })))
            .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_http::{Header, Response, Server};

    // Exercise the transport below reconcile's recorded Gateway calls. A
    // redirect must neither be followed nor count as a successful change.
    fn exchange(path: &str, status: u16, reply: &str) -> Result<(), String> {
        let server = Server::http("127.0.0.1:0").unwrap();
        let mut gateway = Http::new(
            format!("http://{}", server.server_addr()),
            "test".into(),
            Duration::from_secs(2),
        );
        let (method, expected) = match path {
            "/model/info" => ("GET", None),
            "/model/new" => ("POST", Some(json!({"model_name":"fixture"}))),
            "/model/delete" => ("POST", Some(json!({"id":"fixture"}))),
            _ => unreachable!(),
        };
        std::thread::scope(|scope| {
            let client = scope.spawn(move || match path {
                "/model/info" => gateway.info().map(drop),
                "/model/new" => gateway.add(&json!({"model_name":"fixture"})),
                _ => gateway.remove("fixture"),
            });
            let mut request = server
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .unwrap();
            assert_eq!(request.method().as_str(), method);
            assert_eq!(request.url(), path);
            if let Some(expected) = expected {
                assert_eq!(
                    serde_json::from_reader::<_, Value>(request.as_reader()).unwrap(),
                    expected
                );
            }
            let mut response = Response::from_string(reply).with_status_code(status);
            if (300..400).contains(&status) {
                response.add_header(Header::from_bytes("Location", "/unexpected").unwrap());
            }
            request.respond(response).unwrap();
            let result = client.join().unwrap();
            assert!(server.try_recv().unwrap().is_none());
            result
        })
    }

    #[test]
    fn gateway_requires_success_on_every_operation() {
        for path in ["/model/info", "/model/new", "/model/delete"] {
            for status in [302, 307, 403, 503] {
                assert_eq!(
                    exchange(path, status, r#"{"data":[]}"#),
                    Err(format!("{path}: gateway returned {status}"))
                );
            }
        }
        exchange("/model/info", 200, r#"{"data":[]}"#).unwrap();
        assert!(exchange("/model/info", 200, "invalid").is_err());
        exchange("/model/new", 201, "accepted").unwrap();
        exchange("/model/delete", 204, "").unwrap();
    }

    #[test]
    fn gateway_timeout_cannot_confirm_a_write() {
        let server = Server::http("127.0.0.1:0").unwrap();
        let mut gateway = Http::new(
            format!("http://{}", server.server_addr()),
            "test".into(),
            Duration::from_millis(250),
        );
        for headers in [false, true] {
            std::thread::scope(|scope| {
                let client = scope.spawn(|| gateway.remove("fixture"));
                let request = server
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap()
                    .unwrap();
                assert_eq!(request.url(), "/model/delete");
                let mut writer = request.into_writer();
                if headers {
                    writer
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n")
                        .unwrap();
                    writer.flush().unwrap();
                }
                assert!(client.join().unwrap().is_err());
            });
        }
    }
}
