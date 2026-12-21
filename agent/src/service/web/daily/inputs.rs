//! A tab's inputs beyond its one route input and one log input (`routes.rs`):
//! any number per tab, each its own id in `site/dispatch.json`.
//!
//! At `rust` the controller names the input in `x-controller-inputs` beside
//! the challenge; the app leaves the input's fields at the value its own
//! read gives when that read fails (a version `null`, an empty gap), and the
//! controller fills them. A failed fill leaves that value, so the tab reads
//! as it would had the app's read failed. At `both` the app computes the
//! input and `compare.rs` fills a copy of its reply to compare the fields.
//!
//! Each input's source is fixed here: `DAEDALUS_<TAG>_SOCKET` (or
//! `_COMPARE_SOCKET`) names the metrics reader's socket, or `disabled`; a
//! feed the input asks is the feed reader's own socket.
use super::*;
use daedalus_queries::{buildinfo::Build, labels::Series};
use std::{future::Future, pin::Pin};
mod actions;
mod cloudflare;
pub(super) use cloudflare::sample::with_snapshot;
mod exits;
mod host;
mod intercept;
pub(super) mod modules;
pub(super) mod releases;
use super::compare::Verdict;
mod routes;
pub(in crate::service::web) mod services;
mod signin;
mod vendors;

pub(super) const HEADER: &str = "x-controller-inputs";

type Fill =
    for<'a> fn(&'a mut Value, &'a Path) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;

pub(super) struct Spec {
    pub(super) id: &'static str,
    pub(super) module: &'static str,
    pub(super) tab: &'static str,
    /// `DAEDALUS_<tag>_SOCKET`, as `fleet.daedalus.metricInputs` names it.
    pub(super) tag: &'static str,
    /// The fields of `data` the input owns, as JSON pointers (`/version`,
    /// `/minecraft/latestVersion`): all it fills, all it compares.
    fields: &'static [&'static str],
    /// What it reads through, as `controller-core/catalog/input-sources.json`
    /// says (the evaluation gives it that socket): `metrics`, `feed`,
    /// `metrics+feed` (the metrics socket, and `DAEDALUS_FEED_SOCKET`),
    /// `local` (a file the controller reads itself), `host` (the host
    /// reader, `inputs/host.rs`) or `services` (the services reader,
    /// `inputs/services.rs`; `services+feed` with `DAEDALUS_FEED_SOCKET`;
    /// `metrics+services`, the metrics socket and `DAEDALUS_SERVICES_SOCKET`)
    /// or `cloudflare` (the sealed Cloudflare reader, `inputs/cloudflare.rs`;
    /// `cloudflare+feed` with `DAEDALUS_FEED_SOCKET`).
    source: &'static str,
    /// Fields that are ages at the moment read (they move between the app's
    /// read and the controller's): at `both`, a number within this many
    /// units of the app's is the same. Two RFC 3339 instants under a move
    /// (a list's `checkedAt`, each side's own cache fill) are the same within
    /// this many seconds.
    moves: &'static [(&'static str, f64)],
    fill: Fill,
}
pub(super) const SPECS: &[Spec] = &[
    // The Actions tabs, read by the feed reader with the host's read-only
    // Actions grant (`inputs/actions.rs`).
    Spec {
        id: "actions.runs.github",
        module: "actions",
        tab: "runs",
        tag: "ACTIONS_RUNS",
        fields: actions::RUNS,
        source: "feed",
        // A live run's age is the reader's clock against the app's.
        moves: &[("/running", 60.0), ("/recent", 60.0)],
        fill: |data, path| Box::pin(actions::runs(data, path)),
    },
    Spec {
        id: "actions.workflows.github",
        module: "actions",
        tab: "workflows",
        tag: "ACTIONS_WORKFLOWS",
        fields: actions::WORKFLOWS,
        source: "feed",
        moves: &[],
        fill: |data, path| Box::pin(actions::workflows(data, path)),
    },
    Spec {
        id: "actions.minutes.github",
        module: "actions",
        tab: "minutes",
        tag: "ACTIONS_MINUTES",
        fields: actions::MINUTES,
        source: "feed",
        moves: &[],
        fill: |data, path| Box::pin(actions::minutes(data, path)),
    },
    Spec {
        id: "gaming.minecraft.feeds",
        module: "gaming",
        tab: "minecraft",
        tag: "MINECRAFT_FEEDS",
        fields: &["/minecraft/latestVersion", "/builds", "/update"],
        source: "feed",
        moves: &[],
        fill: |data, path| Box::pin(vendors::minecraft(data, path)),
    },
    Spec {
        id: "gaming.factorio.feeds",
        module: "gaming",
        tab: "factorio",
        tag: "FACTORIO_FEEDS",
        fields: &[
            "/factorio/stable",
            "/factorio/behind",
            "/options",
            "/news",
            "/changelog",
        ],
        source: "feed",
        moves: &[],
        fill: |data, path| Box::pin(vendors::factorio(data, path)),
    },
    Spec {
        id: "network.dns.registration",
        module: "network",
        tab: "dns",
        tag: "DNS_REGISTRATION",
        fields: &[
            "/zone/registration/registrar",
            "/zone/registration/registrarUrl",
            "/zone/registration/expiresIn",
            "/zone/registration/expiresOn",
            "/zone/registration/registeredAgo",
            "/zone/registration/changedAgo",
            "/zone/registration/status",
            "/zone/registration/signed",
            "/zone/registration/nameservers",
            "/zone/registration/note",
        ],
        source: "feed",
        // Ages in seconds, read a moment apart.
        moves: &[
            ("/zone/registration/expiresIn", 60.0),
            ("/zone/registration/registeredAgo", 60.0),
            ("/zone/registration/changedAgo", 60.0),
        ],
        fill: |data, path| Box::pin(vendors::registration(data, path)),
    },
    Spec {
        id: "monitoring.alerts.mcp",
        module: "monitoring",
        tab: "alerts",
        tag: "GRAFANA_MCP",
        fields: &["/mcp"],
        source: "feed",
        moves: &[],
        fill: |data, path| Box::pin(mcp(data, path, "mcp-grafana")),
    },
    Spec {
        id: "monitoring.jobs.version",
        module: "monitoring",
        tab: "jobs",
        tag: "JOBS_VERSION",
        fields: &["/running", "/gap"],
        source: "feed",
        moves: &[],
        fill: |data, path| Box::pin(pinned(data, path, "healthchecks", "")),
    },
    Spec {
        id: "monitoring.probes.version",
        module: "monitoring",
        tab: "probes",
        tag: "PROBES_VERSION",
        fields: &["/running", "/gap"],
        source: "feed",
        moves: &[],
        fill: |data, path| Box::pin(pinned(data, path, "gatus", "")),
    },
    Spec {
        id: "monitoring.logs.alloy",
        module: "monitoring",
        tab: "logs",
        tag: "ALLOY_VERSION",
        fields: &["/alloy"],
        source: "feed",
        moves: &[],
        fill: |data, path| Box::pin(pinned(data, path, "alloy", "/alloy")),
    },
    Spec {
        id: "monitoring.logs.build.loki",
        module: "monitoring",
        tab: "logs",
        tag: "LOKI_VERSION",
        fields: &["/loki"],
        source: "metrics+feed",
        moves: &[],
        fill: |data, path| Box::pin(built(data, path, Build::Loki, "/loki")),
    },
    Spec {
        id: "monitoring.metrics.version",
        module: "monitoring",
        tab: "metrics",
        tag: "PROMETHEUS_VERSION",
        fields: &["/version", "/gap"],
        source: "metrics+feed",
        moves: &[],
        fill: |data, path| Box::pin(built(data, path, Build::Prometheus, "")),
    },
    Spec {
        id: "network.general.routers",
        module: "network",
        tab: "general",
        tag: "GENERAL_ROUTERS",
        fields: &["/proxy/routers"],
        source: "metrics",
        moves: &[],
        fill: |data, path| Box::pin(routers(data, path)),
    },
    Spec {
        id: "network.dns.upstreams",
        module: "network",
        tab: "dns",
        tag: "PIHOLE_UPSTREAMS",
        fields: &[
            "/resolver/answered",
            "/resolver/queries/total",
            "/resolver/upstreams",
        ],
        source: "host",
        moves: &[
            ("/resolver/answered", 500.0),
            ("/resolver/queries/total", 500.0),
            ("/resolver/upstreams", 500.0),
        ],
        fill: |data, path| Box::pin(host::upstreams(data, path)),
    },
    Spec {
        id: "network.dns.summary",
        module: "network",
        tab: "dns",
        tag: "PIHOLE_SUMMARY",
        fields: &["/resolver/queries/blockedPct", "/resolver/lists/gravity"],
        source: "host",
        moves: &[("/resolver/queries/blockedPct", 1.0)],
        fill: |data, path| Box::pin(host::summary(data, path)),
    },
    Spec {
        id: "network.dns.ftl",
        module: "network",
        tab: "dns",
        tag: "PIHOLE_FTL",
        fields: &[
            "/resolver/queries/perSecond",
            "/resolver/clients",
            "/resolver/lists/allowed",
            "/resolver/lists/denied",
        ],
        source: "host",
        moves: &[
            ("/resolver/queries/perSecond", 5.0),
            ("/resolver/clients", 5.0),
        ],
        fill: |data, path| Box::pin(host::ftl(data, path)),
    },
    Spec {
        id: "network.dns.cache",
        module: "network",
        tab: "dns",
        tag: "PIHOLE_CACHE",
        fields: &["/resolver/cache"],
        source: "host",
        moves: &[("/resolver/cache", 500.0)],
        fill: |data, path| Box::pin(host::cache(data, path)),
    },
    Spec {
        id: "network.dns.types",
        module: "network",
        tab: "dns",
        tag: "PIHOLE_TYPES",
        fields: &["/resolver/types"],
        source: "host",
        moves: &[("/resolver/types", 500.0)],
        fill: |data, path| Box::pin(host::types(data, path)),
    },
    Spec {
        id: "network.dns.history",
        module: "network",
        tab: "dns",
        tag: "PIHOLE_HISTORY",
        fields: &["/resolver/history"],
        source: "host",
        moves: &[("/resolver/history", 500.0)],
        fill: |data, path| Box::pin(host::history(data, path)),
    },
    Spec {
        id: "network.dns.store",
        module: "network",
        tab: "dns",
        tag: "PIHOLE_STORE",
        fields: &["/resolver/store"],
        source: "host",
        moves: &[("/resolver/store", 1048576.0)],
        fill: |data, path| Box::pin(host::store(data, path)),
    },
    Spec {
        id: "network.dns.blocking",
        module: "network",
        tab: "dns",
        tag: "PIHOLE_BLOCKING",
        fields: &["/resolver/blocking"],
        source: "host",
        moves: &[("/resolver/blocking", 60.0)],
        fill: |data, path| Box::pin(host::blocking(data, path)),
    },
    Spec {
        id: "network.general.domains",
        module: "network",
        tab: "general",
        tag: "PIHOLE_DOMAINS",
        fields: &["/dns/queries", "/dns/topDomains"],
        source: "host",
        moves: &[("/dns/queries", 500.0), ("/dns/topDomains", 500.0)],
        fill: |data, path| Box::pin(host::domains(data, path)),
    },
    Spec {
        id: "network.general.clients",
        module: "network",
        tab: "general",
        tag: "PIHOLE_CLIENTS",
        fields: &["/dns/fromBox"],
        source: "host",
        moves: &[("/dns/fromBox", 500.0)],
        fill: |data, path| Box::pin(host::clients(data, path)),
    },
    Spec {
        id: "network.general.router",
        module: "network",
        tab: "general",
        tag: "ROUTER_STAMP",
        fields: &[
            "/router/model",
            "/router/hardware",
            "/router/firmware",
            "/router/built",
        ],
        source: "host",
        moves: &[],
        fill: |data, path| Box::pin(host::router(data, path)),
    },
    Spec {
        id: "network.dhcp.counters",
        module: "network",
        tab: "dhcp",
        tag: "DHCP_COUNTERS",
        fields: &["/dhcp/counters"],
        source: "host",
        moves: &[("/dhcp/counters", 50.0)],
        fill: |data, path| Box::pin(host::counters(data, path)),
    },
    Spec {
        id: "network.dhcp.devices",
        module: "network",
        tab: "dhcp",
        tag: "DHCP_DEVICES",
        fields: &["/devices"],
        source: "host",
        moves: &[("/devices", 500.0)],
        fill: |data, path| Box::pin(host::devices(data, path)),
    },
    Spec {
        id: "network.proxy.routes",
        module: "network",
        tab: "proxy",
        tag: "PROXY_ROUTES",
        fields: &["/routes", "/routerNames"],
        source: "metrics+services",
        moves: &[],
        fill: |data, path| Box::pin(routes::routes(data, path)),
    },
    Spec {
        id: "communications.relay.grafana",
        module: "communications",
        tab: "relay",
        tag: "RELAY_GRAFANA",
        fields: &["/own/grafana"],
        source: "services",
        moves: &[],
        fill: |data, path| Box::pin(services::mailers(data, path)),
    },
    Spec {
        id: "network.intercept.state",
        module: "network",
        tab: "intercept",
        tag: "INTERCEPT_STATE",
        fields: &[
            "/reachable",
            "/startedAt",
            "/rules",
            "/tenants",
            "/hosts",
            "/ca",
            "/caExpires",
            "/recent",
        ],
        source: "services",
        moves: &[("/rules", 60.0), ("/tenants", 60.0), ("/hosts", 60.0)],
        fill: |data, path| Box::pin(intercept::intercept(data, path)),
    },
    Spec {
        id: "network.outbound.exits",
        module: "network",
        tab: "outbound",
        tag: "OUTBOUND_EXITS",
        fields: &["/tunnels"],
        source: "services",
        moves: &[],
        fill: |data, path| Box::pin(exits::exits(data, path)),
    },
    Spec {
        id: "media.downloaders.vpn",
        module: "media",
        tab: "downloaders",
        tag: "DOWNLOADS_VPN",
        fields: &["/vpn/country", "/vpn/port"],
        source: "services",
        moves: &[],
        fill: |data, path| Box::pin(exits::downloads(data, path)),
    },
    Spec {
        id: "home.signin.idp",
        module: "home",
        tab: "signin",
        tag: "SIGNIN_IDP",
        fields: &[
            "/clients",
            "/users",
            "/groups",
            "/devices",
            "/daily",
            "/window",
            "/signups",
            "/truncated",
            "/nix",
        ],
        source: "services",
        moves: &[],
        fill: |data, path| Box::pin(signin::idp(data, path)),
    },
    Spec {
        id: "monitoring.jobs.checks",
        module: "monitoring",
        tab: "jobs",
        tag: "HEALTHCHECKS_CHECKS",
        fields: &["/summary", "/checks", "/orphaned", "/jobs"],
        source: "services",
        moves: &[("/checks", 60.0), ("/jobs", 60.0)],
        fill: |data, path| Box::pin(services::jobs(data, path)),
    },
    Spec {
        id: "monitoring.alerts.grafana",
        module: "monitoring",
        tab: "alerts",
        tag: "GRAFANA_ALERTS",
        fields: &[
            "/rules",
            "/firing",
            "/pending",
            "/active",
            "/byFolder",
            "/grafana",
            "/delivery/contactPoints",
            "/gap",
        ],
        source: "services+feed",
        moves: &[],
        fill: |data, path| Box::pin(services::alerts(data, path)),
    },
    Spec {
        id: "network.wireguard.resolved",
        module: "network",
        tab: "wireguard",
        tag: "DDNS_RESOLVED",
        fields: &["/ddns/resolved", "/ddns/ttl"],
        source: "feed",
        // A cached answer's TTL counts down between the two reads.
        moves: &[("/ddns/ttl", 300.0)],
        fill: |data, path| Box::pin(resolved(data, path)),
    },
    Spec {
        id: "network.dns.served",
        module: "network",
        tab: "dns",
        tag: "DNS_SERVED",
        fields: &["/lan", "/zone/drift/lanWithoutRoute"],
        source: "metrics",
        moves: &[],
        fill: |data, path| Box::pin(served(data, path)),
    },
    // Cloudflare's own view, through the sealed `daedalus-cloudflare`
    // reader (`inputs/cloudflare.rs`), one id a read. The records fill
    // after the served names: both write `/lan` (`served`, `public`).
    Spec {
        id: "network.dns.records",
        module: "network",
        tab: "dns",
        tag: "DNS_RECORDS",
        fields: &[
            "/zone/cf/records",
            "/zone/names",
            "/zone/elsewhere",
            "/zone/leftovers",
            "/zone/mail",
            "/zone/unclassified",
            "/zone/tally",
            "/zone/changed",
            "/zone/lanOnly",
            "/zone/drift/tunnelWithoutApp",
            "/zone/note",
            "/lan",
        ],
        source: "cloudflare",
        // Each record's age, in seconds, read a moment apart.
        moves: &[
            ("/zone/names", 60.0),
            ("/zone/elsewhere", 60.0),
            ("/zone/leftovers", 60.0),
            ("/zone/mail", 60.0),
            ("/zone/unclassified", 60.0),
            ("/zone/changed", 60.0),
        ],
        fill: |data, path| Box::pin(cloudflare::records(data, path)),
    },
    Spec {
        id: "network.dns.zone",
        module: "network",
        tab: "dns",
        tag: "DNS_ZONE",
        fields: &["/zone/cf/status", "/zone/cf/plan", "/zone/cf/createdAgo"],
        source: "cloudflare",
        moves: &[("/zone/cf/createdAgo", 60.0)],
        fill: |data, path| Box::pin(cloudflare::zone(data, path)),
    },
    Spec {
        id: "network.dns.dnssec",
        module: "network",
        tab: "dns",
        tag: "DNS_DNSSEC",
        fields: &["/zone/cf/dnssec"],
        source: "cloudflare",
        moves: &[],
        fill: |data, path| Box::pin(cloudflare::dnssec(data, path)),
    },
    Spec {
        id: "network.general.wan",
        module: "network",
        tab: "general",
        tag: "GENERAL_WAN",
        fields: &["/router/wan", "/router/wanError"],
        source: "cloudflare",
        moves: &[],
        fill: |data, path| Box::pin(cloudflare::wan(data, path)),
    },
    Spec {
        id: "network.wireguard.tunnel",
        module: "network",
        tab: "wireguard",
        tag: "INBOUND_TUNNEL",
        fields: &[
            "/tunnel/version",
            "/tunnel/gap",
            "/tunnel/status",
            "/tunnel/connections",
            "/tunnel/originIp",
            "/tunnel/edges",
            "/tunnel/heldForSeconds",
            "/tunnel/cfError",
            "/ddns/actual",
        ],
        source: "cloudflare+feed",
        moves: &[("/tunnel/heldForSeconds", 60.0)],
        fill: |data, path| Box::pin(cloudflare::tunnel(data, path)),
    },
    Spec {
        id: "network.wireguard.ingress",
        module: "network",
        tab: "wireguard",
        tag: "INBOUND_INGRESS",
        fields: &["/tunnel/published"],
        source: "cloudflare",
        moves: &[],
        fill: |data, path| Box::pin(cloudflare::ingress(data, path)),
    },
    Spec {
        id: "network.proxy.traefik",
        module: "network",
        tab: "proxy",
        tag: "TRAEFIK",
        fields: &["/version", "/codename", "/gap", "/upSeconds", "/counts"],
        source: "metrics+feed",
        moves: &[("/upSeconds", 60.0)],
        fill: |data, path| Box::pin(traefik(data, path)),
    },
    Spec {
        id: "database.postgres.mcp",
        module: "database",
        tab: "postgres",
        tag: "POSTGRES_MCP",
        fields: &["/mcp"],
        source: "feed",
        moves: &[],
        fill: |data, path| Box::pin(mcp(data, path, "mcp-app-db")),
    },
    Spec {
        id: "database.garage.console",
        module: "database",
        tab: "garage",
        tag: "GARAGE_CONSOLE",
        fields: &["/console"],
        source: "feed",
        moves: &[],
        fill: |data, path| Box::pin(garage_console(data, path)),
    },
    Spec {
        id: "database.postgres.version",
        module: "database",
        tab: "postgres",
        tag: "POSTGRES_VERSION",
        fields: &["/version", "/gap"],
        source: "metrics+feed",
        moves: &[],
        fill: |data, path| Box::pin(postgres_version(data, path)),
    },
    Spec {
        id: "database.garage.version",
        module: "database",
        tab: "garage",
        tag: "GARAGE_VERSION",
        fields: &["/version", "/gap"],
        source: "metrics+feed",
        moves: &[],
        fill: |data, path| Box::pin(garage_version(data, path)),
    },
    // System › Registry's versions (6.1.4): zot's from `zot_info`, Verdaccio's
    // its pin (`imageVersion`), each with its release gap.
    Spec {
        id: "registry.images.version",
        module: "registry",
        tab: "images",
        tag: "REGISTRY_VERSION",
        fields: &["/version", "/gap"],
        source: "metrics+feed",
        moves: &[],
        fill: |data, path| Box::pin(zot_version(data, path)),
    },
    Spec {
        id: "registry.packages.version",
        module: "registry",
        tab: "packages",
        tag: "VERDACCIO_VERSION",
        fields: &["/running", "/gap"],
        source: "feed",
        moves: &[],
        fill: |data, path| Box::pin(pinned(data, path, "verdaccio", "")),
    },
];

#[derive(Clone)]
pub(super) struct Enabled(pub(super) &'static Spec, PathBuf);

/// The inputs at `rust`: their socket is set.
pub(super) fn configured(socket: impl Fn(&str) -> Option<PathBuf>) -> Vec<Enabled> {
    SPECS
        .iter()
        .chain(modules::SPECS)
        .chain(releases::SPECS)
        .filter_map(|spec| Some(Enabled(spec, socket(spec.tag)?)))
        .collect()
}

/// The `rust` inputs of the tab `input` names (exactly `{module, tab}`).
pub(super) fn select(all: &[Enabled], input: &Value) -> Vec<Enabled> {
    let Some(object) = input.as_object().filter(|o| o.len() == 2) else {
        return vec![];
    };
    let (Some(module), Some(tab)) = (
        object.get("module").and_then(Value::as_str),
        object.get("tab").and_then(Value::as_str),
    ) else {
        return vec![];
    };
    all.iter()
        .filter(|Enabled(spec, _)| spec.module == module && spec.tab == tab)
        .cloned()
        .collect()
}

pub(super) fn header(selected: &[Enabled]) -> String {
    selected
        .iter()
        .map(|Enabled(spec, _)| spec.id)
        .collect::<Vec<_>>()
        .join(",")
}

/// The inputs that fill before the tab's route kinds: they give the rows a
/// route kind joins on (the proxy's routing table and its router names,
/// which the summary's request counts are joined to; the intercept tenants,
/// which their liveness is joined to; the gateway ledger's callers and the
/// Hermes Agent's row, which their latencies are joined to; the Minecraft
/// roster's profiles, whose `renamed` the log history finds a last join by;
/// the downloaders' tunnel, whose exit the metrics fill takes off with the
/// liveness join key).
const BEFORE_ROUTES: &[&str] = &[
    "network.proxy.routes",
    "network.intercept.state",
    "ai.gateway.ledger",
    "ai.hermes-agent.gateway",
    "gaming.minecraft.profiles",
    "media.downloaders.vpn",
];

/// `selected`, as (the inputs that fill before the route kinds, the rest).
pub(super) fn before_routes(selected: Vec<Enabled>) -> (Vec<Enabled>, Vec<Enabled>) {
    selected
        .into_iter()
        .partition(|Enabled(spec, _)| BEFORE_ROUTES.contains(&spec.id))
}

/// The direct operations whose reply is one tab (System › Registry's two):
/// the operation, its module and its tab. Their reply carries no `kind` and
/// no `tab`; it is the tab's data itself.
const DIRECT: &[(&str, &str, &str)] = &[
    ("registry.images_tab", "registry", "images"),
    ("registry.packages_tab", "registry", "packages"),
];

/// The tab a direct operation's reply is, when it is one and asked with no
/// argument.
pub(in crate::service::web) fn direct_tab(
    id: &str,
    input: &Value,
) -> Option<(&'static str, &'static str)> {
    input.is_null().then_some(())?;
    DIRECT
        .iter()
        .find(|(op, _, _)| *op == id)
        .map(|&(_, module, tab)| (module, tab))
}

/// Whether `module`/`tab` is a direct operation's reply (`DIRECT`).
pub(in crate::service::web) fn is_direct(module: &str, tab: &str) -> bool {
    DIRECT.iter().any(|&(_, m, t)| m == module && t == tab)
}

/// Fill every selected input. One that fails keeps the app's value and is
/// logged by id; the tab is still answered.
pub(super) async fn fill(data: &mut Value, selected: Vec<Enabled>) -> Result<()> {
    for Enabled(spec, _) in &selected {
        ensure!(data["tab"] == spec.tab, "unrelated tab response");
    }
    fill_direct(data, selected).await
}

/// `fill` of a direct operation's reply, which names no tab (`DIRECT`).
pub(super) async fn fill_direct(data: &mut Value, selected: Vec<Enabled>) -> Result<()> {
    with_snapshot(fill_selected(data, selected)).await
}

async fn fill_selected(data: &mut Value, selected: Vec<Enabled>) -> Result<()> {
    let mut selected = selected.into_iter().peekable();
    while let Some(Enabled(spec, path)) = selected.next() {
        if path == Path::new("disabled") {
            continue;
        }
        // loadAsked logs in once for both General inputs. Only pair the
        // adjacent declared reads when both selected the same active socket.
        let pair = spec.id == "network.general.domains"
            && selected.peek().is_some_and(|Enabled(next, peer)| {
                next.id == "network.general.clients" && peer == &path
            });
        let extra = if pair {
            selected
                .next()
                .map(|Enabled(s, _)| s.fields)
                .unwrap_or_default()
        } else {
            &[]
        };
        let mut copy = data.clone();
        let filled = async {
            if pair {
                host::lookups(&mut copy, &path).await
            } else {
                (spec.fill)(&mut copy, &path).await
            }
        };
        match timeout(Duration::from_secs(5), filled).await {
            Ok(Ok(())) => {
                for field in spec.fields.iter().chain(extra) {
                    let value = copy.pointer_mut(field).map(Value::take);
                    put(data, field, value.unwrap_or(Value::Null));
                }
            }
            Ok(Err(error)) => tracing::warn!(
                input = spec.id,
                source = spec.source,
                error = format!("{error:#}"),
                "tab input unavailable"
            ),
            Err(_) => tracing::warn!(
                input = spec.id,
                source = spec.source,
                error = "no answer in 5 s",
                "tab input unavailable"
            ),
        }
    }
    Ok(())
}

/// `both`: fill a copy of the app's tab with the controller's read and
/// compare the input's fields. A mismatch carries where they part.
pub(super) async fn compare(id: &str, node: &Value, path: PathBuf) -> Verdict {
    let Some(spec) = SPECS
        .iter()
        .chain(modules::SPECS)
        .chain(releases::SPECS)
        .find(|s| s.id == id)
    else {
        return "rust-failed".into();
    };
    let mut copy = node.clone();
    // Inside the comparison's own 10 s, so a read that hangs is logged as
    // one rather than ending as a bare verdict.
    let filled = timeout(Duration::from_secs(9), (spec.fill)(&mut copy, &path))
        .await
        .unwrap_or_else(|_| Err(anyhow::anyhow!("no answer in 9 s")));
    match filled {
        Ok(()) => {
            let mut at = Vec::new();
            if outside_indexed_fields_changed(node, &copy, spec.fields) {
                at.push("outside-declared-fields".to_owned());
            }
            for f in spec.fields {
                differs(copy.pointer(f), node.pointer(f), f, spec.moves, &mut at);
            }
            if at.is_empty() {
                return "match".into();
            }
            // Where the input differs: JSON pointers, never a value.
            let more = at.len().saturating_sub(AT_MOST);
            at.truncate(AT_MOST);
            if more > 0 {
                at.push(format!("+{more} more"));
            }
            Verdict {
                word: "mismatch",
                at: Some(at.join(",")),
            }
        }
        // The error chain names the read and how it failed (the socket, the
        // peer, the reply), never a value: no secret reaches it.
        Err(error) => {
            tracing::warn!(
                input = id,
                source = spec.source,
                error = format!("{error:#}"),
                "comparison read failed"
            );
            "rust-failed".into()
        }
    }
}

async fn labels(path: &Path, series: Series) -> Result<Vec<serde_json::Map<String, Value>>> {
    let body = read_fixed(
        path.to_owned(),
        series.frame(),
        daedalus_queries::labels::REPLY,
    )
    .await?;
    Series::reply(&body).context("invalid label reply")
}

/// The feed reader's answer, or an error when there is none.
async fn feed(request: &daedalus_queries::release::wire::Request) -> Result<Value> {
    let socket = env::var_os("DAEDALUS_FEED_SOCKET").context("no feed reader")?;
    super::super::feeds::ask(Path::new(&socket), request)
        .await
        .context("feed unavailable")
}

/// `pgVersion` and `postgresGap(version)` (`database/data/postgres.ts`).
async fn postgres_version(data: &mut Value, path: &Path) -> Result<()> {
    let rows = labels(path, Series::PgStatic).await?;
    let version = pg_version(&rows);
    let gap = feed(&daedalus_queries::release::wire::Request::Vendor(
        daedalus_queries::release::wire::VendorQuery::Postgres {
            reported: version.clone(),
        },
    ))
    .await?;
    data["version"] = json!(version);
    data["gap"] = without_partial(gap);
    Ok(())
}

/// `garage_build_info`'s version, then `versionGap` of the `garage` binding
/// (`database/data/garage.ts`).
async fn garage_version(data: &mut Value, path: &Path) -> Result<()> {
    let rows = labels(path, Series::GarageBuild).await?;
    let version = garage_label(&rows);
    let gap = feed(&daedalus_queries::release::wire::Request::Gap(
        daedalus_queries::release::wire::GapQuery {
            binding: "garage".into(),
            running: version.clone(),
        },
    ))
    .await?;
    data["version"] = json!(version);
    data["gap"] = without_partial(gap);
    Ok(())
}

/// `zot_info`'s `commit` label up to its first `-`, then `versionGap` of the
/// `zot` binding (`loadImages`).
async fn zot_version(data: &mut Value, path: &Path) -> Result<()> {
    let rows = labels(path, Series::ZotInfo).await?;
    let version = zot_label(&rows);
    let gap = feed(&daedalus_queries::release::wire::Request::Gap(
        daedalus_queries::release::wire::GapQuery {
            binding: "zot".into(),
            running: version.clone(),
        },
    ))
    .await?;
    data["version"] = json!(version);
    data["gap"] = without_partial(gap);
    Ok(())
}

/// `info[0]?.metric.commit?.split('-')[0] ?? null`.
fn zot_label(rows: &[serde_json::Map<String, Value>]) -> Option<String> {
    let c = rows.first()?.get("commit")?.as_str()?;
    Some(c.split('-').next().unwrap_or(c).to_owned())
}

/// `info[0]?.metric.version?.replace(/^v/, '') ?? null`.
fn garage_label(rows: &[serde_json::Map<String, Value>]) -> Option<String> {
    let v = rows.first()?.get("version")?.as_str()?;
    Some(v.strip_prefix('v').unwrap_or(v).to_owned())
}

use super::super::feeds::{self, Images, Labels};

/// The export's image pins (`images.json`), or none, as `imageTagMap` falls
/// back.
async fn images() -> Images {
    match env::var_os("DAEDALUS_CONTROLLER_EXPORT") {
        Some(dir) => {
            feeds::snapshot(
                &Path::new(&dir).join("images.json"),
                Some(&[2.0]),
                feeds::decode_images,
            )
            .await
        }
        None => None,
    }
    .unwrap_or_default()
}

/// The running images' labels, or none.
async fn image_labels() -> std::collections::BTreeMap<String, Labels> {
    match env::var_os("DAEDALUS_CONTROLLER_IMAGE_LABELS") {
        Some(path) => feeds::snapshot(Path::new(&path), None, feeds::decode_labels).await,
        None => None,
    }
    .unwrap_or_default()
}

/// Every input of the tab `module`/`tab` the controller reads, in this
/// table's order, each at its socket (`_SOCKET` at `rust`, else
/// `_COMPARE_SOCKET` at `both`): a whole-tab composer's fills over the base
/// it built (`web/compose.rs`). `data` carries `tab`, as the app's answer
/// does; an input that fails keeps the base's value.
pub(in crate::service::web) async fn fill_tab(
    data: &mut Value,
    module: &str,
    tab: &str,
) -> Result<()> {
    let socket = |tag: &str| {
        env::var_os(format!("DAEDALUS_{tag}_SOCKET"))
            .or_else(|| env::var_os(format!("DAEDALUS_{tag}_COMPARE_SOCKET")))
            .map(PathBuf::from)
    };
    let selected = configured(socket)
        .into_iter()
        .filter(|Enabled(spec, _)| spec.module == module && spec.tab == tab)
        .collect();
    fill(data, selected).await
}

/// `versionGap` of one catalog binding through the feed reader
/// (`DAEDALUS_FEED_SOCKET`), for a composer's own version fields.
pub(in crate::service::web) async fn release_gap(
    binding: &str,
    running: Option<String>,
) -> Result<Value> {
    let socket = env::var_os("DAEDALUS_FEED_SOCKET").context("no feed reader")?;
    gap(Path::new(&socket), binding, running).await
}

/// `versionGap` of one catalog binding through the feed reader at `socket`.
async fn gap(socket: &Path, binding: &str, running: Option<String>) -> Result<Value> {
    feeds::ask::<Value>(
        socket,
        &daedalus_queries::release::wire::Request::Gap(daedalus_queries::release::wire::GapQuery {
            binding: binding.into(),
            running,
        }),
    )
    .await
    .map(without_partial)
    .context("feed unavailable")
}

/// `mcpServer()` (`database/data/postgres.ts`, `monitoring/data/alerts.ts`):
/// a read-only MCP server's pin and its gap, or `null` on a host that runs
/// none. The container's name is its binding in the module's `feeds.json`.
async fn mcp(data: &mut Value, socket: &Path, container: &str) -> Result<()> {
    let images = images().await;
    data["mcp"] = match feeds::as_version(images.tags.get(container).map(String::as_str)) {
        None => Value::Null,
        Some(version) => {
            let gap = gap(socket, container, Some(version.clone())).await?;
            json!({"version": version, "gap": gap})
        }
    };
    Ok(())
}

/// The garage tab's `console` (`database/data/garage.ts`): garage-ui's
/// version (`imageVersion`) and gap. Its `up` is the metrics' (Node's, or the
/// metrics route's); with neither a version nor `up` there is no console.
async fn garage_console(data: &mut Value, socket: &Path) -> Result<()> {
    let (images, labels) = tokio::join!(images(), image_labels());
    let version = feeds::image_version(&images, &labels, "garage-ui").0;
    let gap = gap(socket, "garage-ui", version.clone()).await?;
    console(data, version, gap);
    Ok(())
}

fn console(data: &mut Value, version: Option<String>, gap: Value) {
    let up = data["console"]["up"].clone();
    data["console"] = if up.is_null() && version.is_none() {
        Value::Null
    } else {
        json!({"version": version, "gap": gap, "up": up})
    };
}

/// `imageVersion(container)` whole: `{version, source, revision}`.
fn running(
    images: &Images,
    labels: &std::collections::BTreeMap<String, Labels>,
    container: &str,
) -> Value {
    let (version, revision) = feeds::image_version(images, labels, container);
    let label = labels.get(container);
    let source = if feeds::as_version(images.tags.get(container).map(String::as_str)).is_some() {
        "pin"
    } else if feeds::as_version(label.and_then(|l| l.version.as_deref())).is_some() {
        "label"
    } else if feeds::as_version(label.and_then(|l| l.config_version.as_deref())).is_some() {
        "config"
    } else {
        "unknown"
    };
    json!({"version": version, "source": source, "revision": revision})
}

/// A container's `running` (`imageVersion`) and its release gap, under
/// `at` (`""` for the tab's own `running` and `gap`), as the monitoring
/// tabs carry them (`monitoring/data/{jobs,probes,logs}.ts`). The binding
/// is the container's name in `monitoring/feeds.json`.
async fn pinned(data: &mut Value, socket: &Path, container: &str, at: &str) -> Result<()> {
    let (images, labels) = tokio::join!(images(), image_labels());
    let running = running(&images, &labels, container);
    let version = running["version"].as_str().map(str::to_owned);
    let gap = gap(socket, container, version).await?;
    put(data, &format!("{at}/running"), running);
    put(data, &format!("{at}/gap"), gap);
    Ok(())
}

/// A monitoring server's own version (its `status/buildinfo`, through the
/// metrics reader) and its release gap, under `at`
/// (`monitoring/data/{metrics,logs}.ts`).
async fn built(data: &mut Value, path: &Path, build: Build, at: &str) -> Result<()> {
    let reply = read_fixed(
        path.to_owned(),
        build.frame(),
        daedalus_queries::buildinfo::REPLY,
    )
    .await?;
    let version = serde_json::from_slice::<Value>(&reply)?["version"]
        .as_str()
        .map(str::to_owned);
    let binding = match build {
        Build::Prometheus => "prometheus",
        Build::Loki => "loki",
    };
    let gap = without_partial(
        feed(&daedalus_queries::release::wire::Request::Gap(
            daedalus_queries::release::wire::GapQuery {
                binding: binding.into(),
                running: version.clone(),
            },
        ))
        .await?,
    );
    put(data, &format!("{at}/version"), json!(version));
    put(data, &format!("{at}/gap"), gap);
    Ok(())
}

/// The dynamic DNS name as public DNS has it (`resolvePublic(host)`,
/// `network/data/wireguard.ts`): the feed reader asks 1.1.1.1 over HTTPS.
/// No name is asked nothing.
async fn resolved(data: &mut Value, _socket: &Path) -> Result<()> {
    let name = data["ddns"]["host"].as_str().unwrap_or_default().to_owned();
    let answer = if name.is_empty() {
        json!({"ip": null, "ttl": null})
    } else {
        feed(&daedalus_queries::release::wire::Request::Vendor(
            daedalus_queries::release::wire::VendorQuery::Resolve { name },
        ))
        .await?
    };
    put(data, "/ddns/resolved", answer["ip"].clone());
    put(data, "/ddns/ttl", answer["ttl"].clone());
    Ok(())
}

/// Equal, or for a field that moves, two numbers within its allowance.
/// How many differing paths one mismatch line names.
const AT_MOST: usize = 20;

/// The allowance for the number at `path`: the most specific move whose
/// pointer is `path` or one of its parents. A move on a structure of counts
/// (a table, a chart) covers every number in it; one on a single count
/// inside a field covers that count alone.
fn allowance(moves: &[(&str, f64)], path: &str) -> Option<f64> {
    moves
        .iter()
        .filter(|(m, _)| {
            path.strip_prefix(m)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
        .max_by_key(|(m, _)| m.len())
        .map(|m| m.1)
}

/// Push to `out` every JSON pointer under `path` where `a` and `b` differ:
/// a number beyond its allowance, any other value unequal, a key on one side
/// only, arrays of different lengths. Never a value.
fn differs(
    a: Option<&Value>,
    b: Option<&Value>,
    path: &str,
    moves: &[(&str, f64)],
    out: &mut Vec<String>,
) {
    let key = |k: &str| format!("{path}/{}", k.replace('~', "~0").replace('/', "~1"));
    match (a, b) {
        (Some(Value::Number(x)), Some(Value::Number(y))) => {
            let within = match (allowance(moves, path), x.as_f64(), y.as_f64()) {
                (Some(by), Some(x), Some(y)) => (x - y).abs() <= by,
                _ => x == y,
            };
            if !within {
                out.push(path.to_owned());
            }
        }
        // Two instants under a move: seconds apart, within its allowance.
        // Any other string is equal or not, as `==` says.
        (Some(Value::String(x)), Some(Value::String(y))) if x != y => {
            let instant = |s: &str| chrono::DateTime::parse_from_rfc3339(s).ok();
            let within = match (allowance(moves, path), instant(x), instant(y)) {
                (Some(by), Some(x), Some(y)) => {
                    ((x - y).num_milliseconds() as f64 / 1000.0).abs() <= by
                }
                _ => false,
            };
            if !within {
                out.push(path.to_owned());
            }
        }
        (Some(Value::Array(x)), Some(Value::Array(y))) if x.len() == y.len() => {
            for (i, (x, y)) in x.iter().zip(y).enumerate() {
                differs(Some(x), Some(y), &format!("{path}/{i}"), moves, out);
            }
        }
        (Some(Value::Object(x)), Some(Value::Object(y))) => {
            for (k, v) in x {
                differs(Some(v), y.get(k), &key(k), moves, out);
            }
            out.extend(y.keys().filter(|k| !x.contains_key(*k)).map(|k| key(k)));
        }
        _ if a != b => out.push(path.to_owned()),
        _ => {}
    }
}

/// Network › General's router count (`network/data/general.ts`):
/// `overview?.http?.routers?.total ?? null`, from Traefik's `/api/overview`.
async fn routers(data: &mut Value, path: &Path) -> Result<()> {
    use daedalus_queries::traefik::{OVERVIEW, REPLY};
    let overview: Value =
        serde_json::from_slice(&read_fixed(path.to_owned(), OVERVIEW, REPLY).await?)?;
    put(
        data,
        "/proxy/routers",
        overview["http"]["routers"]["total"].clone(),
    );
    Ok(())
}

/// DNS's served hosts (`servedHosts`, `network/data/dns-zone.ts`): which
/// LAN names pointing at this box Traefik routes, from both router tables.
async fn served(data: &mut Value, path: &Path) -> Result<()> {
    use daedalus_queries::traefik::{SERVED, SERVED_REPLY};
    let names: Value =
        serde_json::from_slice(&read_fixed(path.to_owned(), SERVED, SERVED_REPLY).await?)?;
    lan_served(data, &names);
    Ok(())
}
/// `loadDns`'s `lan[].served` and `zoneDrift`'s `lanWithoutRoute` from the
/// served names (`null`: a table missing, and no claim made).
fn lan_served(data: &mut Value, names: &Value) {
    let served: Option<std::collections::BTreeSet<&str>> = names
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect());
    let mut missing = vec![];
    for name in data["lan"].as_array_mut().into_iter().flatten() {
        let host = name["fqdn"].as_str().unwrap_or_default().to_owned();
        let here = name["elsewhere"] != true;
        name["served"] = match &served {
            Some(set) if here => {
                if !set.contains(host.as_str()) {
                    missing.push(host.clone());
                }
                json!(set.contains(host.as_str()))
            }
            _ => Value::Null,
        };
    }
    missing.sort();
    put(data, "/zone/drift/lanWithoutRoute", json!(missing));
}

/// Traefik's version, codename, gap, uptime and table counts
/// (`network/data/proxy.ts`, `loadTraefik`), from `/api/version` and
/// `/api/overview` through the metrics reader.
async fn traefik(data: &mut Value, path: &Path) -> Result<()> {
    use daedalus_queries::traefik::{OVERVIEW, REPLY, VERSION};
    let (version, overview) = tokio::join!(
        read_fixed(path.to_owned(), VERSION, REPLY),
        read_fixed(path.to_owned(), OVERVIEW, REPLY)
    );
    let version: Value = serde_json::from_slice(&version?)?;
    let overview: Value = serde_json::from_slice(&overview?)?;
    let running = version["Version"].as_str().map(str::to_owned);
    let gap = feed(&daedalus_queries::release::wire::Request::Gap(
        daedalus_queries::release::wire::GapQuery {
            binding: "traefik".into(),
            running,
        },
    ))
    .await?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as f64;
    proxy(data, &version, &overview, without_partial(gap), now);
    Ok(())
}
/// `loadTraefik`'s fields from the two API answers (`null` where Traefik did
/// not answer), the release gap and the clock in milliseconds.
fn proxy(data: &mut Value, version: &Value, overview: &Value, gap: Value, now: f64) {
    data["version"] = json!(version["Version"].as_str());
    data["codename"] = json!(version["Codename"].as_str());
    data["gap"] = gap;
    // Node's `Date.parse` of a date it cannot read is NaN, written as null.
    data["upSeconds"] = json!(version["startDate"].as_str().and_then(|start| {
        chrono::DateTime::parse_from_rfc3339(start)
            .map(|at| (now - at.timestamp_millis() as f64) / 1000.)
            .ok()
    }));
    let http = &overview["http"];
    let total = |table: &str| http[table]["total"].clone();
    let errors: f64 = ["routers", "services", "middlewares"]
        .iter()
        .map(|t| http[*t]["errors"].as_f64().unwrap_or(0.))
        .sum();
    data["counts"] = json!({
        "routers": total("routers"),
        "services": total("services"),
        "middlewares": total("middlewares"),
        // A whole sum is written as one, as JSON.stringify does.
        "errors": if errors.fract() == 0. && errors.abs() < 9e15 {
            json!(errors as i64)
        } else {
            json!(errors)
        },
    });
}
/// Update one declared field. Array indexes must already exist in the
/// source projection. Never synthesize a numeric object key or replace an
/// incompatible parent just to fill an optional input.
fn put(data: &mut Value, pointer: &str, value: Value) {
    let Some((parent, field)) = pointer.rsplit_once('/') else {
        return;
    };
    if pointer.split('/').any(index_segment) {
        if let Some(slot) = data.pointer_mut(pointer) {
            *slot = value;
        } else if !index_segment(field) {
            if let Some(Value::Object(obj)) = data.pointer_mut(parent) {
                obj.insert(field.to_owned(), value);
            }
        }
        return;
    }
    let mut at = data;
    for key in parent.split('/').skip(1) {
        let Some(obj) = at.as_object_mut() else {
            return;
        };
        at = obj.entry(key).or_insert_with(|| json!({}));
        if at.is_null() {
            *at = json!({});
        }
    }
    if let Some(obj) = at.as_object_mut() {
        obj.insert(field.to_owned(), value);
    }
}

fn index_segment(key: &str) -> bool {
    !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit())
}

/// An indexed fill may change only its declared leaves. Comparing the
/// leaves alone misses a replaced array or a lost sibling field.
fn outside_indexed_fields_changed(node: &Value, copy: &Value, fields: &[&str]) -> bool {
    if !fields.iter().any(|p| p.split('/').any(index_segment)) {
        return false;
    }
    let mut projected = node.clone();
    for field in fields {
        if let Some(value) = copy.pointer(field) {
            put(&mut projected, field, value.clone());
        }
    }
    projected != *copy
}

#[test]
fn gateway_fills_preserve_the_array_and_undeclared_fields() {
    let original = json!({"neighbours":[
        {"container":"search","version":null,"build":null},
        {"container":"vector","build":null,"label":"Vector"}
    ]});
    let fields = [
        "/neighbours/1/build",
        "/neighbours/0/version",
        "/neighbours/0/build",
    ];
    for order in [[0, 1, 2], [1, 2, 0]] {
        let mut data = original.clone();
        for i in order {
            let before = data.clone();
            put(&mut data, fields[i], json!(i));
            assert!(!outside_indexed_fields_changed(
                &before,
                &data,
                &[fields[i]]
            ));
            assert_eq!(data.pointer(fields[i]), Some(&json!(i)));
        }
        assert_eq!(
            data,
            json!({"neighbours":[
                {"container":"search","version":1,"build":2},
                {"container":"vector","build":0,"label":"Vector"}
            ]})
        );
        let mut broken = data.clone();
        broken["neighbours"] = json!({"0":{"version":1,"build":2},"1":{"build":0}});
        assert!(outside_indexed_fields_changed(&data, &broken, &fields));
        put(&mut data, "/neighbours/2/build", json!(3));
        assert_eq!(data["neighbours"].as_array().unwrap().len(), 2);
    }
    for mut missing in [
        json!({}),
        json!({"neighbours":null}),
        json!({"neighbours":[]}),
    ] {
        let before = missing.clone();
        put(&mut missing, fields[0], json!(1));
        assert_eq!(missing, before);
    }
}

/// The feed reader's replies carry `partial` (whether every source answered),
/// which Node's shapes do not have.
fn without_partial(mut reply: Value) -> Value {
    if let Some(object) = reply.as_object_mut() {
        object.remove("partial");
    }
    reply
}
/// `rows[0]?.metric.short_version ?? rows[0]?.metric.version ?? null`, cut
/// to its first two space-separated words.
fn pg_version(rows: &[serde_json::Map<String, Value>]) -> Option<String> {
    let row = rows.first()?;
    let v = row
        .get("short_version")
        .or_else(|| row.get("version"))?
        .as_str()?;
    Some(v.split(' ').take(2).collect::<Vec<_>>().join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Map;
    fn at(a: &Value, b: &Value, moves: &[(&str, f64)]) -> Vec<String> {
        let mut out = Vec::new();
        differs(Some(a), Some(b), "", moves, &mut out);
        out.sort();
        out
    }
    #[test]
    fn a_move_inside_a_field_is_honoured() {
        let node =
            json!({"php": {"version": "8.4", "hit": 98.82}, "db": {"size": 600, "type": "pgsql"}});
        let rust =
            json!({"php": {"version": "8.4", "hit": 98.86}, "db": {"size": 640, "type": "pgsql"}});
        assert_eq!(at(&rust, &node, &[]), ["/db/size", "/php/hit"]);
        assert!(at(&rust, &node, &[("/php/hit", 1.0), ("/db/size", 50.0)]).is_empty());
        // A move on the field covers every number in it, never a string.
        assert!(at(&rust, &node, &[("/php", 1.0), ("/db", 50.0)]).is_empty());
        let other =
            json!({"php": {"version": "8.5", "hit": 98.86}, "db": {"size": 640, "type": "pgsql"}});
        assert_eq!(
            at(&other, &node, &[("/php", 1.0), ("/db", 50.0)]),
            ["/php/version"]
        );
        // The most specific move wins, and a sibling's name is no prefix.
        assert_eq!(
            at(
                &rust,
                &node,
                &[("/php", 0.01), ("/php/hit", 1.0), ("/d", 50.0)]
            ),
            ["/db/size"]
        );
    }
    #[test]
    fn two_instants_under_a_move_are_seconds_apart() {
        let node =
            json!({"releases": {"checkedAt": "2026-12-20T09:00:00.000Z", "running": "7E02v1G"}});
        let rust =
            json!({"releases": {"checkedAt": "2026-12-20T20:30:00.000Z", "running": "7E02v1G"}});
        // Without a move, an instant is a string like any other.
        assert_eq!(at(&rust, &node, &[]), ["/releases/checkedAt"]);
        let moves = [("/releases/checkedAt", 12.0 * 3600.0)];
        assert!(at(&rust, &node, &moves).is_empty());
        // Beyond the allowance, or a side with no read, is a difference.
        assert_eq!(
            at(&rust, &node, &[("/releases/checkedAt", 3600.0)]),
            ["/releases/checkedAt"]
        );
        let none = json!({"releases": {"checkedAt": null, "running": "7E02v1G"}});
        assert_eq!(at(&rust, &none, &moves), ["/releases/checkedAt"]);
        // A string that is no instant stays compared as one, move or not.
        let other =
            json!({"releases": {"checkedAt": "2026-12-20T09:00:00.000Z", "running": "7E02v1H"}});
        assert_eq!(
            at(&other, &node, &[("/releases", 1e9)]),
            ["/releases/running"]
        );
    }
    #[test]
    fn every_move_lies_inside_a_field() {
        for spec in SPECS.iter().chain(modules::SPECS).chain(releases::SPECS) {
            for (m, _) in spec.moves {
                assert!(
                    spec.fields.iter().any(|f| m
                        .strip_prefix(f)
                        .is_some_and(|r| r.is_empty() || r.starts_with('/'))),
                    "{}: {m} is in no field",
                    spec.id
                );
            }
        }
    }
    #[test]
    fn differences_are_paths_never_values() {
        let node = json!({"a": [1, 2], "b": {"x/y": "secret"}, "c": null});
        let rust = json!({"a": [1, 2, 3], "b": {"x/y": "other", "z": 1}});
        assert_eq!(at(&rust, &node, &[]), ["/a", "/b/x~1y", "/b/z", "/c"]);
        assert!(at(&node, &node, &[]).is_empty());
        // 1 and 1.0 stay apart without an allowance, as `==` keeps them.
        assert_eq!(at(&json!(1), &json!(1.0), &[]), [""]);
        assert!(at(&json!(1), &json!(1.0), &[("", 0.0)]).is_empty());
    }
    fn row(pairs: &[(&str, &str)]) -> Map<String, Value> {
        pairs.iter().map(|(k, v)| ((*k).into(), json!(v))).collect()
    }
    #[test]
    fn running_is_image_version_s_ladder() {
        let mut images = Images::default();
        images.tags.insert("pinned".into(), "v4.2".into());
        images.tags.insert("channel".into(), "latest".into());
        let mut labels = std::collections::BTreeMap::new();
        let label = |version: Option<&str>, config: Option<&str>| Labels {
            version: version.map(str::to_owned),
            revision: Some("0123456789abcdef".into()),
            config_version: config.map(str::to_owned),
        };
        labels.insert("pinned".into(), label(None, Some("4.2.1")));
        labels.insert("channel".into(), label(Some("v1.30.0-rc1"), None));
        labels.insert("configured".into(), label(Some("main"), Some("7.1")));
        assert_eq!(
            running(&images, &labels, "pinned"),
            json!({"version": "4.2.1", "source": "pin", "revision": "0123456"})
        );
        assert_eq!(
            running(&images, &labels, "channel"),
            json!({"version": "1.30.0", "source": "label", "revision": "0123456"})
        );
        assert_eq!(
            running(&images, &labels, "configured"),
            json!({"version": "7.1", "source": "config", "revision": "0123456"})
        );
        assert_eq!(
            running(&images, &labels, "absent"),
            json!({"version": null, "source": "unknown", "revision": null})
        );
    }
    #[test]
    fn lan_names_are_served_or_unknown() {
        let mut data = json!({
            "lan": [
                {"fqdn": "b.example", "elsewhere": false, "served": null},
                {"fqdn": "a.example", "elsewhere": false, "served": null},
                {"fqdn": "nas.example", "elsewhere": true, "served": null},
                {"fqdn": "c.example", "elsewhere": false, "served": null}
            ],
            "zone": {"drift": {"publishedWithoutLan": ["x"], "lanWithoutRoute": []}}
        });
        lan_served(&mut data, &json!(["c.example", "nas.example"]));
        let served: Vec<_> = data["lan"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["served"].clone())
            .collect();
        assert_eq!(
            served,
            [json!(false), json!(false), Value::Null, json!(true)]
        );
        assert_eq!(
            data["zone"]["drift"],
            json!({"publishedWithoutLan": ["x"], "lanWithoutRoute": ["a.example", "b.example"]})
        );
        lan_served(&mut data, &Value::Null);
        assert!(data["lan"]
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n["served"].is_null()));
        assert_eq!(data["zone"]["drift"]["lanWithoutRoute"], json!([]));
    }
    #[test]
    fn proxy_fields_are_load_traefik_s() {
        let mut data = json!({"dashboardUrl": "kept"});
        let version = json!({"Version": "3.6.2", "Codename": "ramequin", "startDate": "2026-12-17T00:00:00Z"});
        let overview = json!({"http": {"routers": {"total": 40, "errors": 1}, "services": {"total": 30, "errors": 2}}});
        let now = 1_797_465_600_000. + 90_000.;
        proxy(&mut data, &version, &overview, json!({"behind": 0}), now);
        assert_eq!(
            data,
            json!({"dashboardUrl": "kept", "version": "3.6.2", "codename": "ramequin",
                   "gap": {"behind": 0}, "upSeconds": 90.0,
                   "counts": {"routers": 40, "services": 30, "middlewares": null, "errors": 3}})
        );
        // Traefik did not answer either read: what `loadTraefik` gives then.
        proxy(&mut data, &Value::Null, &Value::Null, json!(null), now);
        assert_eq!(data["version"], Value::Null);
        assert_eq!(data["upSeconds"], Value::Null);
        assert_eq!(
            data["counts"],
            json!({"routers": null, "services": null, "middlewares": null, "errors": 0})
        );
    }

    #[test]
    fn sources_are_the_catalog() {
        let catalog: std::collections::BTreeMap<String, String> = serde_json::from_str(
            include_str!("../../../../controller-core/catalog/input-sources.json"),
        )
        .unwrap();
        let ours: std::collections::BTreeMap<String, String> = SPECS
            .iter()
            .chain(modules::SPECS)
            .chain(releases::SPECS)
            .filter(|s| s.source != "metrics")
            .map(|s| (s.id.into(), s.source.into()))
            .collect();
        assert_eq!(ours, catalog);
        for spec in SPECS {
            assert!([
                "metrics",
                "feed",
                "metrics+feed",
                "local",
                "host",
                "services",
                "services+feed",
                "metrics+services",
                "cloudflare",
                "cloudflare+feed"
            ]
            .contains(&spec.source));
        }
    }
    #[test]
    fn console_is_node_s_either_side_of_the_metrics() {
        let gap = json!({"installed": null});
        // Node's own `up`, kept; no version and no `up` is no console.
        let mut data = json!({"console": {"version": null, "gap": {}, "up": true}});
        console(&mut data, Some("1.2".into()), gap.clone());
        assert_eq!(
            data["console"],
            json!({"version": "1.2", "gap": gap, "up": true})
        );
        let mut data = json!({"console": {"version": null, "gap": {}, "up": null}});
        console(&mut data, None, gap.clone());
        assert!(data["console"].is_null());
        // The metrics route dropped it (no `up`, no version yet).
        let mut data = json!({"console": null});
        console(&mut data, Some("1.2".into()), gap.clone());
        assert_eq!(
            data["console"],
            json!({"version": "1.2", "gap": gap, "up": null})
        );
    }
    #[test]
    fn ids_are_unique_and_tags_known() {
        let mut ids = std::collections::BTreeSet::new();
        for spec in SPECS.iter().chain(modules::SPECS).chain(releases::SPECS) {
            assert!(ids.insert(spec.id));
            assert!(spec
                .id
                .starts_with(&format!("{}.{}.", spec.module, spec.tab)));
            assert!(!spec.fields.is_empty() && spec.fields.iter().all(|f| f.starts_with('/')));
        }
    }
    #[test]
    fn selection_is_exact_and_named_in_order() {
        let all = configured(|tag| (tag == "POSTGRES_VERSION").then(|| "/s".into()));
        assert_eq!(all.len(), 1);
        let tab = json!({"module":"database","tab":"postgres"});
        assert_eq!(header(&select(&all, &tab)), "database.postgres.version");
        assert!(select(&all, &json!({"module":"database","tab":"garage"})).is_empty());
        assert!(select(&all, &json!({"module":"database","tab":"postgres","x":1})).is_empty());
    }
    #[test]
    fn pg_version_is_node_s() {
        assert_eq!(pg_version(&[]), None);
        assert_eq!(
            pg_version(&[row(&[("short_version", "17.2.0"), ("version", "x y z")])]).as_deref(),
            Some("17.2.0")
        );
        assert_eq!(
            pg_version(&[row(&[(
                "version",
                "PostgreSQL 17.2 on x86_64-pc-linux-musl"
            )])])
            .as_deref(),
            Some("PostgreSQL 17.2")
        );
        assert_eq!(pg_version(&[row(&[])]), None);
    }
    /// `fixtures/labels.json`, a golden record: what Node's `loadPostgres` and
    /// `loadGarage` made of each recorded answer, frozen when 6.0.5 removed
    /// those reads (its recorder was `git show
    /// 718ca3ba^:agent/src/service/web/fixtures/labels.sh`, retired in 6.2.4).
    /// The reader's projection and the controller's reading of it must give
    /// the same `version`. No answer at all is a failed fill: `null`.
    #[test]
    fn every_golden_version_is_read() {
        type Read = fn(&[Map<String, Value>]) -> Option<String>;
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/labels.json")).unwrap();
        let mut seen = 0;
        for case in &cases {
            let (series, read): (_, Read) = match case["query"].as_str().unwrap() {
                "pg_static" => (Series::PgStatic, pg_version),
                _ => (Series::GarageBuild, garage_label),
            };
            let ours = (!case["body"].is_null())
                .then(|| series.project(case["body"].to_string().as_bytes()))
                .flatten()
                .and_then(|bytes| Series::reply(&bytes))
                .and_then(|rows| read(&rows));
            assert_eq!(json!(ours), case["expected"]["version"], "{}", case["name"]);
            seen += 1;
        }
        assert_eq!(seen, 16);
    }
    /// zot reports its build as a label: the `commit` up to its first `-`.
    #[test]
    fn zot_s_version_is_its_commit_label() {
        let row = |c: &str| {
            let mut m = serde_json::Map::new();
            m.insert("commit".into(), json!(c));
            m
        };
        assert_eq!(
            zot_label(&[row("v2.1.8-abc123")]).as_deref(),
            Some("v2.1.8")
        );
        assert_eq!(zot_label(&[row("")]).as_deref(), Some(""));
        assert_eq!(zot_label(&[serde_json::Map::new()]), None);
        assert_eq!(zot_label(&[]), None);
    }
    #[tokio::test]
    async fn a_failed_fill_keeps_the_app_s_value() {
        let all = select(
            &configured(|_| Some("/nonexistent/metrics.sock".into())),
            &json!({"module":"database","tab":"postgres"}),
        );
        let mut data = json!({"tab":"postgres","version":null,"gap":{"installed":null},"mcp":null});
        let before = data.clone();
        fill(&mut data, all.clone()).await.unwrap();
        assert_eq!(data, before);
        let mut other = json!({"tab":"garage"});
        assert!(fill(&mut other, all).await.is_err());
    }
}
