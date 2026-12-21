//! `tab.read`: one module board's tab, as Node answers it (`fetchModuleBoards`,
//! app/src/server/modules.ts, then `loadModule`, app/src/host/modules.ts).
//!
//! Every tab's live reads are already the controller's own inputs (each a row
//! of `site/dispatch.json`, filled over the reply by `daily::compose`). What
//! Node still writes is the tab's base: the skeleton each loader leaves while
//! the controller fills its inputs, the facts the host publishes (the export,
//! the pins, the image labels, the host snapshot, the env nix hands both), and
//! the page frame (D19): which module pages ran, their slices merged in the
//! tab's module order, and a tab whose every nix module is off answered `off`.
//! This builds that same base, key for key, so the reply composes the same
//! way and compares byte for byte at `both`.
//!
//! The spec dispatches the read per tab (operation-map.md): the closed set of
//! tabs is `controller-core/catalog/tabs.json`, each row `tab.read.<module>.<tab>`
//! in `site/dispatch.json`. A tab Node serves that this cannot answer as Node
//! does fails closed (a 500), never a partial board: one whose page data file
//! is the host's own code (a host module's `<category>.<tab>.data.ts`), which
//! the controller cannot run, and one whose loader reads a source the
//! controller does not hold (each named in its loader's file below).

use super::operations::{Context, OpError, Reply};
use super::reports::{self, J};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::{future::Future, pin::Pin};

mod actions;
mod ai;
mod communications;
mod database;
mod declared;
mod facts;
mod gaming;
mod health;
mod home;
mod media;
mod monitoring;
mod network;
mod pages;
mod providers;
mod runners;
mod system;
#[cfg(test)]
mod tests;
mod tools;
mod updates;

pub(super) use facts::Facts;

type Boxed<'a> = Pin<Box<dyn Future<Output = Reply> + Send + 'a>>;
pub(super) type Load = Result<J, OpError>;

// ── JavaScript values, in the order the app writes them ─────────────────────

pub(super) fn s(v: &str) -> J {
    J::Str(v.encode_utf16().collect())
}
pub(super) fn n(v: f64) -> J {
    J::Num(v)
}
pub(super) fn b(v: bool) -> J {
    J::Bool(v)
}
pub(super) const NULL: J = J::Null;
pub(super) fn arr() -> J {
    J::Arr(vec![])
}
pub(super) fn o(fields: Vec<(&str, J)>) -> J {
    J::Obj(
        fields
            .into_iter()
            .map(|(k, v)| (k.encode_utf16().collect(), v))
            .collect(),
    )
}
/// A text the app writes as `string | null`.
pub(super) fn opt(v: Option<&str>) -> J {
    v.map_or(J::Null, s)
}
/// An object's own field.
pub(super) fn field<'a>(v: &'a J, key: &str) -> Option<&'a J> {
    let J::Obj(fields) = v else { return None };
    let key: Vec<u16> = key.encode_utf16().collect();
    fields.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
}
pub(super) fn text(v: Option<&J>) -> Option<String> {
    match v {
        Some(J::Str(u)) => Some(String::from_utf16_lossy(u)),
        _ => None,
    }
}
pub(super) fn num(v: Option<&J>) -> Option<f64> {
    match v {
        Some(J::Num(x)) => Some(*x),
        _ => None,
    }
}
pub(super) fn items(v: Option<&J>) -> &[J] {
    match v {
        Some(J::Arr(a)) => a,
        _ => &[],
    }
}
/// `{ ...base, key: value }`: an existing key keeps its place.
pub(super) fn with(mut base: J, key: &str, value: J) -> J {
    if let J::Obj(fields) = &mut base {
        let k: Vec<u16> = key.encode_utf16().collect();
        match fields.iter_mut().find(|(f, _)| *f == k) {
            Some(slot) => slot.1 = value,
            None => fields.push((k, value)),
        }
    }
    base
}

/// `EMPTY_GAP` (lib/dashboard/github.ts).
pub(super) fn empty_gap() -> J {
    o(vec![
        ("installed", NULL),
        ("latest", NULL),
        ("behind", arr()),
        ("releases", arr()),
        ("note", NULL),
    ])
}
/// What a page or loader leaves for the feed reader:
/// `{ ...EMPTY_GAP, installed, note: 'the release feed did not answer' }`
/// (`pendingGap`, lib/dashboard/feed-gap.ts).
pub(super) fn pending_gap(installed: J) -> J {
    let gap = with(empty_gap(), "installed", installed);
    with(gap, "note", s(PENDING))
}
pub(super) const PENDING: &str = "the release feed did not answer";

// ── the categories (app/src/modules/*/manifest.ts) ──────────────────────────

/// One manifest tab: its id and the nix modules it fronts (`TabSpec.nix`).
pub(super) struct Spec {
    pub(super) id: &'static str,
    pub(super) nix: &'static [&'static str],
}
const fn t(id: &'static str, nix: &'static [&'static str]) -> Spec {
    Spec { id, nix }
}
/// Every category, its tabs in manifest order, and its aliases.
pub(super) struct Category {
    pub(super) id: &'static str,
    pub(super) tabs: &'static [Spec],
    aliases: &'static [(&'static str, &'static str)],
}
pub(super) const CATEGORIES: &[Category] = &[
    Category {
        id: "actions",
        tabs: &[
            t("runs", &[]),
            t("workflows", &[]),
            t("minutes", &[]),
            t("runners", &[]),
        ],
        aliases: &[],
    },
    Category {
        id: "ai",
        tabs: &[
            t("providers", &[]),
            t("gateway", &["litellm"]),
            t("consumers", &["open-webui", "n8n", "hermes-agent"]),
            t("hermes-agent", &["hermes-agent"]),
        ],
        aliases: &[
            ("lemonade", "providers"),
            ("litellm", "gateway"),
            ("open-webui", "consumers"),
            ("n8n", "consumers"),
        ],
    },
    Category {
        id: "communications",
        tabs: &[
            t("relay", &[]),
            t("proton", &["proton-bridge"]),
            t("matrix", &["matrix"]),
        ],
        aliases: &[("overview", "relay")],
    },
    Category {
        id: "database",
        tabs: &[t("postgres", &["app-db"]), t("garage", &["garage"])],
        aliases: &[],
    },
    Category {
        id: "gaming",
        tabs: &[
            t("factorio", &["factorio"]),
            t("minecraft", &["minecraft"]),
            t("league", &[]),
            t("aoe", &[]),
        ],
        aliases: &[],
    },
    Category {
        id: "health",
        tabs: &[t("record", &["getbased"]), t("pantry", &["grocy"])],
        aliases: &[],
    },
    Category {
        id: "home",
        tabs: &[
            t("house", &["home-assistant"]),
            t("photos", &["immich"]),
            t("files", &["nextcloud"]),
            t("signin", &["pocket-id"]),
            t("tools", &["stirling-pdf"]),
        ],
        aliases: &[],
    },
    Category {
        id: "media",
        tabs: &[
            t("jellyfin", &["tv"]),
            t("calibre", &["calibre-web"]),
            t("ryot", &["ryot"]),
            t("wanted", &["tv", "seerr", "recyclarr"]),
            t("indexer", &["tv", "downloads"]),
            t("downloaders", &["tv", "metube", "shelfmark", "downloads"]),
            t("cleanup", &["cleanuparr", "janitorr"]),
        ],
        aliases: &[],
    },
    Category {
        id: "monitoring",
        tabs: &[
            t("alerts", &["monitoring"]),
            t("probes", &["gatus"]),
            t("metrics", &["monitoring"]),
            t("logs", &["logging"]),
            t("jobs", &["healthchecks"]),
        ],
        aliases: &[],
    },
    Category {
        id: "network",
        tabs: &[
            t("general", &[]),
            t("wireguard", &["wg-easy", "cloudflared"]),
            t("proxy", &["traefik"]),
            t("dns", &["pihole"]),
            t("dhcp", &["pihole"]),
            t("outbound", &["downloads"]),
            t("intercept", &["intercept"]),
        ],
        aliases: &[],
    },
    Category {
        id: "system",
        tabs: &[
            t("host", &[]),
            t("memory", &[]),
            t("disks", &[]),
            t("pools", &[]),
            t("build", &[]),
            t("board", &[]),
            t("updates", &[]),
            t("backups", &[]),
            t("claude", &[]),
            t("shotter", &[]),
            t("t3code", &["t3code"]),
        ],
        aliases: &[],
    },
];
/// The tabs whose loader leaves the category's record out (`defineLoader`'s
/// third argument): their pages are the whole tab.
const PAGED_ONLY: &[(&str, &str)] = &[
    ("health", "record"),
    ("home", "house"),
    ("home", "photos"),
    ("home", "files"),
    ("media", "jellyfin"),
    ("media", "calibre"),
];
pub(super) fn category(id: &str) -> Option<&'static Category> {
    CATEGORIES.iter().find(|c| c.id == id)
}
/// `resolveTabOf`: the tab named, else its alias, else the first.
fn resolve_tab_of(c: &Category, tab: &str) -> &'static str {
    let has = |id: &str| c.tabs.iter().find(|t| t.id == id).map(|t| t.id);
    if let Some(id) = has(tab) {
        return id;
    }
    c.aliases
        .iter()
        .find(|(from, _)| *from == tab)
        .and_then(|(_, to)| has(to))
        .unwrap_or(c.tabs[0].id)
}

// ── the module pages this box's UI is built with (D19) ──────────────────────

/// The page files by module, as nix gathers them for the UI
/// (`nix/stacks/daedalus/module-pages.nix`), named in
/// `DAEDALUS_CONTROLLER_MODULE_PAGES`: `{ "<module>": ["<file>", …] }`.
#[derive(Default)]
pub(super) struct Inventory {
    /// `<category>/<tab>` → the modules with a `.page.tsx` there, sorted.
    drawn: BTreeMap<String, Vec<String>>,
    /// `<category>/<tab>` → the modules with a `.data.ts` there, in file order,
    /// or a declared slice (`declared.rs`), in module order.
    data: BTreeMap<String, Vec<String>>,
    /// The slices the host's modules declare instead of a `.data.ts`.
    declared: declared::Table,
}
/// `<module>/<category>.<tab>.<suffix>`'s three names, as `pageFile` matches
/// them (`[a-z0-9-]+` each).
fn page_name(file: &str, suffix: &str) -> Option<(String, String)> {
    let stem = file.strip_suffix(suffix)?;
    let (category, tab) = stem.split_once('.')?;
    let word = |w: &str| {
        !w.is_empty()
            && w.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    };
    (word(category) && word(tab)).then(|| (category.to_owned(), tab.to_owned()))
}
impl Inventory {
    pub(super) fn of(listing: &BTreeMap<String, Vec<String>>) -> Self {
        let mut out = Self::default();
        let word = |w: &str| {
            !w.is_empty()
                && w.bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        };
        // The glob's order: by path, so by module, then file.
        for (module, files) in listing.iter().filter(|(m, _)| word(m)) {
            let mut files = files.clone();
            files.sort();
            for file in &files {
                if let Some((c, t)) = page_name(file, ".page.tsx") {
                    out.drawn
                        .entry(format!("{c}/{t}"))
                        .or_default()
                        .push(module.clone());
                }
                if let Some((c, t)) = page_name(file, ".data.ts") {
                    out.data
                        .entry(format!("{c}/{t}"))
                        .or_default()
                        .push(module.clone());
                }
            }
        }
        for modules in out.drawn.values_mut() {
            modules.sort();
        }
        out
    }
    /// With the slices the host's modules declare: each feeds its tab as a
    /// `.data.ts` of that module would, in the glob's place (by module).
    fn with_declared(mut self, table: declared::Table) -> Self {
        for (key, module) in table.entries() {
            let modules = self.data.entry(key).or_default();
            if !modules.iter().any(|m| m == module) {
                modules.push(module.to_owned());
                modules.sort();
            }
        }
        self.declared = table;
        self
    }
    /// `drawnBy`.
    pub(super) fn drawn_by(&self, category: &str, tab: &str) -> &[String] {
        self.drawn
            .get(&format!("{category}/{tab}"))
            .map_or(&[], Vec::as_slice)
    }
    fn paged(&self, category: &str, tab: &str) -> &[String] {
        self.data
            .get(&format!("{category}/{tab}"))
            .map_or(&[], Vec::as_slice)
    }
    /// The inventory nix wrote for this controller; none is a failed read.
    async fn configured() -> Option<Self> {
        let path = std::env::var_os("DAEDALUS_CONTROLLER_MODULE_PAGES").map(PathBuf::from)?;
        let bytes = tokio::fs::read(path).await.ok()?;
        let listing: BTreeMap<String, Vec<String>> = serde_json::from_slice(&bytes).ok()?;
        Some(Self::of(&listing).with_declared(declared::Table::configured().await?))
    }
}

/// `resolveModuleTab`: a tab a module page draws is kept; any other resolves
/// as the category's own rows say.
pub(super) fn resolve(pages: &Inventory, c: &Category, tab: &str) -> String {
    if !pages.drawn_by(c.id, tab).is_empty() {
        return tab.to_owned();
    }
    resolve_tab_of(c, tab).to_owned()
}

/// The validated input: `obj({ module: moduleIdField, tab: str })`.
fn input(v: &Value) -> Result<(&'static Category, String), OpError> {
    let o = v.as_object().ok_or(OpError::Invalid)?;
    let module = o
        .get("module")
        .and_then(Value::as_str)
        .and_then(category)
        .ok_or(OpError::Invalid)?;
    let tab = o
        .get("tab")
        .and_then(Value::as_str)
        .ok_or(OpError::Invalid)?;
    Ok((module, tab.to_owned()))
}

/// The tab a dispatch row names for `input`: its module and resolved tab, or
/// none when the input is not one Node would serve (Node then refuses it).
pub(super) async fn key(input: &Value) -> Option<(String, String)> {
    let (c, tab) = self::input(input).ok()?;
    let pages = Inventory::configured().await?;
    Some((c.id.to_owned(), resolve(&pages, c, &tab)))
}

// ── the request's selection (core/bridge.ts) ────────────────────────────────

/// What the controller's challenge tells Node for this request: the metric
/// selection by name (`controllerMetric()`) and the inputs it fills
/// (`controllerInput(id)`).
#[derive(Default, Clone)]
pub(super) struct Selected {
    pub(super) metric: Option<&'static str>,
    pub(super) inputs: BTreeSet<String>,
}
impl Selected {
    pub(super) fn is(&self, metric: &str) -> bool {
        self.metric == Some(metric)
    }
    pub(super) fn owns(&self, input: &str) -> bool {
        self.inputs.contains(input)
    }
}
/// `selections` (core/bridge.ts): a prefix is one tab's.
const SELECTIONS: &[(&str, &str, &str, &str)] = &[
    ("network", "", "proxy", "daily"),
    ("network", "summary-", "proxy", "summary"),
    ("network", "both-", "proxy", "both"),
    ("network", "history-", "general", "history"),
    ("network", "current-", "general", "current"),
    ("network", "general-", "general", "general"),
    ("network", "outbound-", "outbound", "outbound"),
    ("network", "intercept-", "intercept", "intercept"),
    ("network", "inbound-", "wireguard", "inbound"),
    (
        "network",
        "inbound-complete-",
        "wireguard",
        "inbound-complete",
    ),
    ("network", "ddns-logs-", "wireguard", "ddns-logs"),
    ("database", "postgres-", "postgres", "postgres"),
    ("system", "build-", "build", "build"),
    ("communications", "matrix-", "matrix", "matrix"),
    ("communications", "relay-logs-", "relay", "relay-logs"),
    ("monitoring", "alert-mail-", "alerts", "alert-mail"),
    ("system", "remote-events-", "claude", "remote-events"),
    ("communications", "proton-logs-", "proton", "proton-logs"),
    (
        "communications",
        "proton-complete-",
        "proton",
        "proton-complete",
    ),
    ("communications", "proton-", "proton", "proton"),
    (
        "monitoring",
        "monitor-metrics-",
        "metrics",
        "monitor-metrics",
    ),
    (
        "monitoring",
        "monitor-targets-",
        "metrics",
        "monitor-targets",
    ),
    (
        "monitoring",
        "monitor-metrics-targets-",
        "metrics",
        "monitor-metrics-targets",
    ),
    ("monitoring", "monitor-logs-", "logs", "monitor-logs"),
    ("monitoring", "loki-stats-", "logs", "loki-stats"),
    (
        "monitoring",
        "monitor-complete-",
        "logs",
        "monitor-complete",
    ),
    ("monitoring", "monitor-probes-", "probes", "monitor-probes"),
    ("gaming", "minecraft-", "minecraft", "minecraft"),
    (
        "gaming",
        "minecraft-complete-",
        "minecraft",
        "minecraft-complete",
    ),
    ("gaming", "minecraft-logs-", "minecraft", "minecraft-logs"),
    ("gaming", "factorio-", "factorio", "factorio"),
    (
        "gaming",
        "factorio-complete-",
        "factorio",
        "factorio-complete",
    ),
    ("gaming", "factorio-logs-", "factorio", "factorio-logs"),
    ("media", "media-cleanup-", "cleanup", "media-cleanup"),
    ("media", "media-wanted-", "wanted", "media-wanted"),
    ("media", "downloaders-", "downloaders", "downloaders"),
    ("ai", "gateway-", "gateway", "gateway"),
    ("ai", "hermes-agent-", "hermes-agent", "hermes-agent"),
    ("media", "jellyfin-", "jellyfin", "jellyfin"),
    ("media", "calibre-", "calibre", "calibre"),
    ("home", "photos-", "photos", "photos"),
    ("system", "host-", "host", "host"),
    ("system", "memory-", "memory", "memory"),
    ("system", "disks-", "disks", "disks"),
    ("database", "garage-", "garage", "garage"),
];
/// `metricSelection(challenge, module, tab)` for a challenge's prefix: the
/// inputs-only prefix is `inputs`; any other names one tab's selection, or
/// none (Node then refuses the request).
pub(super) fn metric(prefix: &str, module: &str, tab: &str) -> Option<&'static str> {
    if prefix == "inputs-" {
        return Some("inputs");
    }
    SELECTIONS
        .iter()
        .find(|(m, p, t, _)| *m == module && *p == prefix && *t == tab)
        .map(|(_, _, _, name)| *name)
}

// ── the handler ─────────────────────────────────────────────────────────────

pub(super) fn tab_read_entry(ctx: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let reply = tab_read(ctx, &input).await?;
        serde_json::value::RawValue::from_string(reports::stringify(Some(&reply)))
            .map_err(|_| OpError::Failed)
    })
}

async fn tab_read(ctx: &Context, input: &Value) -> Load {
    let (c, tab) = self::input(input)?;
    let pages = Inventory::configured().await.ok_or(OpError::Failed)?;
    let tab = resolve(&pages, c, &tab);
    // The challenge the controller attaches to this very request.
    let selected = match super::daily::tab_selection(input) {
        Some((prefix, inputs)) => {
            let module = input["module"].as_str().unwrap_or_default();
            let raw = input["tab"].as_str().unwrap_or_default();
            // Node takes the selection from the request as sent (two keys).
            let two = input.as_object().is_some_and(|o| o.len() == 2);
            let metric = metric(&prefix, module, raw)
                .filter(|_| two)
                .ok_or(OpError::Failed)?;
            Selected {
                metric: Some(metric),
                inputs: inputs.into_iter().collect(),
            }
        }
        None => Selected::default(),
    };
    let facts = Facts::read(ctx, selected).await;
    load_module(&facts, &pages, c, &tab).await
}

/// `loadModule`.
pub(super) async fn load_module(f: &Facts, pages: &Inventory, c: &Category, tab: &str) -> Load {
    let paged = pages.paged(c.id, tab);
    let spec = c.tabs.iter().find(|t| t.id == tab);
    let nix: Vec<String> = match spec {
        None => {
            let set: BTreeSet<&String> = paged.iter().collect();
            set.into_iter().cloned().collect()
        }
        Some(spec) => {
            let mut out: Vec<String> = Vec::new();
            for m in spec
                .nix
                .iter()
                .map(|m| (*m).to_owned())
                .chain(f.fronted_by(c.id, tab))
            {
                if !out.contains(&m) {
                    out.push(m);
                }
            }
            out
        }
    };
    if !nix.is_empty() && !nix.iter().any(|m| f.on(m)) {
        return Ok(o(vec![
            ("kind", s(c.id)),
            ("data", o(vec![("tab", s(tab))])),
            ("off", b(true)),
        ]));
    }
    // A loader exists for every category (`modules/<id>/data/index.ts`); it
    // resolves a tab it does not have to its first (`defineLoader`).
    let id = spec.map_or(c.tabs[0].id, |s| s.id);
    let covers = !PAGED_ONLY.contains(&(c.id, id));
    if paged.is_empty() && pages.drawn_by(c.id, tab).is_empty() {
        if !covers {
            // `module <id> has no loader for tab <tab>`.
            return Err(OpError::Failed);
        }
        // `{ tab: resolved, ...record }`.
        let J::Obj(fields) = loader(f, c.id, id).await? else {
            return Err(OpError::Failed);
        };
        let mut data = vec![(s_key("tab"), s(id))];
        data.extend(fields);
        return Ok(o(vec![("kind", s(c.id)), ("data", J::Obj(data))]));
    }
    let on: Vec<&String> = paged.iter().filter(|m| f.on(m)).collect();
    let rest = if covers {
        loader(f, c.id, id).await?
    } else {
        o(vec![])
    };
    let mut ordered = on.clone();
    let at = |m: &str| nix.iter().position(|n| n == m).unwrap_or(nix.len());
    // `localeCompare` on `[a-z0-9-]` ids is ICU's root order: a hyphen before
    // digits before letters, as their bytes are.
    ordered.sort_by(|a, b| at(a).cmp(&at(b)).then_with(|| a.cmp(b)));
    let mut slices = vec![(c.id.to_owned(), rest)];
    for m in &ordered {
        // A slice the module declares, else the engine catalog's page data.
        let slice = match pages.declared.get(m, c.id, tab) {
            Some(d) => declared::slice(f, m, d).await?,
            None => pages::slice(f, m, c.id, tab).await?,
        };
        slices.push(((*m).clone(), slice));
    }
    let sliced: Vec<String> = ordered.iter().map(|m| (*m).clone()).collect();
    let view_only: Vec<String> = pages
        .drawn_by(c.id, tab)
        .iter()
        .filter(|m| !sliced.contains(m) && f.on(m))
        .cloned()
        .collect();
    let merged = merge(slices)?;
    let data = with(merged, "tab", s(tab));
    Ok(o(vec![
        ("kind", s(c.id)),
        ("data", data),
        (
            "pages",
            J::Arr(sliced.iter().chain(&view_only).map(|m| s(m)).collect()),
        ),
    ]))
}

fn s_key(k: &str) -> Vec<u16> {
    k.encode_utf16().collect()
}

/// `mergeSlices`: objects merge where their keys are disjoint, arrays join,
/// anything else two slices answer is a failure.
pub(super) fn merge(slices: Vec<(String, J)>) -> Load {
    let mut out = J::Obj(vec![]);
    for (_, fields) in slices {
        merge_into(&mut out, fields)?;
    }
    Ok(out)
}
fn merge_into(into: &mut J, fields: J) -> Result<(), OpError> {
    let (J::Obj(into), J::Obj(fields)) = (into, fields) else {
        return Err(OpError::Failed);
    };
    for (key, value) in fields {
        match into.iter_mut().find(|(k, _)| *k == key) {
            None => into.push((key, value)),
            Some((_, held @ J::Obj(_))) if matches!(value, J::Obj(_)) => merge_into(held, value)?,
            Some((_, J::Arr(held))) => match value {
                J::Arr(more) => held.extend(more),
                _ => return Err(OpError::Failed),
            },
            Some(_) => return Err(OpError::Failed),
        }
    }
    Ok(())
}

/// The category's own loader for one tab (its `defineLoader` record).
async fn loader(f: &Facts, category: &str, tab: &str) -> Load {
    match category {
        "actions" => actions::load(f, tab).await,
        "ai" => ai::load(f, tab).await,
        "communications" => communications::load(f, tab).await,
        "database" => database::load(f, tab).await,
        "gaming" => gaming::load(f, tab).await,
        "health" => health::load(f, tab).await,
        "home" => home::load(f, tab).await,
        "media" => media::load(f, tab).await,
        "monitoring" => monitoring::load(f, tab).await,
        "network" => network::load(f, tab).await,
        "system" => system::load(f, tab).await,
        _ => Err(OpError::Failed),
    }
}
