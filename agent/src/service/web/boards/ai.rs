//! Ai (app/src/modules/ai/data/): the gateway's skeleton (`loadLitellm`,
//! with the routes and the machines' names), the apps and agents that hold
//! a gateway key, and Hermes Agent's pins, client and jobs. The figures are
//! the controller's metric inputs. Providers is answered whole
//! (`providers.rs`): every machine's model server read as Node's
//! `readFleetProviders` reads it.
use super::super::deploy::builder as deploy;
use super::super::operations::OpError;
use super::super::reports::{self, J};
use super::gaming::answer;
use super::{arr, b, empty_gap, field, items, n, num, o, pending_gap, s, text, Facts, Load, NULL};
use serde_json::Value;

pub(super) async fn load(f: &Facts, tab: &str) -> Load {
    match tab {
        "gateway" => gateway(f).await,
        "consumers" => consumers(f).await,
        "hermes-agent" => hermes(f).await,
        "providers" => super::providers::load(f).await,
        _ => Err(OpError::Failed),
    }
}

const DAYS: i64 = 14;
pub(super) const UNANSWERED: &str = "the gateway did not answer /model/info";

/// `ctx.gateway !== null`. The app's pair is LITELLM_BASE_URL and
/// LITELLM_API_KEY; the controller's is the same gateway's URL and key file
/// (fleet.daedalus.gatewayUrl/gatewayKeyFile), both set by the module that
/// runs it. Only their presence is read here, never the key.
pub(super) fn configured() -> bool {
    let set = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    set("DAEDALUS_GATEWAY_URL") && set("DAEDALUS_GATEWAY_KEY_FILE")
}

fn volume(extra: Vec<(&'static str, J)>) -> J {
    let mut fields = vec![("requests", n(0.0)), ("failed", n(0.0)), ("tokens", n(0.0))];
    fields.extend(extra);
    o(fields)
}
fn rejected() -> J {
    o(vec![
        ("keys", n(0.0)),
        ("requests", n(0.0)),
        ("last", NULL),
        ("live", n(0.0)),
    ])
}

/// `loadLitellm`: the skeleton the controller's metrics fill.
fn litellm(f: &Facts, url: String) -> Vec<(&'static str, J)> {
    if !configured() {
        return vec![
            ("url", s(&url)),
            ("configured", b(false)),
            ("version", NULL),
            ("gap", empty_gap()),
            ("freshness", NULL),
            ("daily", arr()),
            ("today", NULL),
            ("window", volume(vec![("days", n(0.0))])),
            ("partial", b(false)),
            ("inFlight", NULL),
            ("overheadMs", NULL),
            ("endpoints", arr()),
            ("callers", arr()),
            ("rejected", rejected()),
            ("mcp", arr()),
            ("mcpServers", arr()),
            ("neighbours", arr()),
        ];
    }
    let now = super::pages::now_ms();
    let daily: Vec<J> = (0..DAYS)
        .map(|i| {
            let date = super::pages::local_day(now - (DAYS - 1 - i) * 86_400_000);
            o(vec![
                ("date", s(&date)),
                ("requests", n(0.0)),
                ("failed", n(0.0)),
                ("tokens", n(0.0)),
            ])
        })
        .collect();
    let today = daily.last().cloned().unwrap_or(NULL);
    let days = daily.len() as f64;
    vec![
        ("url", s(&url)),
        ("configured", b(true)),
        ("metricsState", s("pending")),
        ("callerLinks", arr()),
        ("version", NULL),
        ("gap", empty_gap()),
        ("freshness", f.freshness("litellm")),
        ("daily", J::Arr(daily)),
        ("today", today),
        ("window", volume(vec![("days", n(days))])),
        ("partial", b(false)),
        ("inFlight", NULL),
        ("overheadMs", NULL),
        ("endpoints", arr()),
        ("callers", arr()),
        ("rejected", rejected()),
        ("mcp", arr()),
        ("mcpServers", arr()),
        (
            "neighbours",
            J::Arr(vec![o(vec![
                ("container", s("searxng")),
                ("label", s("SearXNG")),
                ("role", s("the web search the gateway offers")),
                ("note", s("Registered as the `searxng` search tool, so a model asking to search the web is asking this. It answers on the shared websearch bridge and never talks to a caller directly.")),
                ("repo", s("searxng/searxng")),
                ("version", NULL),
                ("gap", NULL),
                ("build", super::network::empty_commits()),
            ])]),
        ),
    ]
}

/// `gatewayRoutes(ctx)`.
fn routes() -> J {
    if configured() {
        o(vec![
            ("configured", b(true)),
            ("routes", arr()),
            ("error", s(UNANSWERED)),
        ])
    } else {
        o(vec![
            ("configured", b(false)),
            ("routes", arr()),
            ("error", NULL),
        ])
    }
}

/// `listNodes(ctx)` as `{ id: name }`, `{}` when it fails: the decided
/// machines of `machine.list`, in the order they joined.
async fn machine_names(f: &Facts) -> J {
    let Ok(list) = answer(f, super::super::nodes::machine_list_entry).await else {
        return J::Obj(vec![]);
    };
    let machines = field(&list, "machines").unwrap_or(&list);
    let mut out: Vec<(Vec<u16>, J)> = Vec::new();
    for m in items(Some(machines)) {
        let Some(node) = field(m, "node").filter(|v| !matches!(v, J::Null)) else {
            continue;
        };
        let (Some(J::Str(id)), Some(name)) = (field(node, "id"), field(node, "name")) else {
            continue;
        };
        match out.iter_mut().find(|(k, _)| k == id) {
            Some((_, held)) => *held = name.clone(),
            None => out.push((id.clone(), name.clone())),
        }
    }
    J::Obj(out)
}

/// `loadGateway`.
async fn gateway(f: &Facts) -> Load {
    let url = f.base("litellm").await;
    let mut fields = litellm(f, url);
    fields.push(("routing", routes()));
    fields.push(("machineNames", machine_names(f).await));
    Ok(o(fields))
}

/// `loadConsumers`.
async fn consumers(f: &Facts) -> Load {
    let apps = tokio::task::spawn_blocking(super::super::deploy::reads::registered_apps)
        .await
        .map_err(|_| OpError::Failed)?
        .unwrap_or_default();
    Ok(o(vec![
        (
            "apps",
            J::Arr(
                apps.iter()
                    .filter(|a| a.1)
                    .map(|a| o(vec![("name", s(&a.0))]))
                    .collect(),
            ),
        ),
        (
            "agents",
            if f.on("hermes-agent") {
                J::Arr(vec![o(vec![
                    ("name", s("Hermes Agent")),
                    ("tab", s("hermes-agent")),
                    ("credential", s("virtual key hermes-agent")),
                ])])
            } else {
                arr()
            },
        ),
    ]))
}

const ID: &str = "hermes-agent";

/// `declaredSsoClients().clients.find(c => c.id === ID)`.
async fn sso_client(f: &Facts) -> J {
    let valid = |v: Option<&Value>| {
        let Some(o) = v.and_then(Value::as_object) else {
            return false;
        };
        match o.get("clients") {
            None => true,
            Some(c) => c.as_array().is_some_and(|c| {
                c.iter().all(|x| {
                    x.get("id").is_some_and(Value::is_string)
                        && x.get("displayName").is_some_and(Value::is_string)
                })
            }),
        }
    };
    let Some(data) = f.export_ordered("sso.json", &[1.0], valid).await else {
        return NULL;
    };
    items(field(&data, "clients"))
        .iter()
        .find(|c| text(field(c, "id")).as_deref() == Some(ID))
        .map_or(NULL, |c| {
            o(vec![
                ("id", field(c, "id").cloned().unwrap_or(NULL)),
                (
                    "displayName",
                    field(c, "displayName").cloned().unwrap_or(NULL),
                ),
            ])
        })
}

/// `imagePins()[ID]` as the tab shows it.
fn pin() -> Result<J, OpError> {
    let pins = reports::parse(&deploy::container_pins()).ok_or(OpError::Failed)?;
    for entry in items(Some(&pins)) {
        let parts = items(Some(entry));
        if let [id, pin, _] = parts {
            if text(Some(id)).as_deref() == Some(ID) {
                let get = |k: &str| field(pin, k).cloned().unwrap_or(NULL);
                return Ok(o(vec![
                    ("image", get("image")),
                    ("tag", get("tag")),
                    ("digest", get("digest")),
                    ("updatable", get("updatable")),
                ]));
            }
        }
    }
    Ok(NULL)
}

/// `loadHermesAgent`.
async fn hermes(f: &Facts) -> Load {
    let running = f.image_version(ID);
    let version = field(&running, "version").cloned().unwrap_or(NULL);
    let url = if f.web_app_host(ID).await.is_some() {
        s(&f.base(ID).await)
    } else {
        NULL
    };
    let registry = f.monitored_jobs().await;
    let facts = f.host_facts().await;
    let runs = items(field(&facts, "jobs")).to_vec();
    let strip = |v: &str, suffix: &str| v.strip_suffix(suffix).unwrap_or(v).to_owned();
    let mut by_unit: Vec<(String, usize)> = Vec::new();
    let mut put = |k: String, i: usize| match by_unit.iter_mut().find(|(u, _)| *u == k) {
        Some(slot) => slot.1 = i,
        None => by_unit.push((k, i)),
    };
    for (i, r) in runs.iter().enumerate() {
        if let Some(timer) = text(field(r, "timer")) {
            put(strip(&timer, ".timer"), i);
        }
        if let Some(service) = text(field(r, "service")) {
            put(strip(&service, ".service"), i);
        }
    }
    let now = super::pages::now_ms() as f64 / 1000.0;
    let jobs: Vec<J> = registry
        .iter()
        .filter(|(unit, _, _)| unit.starts_with(ID))
        .map(|(unit, email, slug)| {
            let run = by_unit
                .iter()
                .find(|(u, _)| u == unit)
                .map(|(_, i)| &runs[*i]);
            let last = run.and_then(|r| num(field(r, "lastAt")));
            let ran = |key: &str| match (run, last) {
                (Some(r), Some(_)) => field(r, key).cloned().unwrap_or(NULL),
                _ => NULL,
            };
            let next = run.and_then(|r| num(field(r, "nextAt")));
            o(vec![
                ("unit", s(unit)),
                ("email", b(*email)),
                ("slug", slug.as_deref().map_or(NULL, s)),
                ("lastRunAgo", last.map_or(NULL, |l| n(now - l))),
                ("result", ran("result")),
                ("exitStatus", ran("exitStatus")),
                ("nextIn", next.map_or(NULL, |x| n(x - now))),
            ])
        })
        .collect();
    Ok(o(vec![
        ("metricsState", s("pending")),
        ("callerKeys", arr()),
        ("url", url),
        ("version", version.clone()),
        ("running", running),
        ("gap", pending_gap(version)),
        ("freshness", f.freshness(ID)),
        ("pin", pin()?),
        ("containerUp", NULL),
        ("healthy", NULL),
        ("resources", super::communications::no_resources()),
        (
            "gateway",
            o(vec![
                ("configured", b(configured())),
                ("days", n(0.0)),
                ("caller", NULL),
                ("key", NULL),
            ]),
        ),
        ("sso", sso_client(f).await),
        ("jobs", J::Arr(jobs)),
    ]))
}

#[cfg(test)]
pub(super) fn tests_litellm(f: &Facts, url: String) -> Vec<(&'static str, J)> {
    litellm(f, url)
}
#[cfg(test)]
pub(super) fn tests_routes() -> J {
    routes()
}
