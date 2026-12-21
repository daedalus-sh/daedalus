//! System › Updates (app/src/modules/system/data/updates.ts) and the rows
//! it shares with Gaming › Minecraft (lib/dashboard/update-rows.ts
//! `updateRows`), with the groups the board folds them into
//! (lib/dashboard/service-groups.ts).
use super::super::deploy::builder::{self as deploy, pending};
use super::super::machines;
use super::super::operations::OpError;
use super::super::reports::{self, J};
use super::gaming::answer;
use super::{arr, b, field, items, n, o, s, text, Facts, Load, NULL};
use crate::api::wire::ApiRequest;
use daedalus_deploy::offbox::locale_compare;
use serde_json::Value;

fn parse(text: &str) -> Result<J, OpError> {
    reports::parse(text).ok_or(OpError::Failed)
}
fn get(v: &J, k: &str) -> J {
    field(v, k).cloned().unwrap_or(NULL)
}
fn is_true(v: &J, k: &str) -> bool {
    matches!(field(v, k), Some(J::Bool(true)))
}

/// `verdictOf`.
fn verdict(f: &J) -> &'static str {
    if matches!(f, J::Null) || !matches!(field(f, "error"), Some(J::Null)) || is_true(f, "unplaced")
    {
        "unknown"
    } else if is_true(f, "moved") {
        "tag-moved"
    } else if matches!(field(f, "newerTag"), Some(J::Str(_))) {
        "newer-tag"
    } else {
        "current"
    }
}
fn rank(verdict: &str) -> u8 {
    match verdict {
        "tag-moved" => 0,
        "newer-tag" => 1,
        "unknown" => 2,
        _ => 3,
    }
}
/// `byVerdict`: behind first, then by name; stable.
fn by_verdict(rows: &mut [(String, String, J)]) {
    rows.sort_by(|a, b| {
        rank(&a.0)
            .cmp(&rank(&b.0))
            .then_with(|| locale_compare(&a.1, &b.1))
    });
}

/// `updateRows(containers)`: every digest-pinned container (or those named),
/// as `ContainerRow`s, behind first.
pub(super) fn rows(f: &Facts, containers: Option<&[&str]>) -> Load {
    let pins = parse(&deploy::container_pins())?;
    let mut out: Vec<(String, String, J)> = Vec::new();
    for entry in items(Some(&pins)) {
        let J::Arr(parts) = entry else {
            return Err(OpError::Failed);
        };
        let [id, pin, freshness] = parts.as_slice() else {
            return Err(OpError::Failed);
        };
        let container = text(Some(id)).ok_or(OpError::Failed)?;
        if containers.is_some_and(|c| !c.contains(&container.as_str())) {
            continue;
        }
        let v = verdict(freshness);
        let target = if v == "tag-moved" {
            get(pin, "tag")
        } else {
            match field(freshness, "newerTag") {
                Some(t @ J::Str(_)) => t.clone(),
                _ => NULL,
            }
        };
        let candidates = match field(freshness, "candidates") {
            Some(c) if !matches!(freshness, J::Null) => c.clone(),
            _ => arr(),
        };
        let row = o(vec![
            ("kind", s("container")),
            ("container", s(&container)),
            ("image", get(pin, "image")),
            ("repo", get(pin, "repo")),
            ("tag", get(pin, "tag")),
            ("digest", get(pin, "digest")),
            ("running", f.image_version(&container)),
            ("freshness", freshness.clone()),
            ("verdict", s(v)),
            ("target", target),
            ("candidates", candidates),
            ("updatable", get(pin, "updatable")),
            ("lockstep", get(pin, "lockstep")),
            ("ceremony", get(pin, "ceremony")),
            ("majorCeremony", get(pin, "majorCeremony")),
            (
                "hasNotes",
                b(pending::has_notes(f.labels_doc.as_ref(), &container)),
            ),
        ]);
        out.push((v.to_owned(), container, row));
    }
    by_verdict(&mut out);
    Ok(J::Arr(out.into_iter().map(|(_, _, r)| r).collect()))
}

// ── serviceGroups ──────────────────────────────────────────────────────────

const FOLD: &[(&str, &str)] = &[
    ("seerr", "tv"),
    ("recyclarr", "tv"),
    ("cleanuparr", "tv"),
    ("janitorr", "tv"),
    ("app-daedalus", "daedalus"),
];
const LABELS: &[(&str, &str)] = &[
    ("avahi", "Avahi"),
    ("tv", "TV & *arrs"),
    ("app-db", "Postgres"),
    ("calibre-web", "Calibre-Web"),
    ("daedalus", "Daedalus"),
    ("daedalus-enrollment", "Enrollment helpers"),
    ("garage", "Garage"),
    ("downloads", "VPN & downloads"),
    ("getbased", "getbased"),
    ("hermes-agent", "Hermes Agent"),
    ("home-assistant", "Home Assistant"),
    ("intercept", "Intercept proxy"),
    ("intel-gpu-exporter", "Intel GPU exporter"),
    ("litellm", "LiteLLM"),
    ("logging", "Logging"),
    ("metube", "MeTube"),
    ("myspeed", "MySpeed"),
    ("nzbget", "NZBGet"),
    ("open-webui", "Open WebUI"),
    ("pocket-id", "Pocket ID"),
    ("proton-bridge", "Proton Mail Bridge"),
    ("qbittorrent", "qBittorrent"),
    ("registry", "Registry"),
    ("searxng", "SearXNG"),
    ("stirling-pdf", "Stirling-PDF"),
    ("t3code", "T3 Code"),
    ("wg-easy", "WireGuard"),
];
const ICON_FILES: &[(&str, &str)] = &[
    ("avahi", "/icon-avahi.svg"),
    ("bazarr", "/icon-bazarr.svg"),
    ("calibre-web", "/icon-calibre-web.svg"),
    ("cleanuparr", "/icon-cleanuparr.png"),
    ("cloudflare", "/icon-cloudflare.svg"),
    ("daedalus", "/icon.svg"),
    ("daedalus-enrollment", "/icon.svg"),
    ("factorio", "/icon-factorio.png"),
    ("garage", "/icon-garage.svg"),
    ("gatus", "/icon-gatus.svg"),
    ("getbased", "/icon-getbased.svg"),
    ("gluetun", "/icon-gluetun.svg"),
    ("gmail", "/icon-gmail.svg"),
    ("grafana", "/icon-grafana.svg"),
    ("grocy", "/icon-grocy.svg"),
    ("healthchecks", "/icon-healthchecks.svg"),
    ("hermes-agent", "/icon-hermes-agent.png"),
    ("hevy", "/icon-hevy.png"),
    ("home-assistant", "/icon-home-assistant.png"),
    ("immich", "/icon-immich.svg"),
    ("janitorr", "/icon-janitorr.png"),
    ("jellyfin", "/icon-jellyfin.svg"),
    ("lemonade", "/icon-lemonade.png"),
    ("litellm", "/icon-litellm.png"),
    ("loki", "/icon-loki.svg"),
    ("metube", "/icon-metube.svg"),
    ("minecraft", "/icon-minecraft.svg"),
    ("mitmproxy", "/icon-mitmproxy.png"),
    ("n8n", "/icon-n8n.png"),
    ("nextcloud", "/icon-nextcloud.svg"),
    ("nzbget", "/icon-nzbget.svg"),
    ("open-webui", "/icon-open-webui.svg"),
    ("pihole", "/icon-pihole.svg"),
    ("pocket-id", "/icon-pocket-id.svg"),
    ("postgres", "/icon-postgres.svg"),
    ("prometheus", "/icon-prometheus.svg"),
    ("proton-mail", "/icon-proton-mail.svg"),
    ("prowlarr", "/icon-prowlarr.svg"),
    ("qbittorrent", "/icon-qbittorrent.svg"),
    ("radarr", "/icon-radarr.svg"),
    ("recyclarr", "/icon-recyclarr.svg"),
    ("ryot", "/icon-ryot.png"),
    ("seerr", "/icon-seerr.svg"),
    ("shelfmark", "/icon-shelfmark.png"),
    ("shotter", "/icon-shotter.svg"),
    ("sonarr", "/icon-sonarr.svg"),
    ("stirling-pdf", "/icon-stirling-pdf.svg"),
    ("t3code", "/icon-t3code.svg"),
    ("traefik", "/icon-traefik.svg"),
    ("verdaccio", "/icon-verdaccio.png"),
    ("wireguard", "/icon-wireguard.svg"),
    ("yazio", "/icon-yazio.png"),
    ("zot", "/icon-zot.png"),
];
const ICON_ALIAS: &[(&str, &str)] = &[
    ("tv", "jellyfin"),
    ("app-db", "postgres"),
    ("cloudflared", "cloudflare"),
    ("downloads", "gluetun"),
    ("intercept", "mitmproxy"),
    ("logging", "loki"),
    ("monitoring", "grafana"),
    ("proton-bridge", "proton-mail"),
    ("registry", "zot"),
    ("wg-easy", "wireguard"),
];
fn lookup(table: &[(&str, &'static str)], key: &str) -> Option<&'static str> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// `updateGroups()`: module id → `{ label, icon, with? }`, `{}` when the
/// export is missing or does not decode.
type GroupFacts = Vec<(String, J)>;
async fn group_facts(f: &Facts) -> GroupFacts {
    let valid = |v: Option<&Value>| {
        let Some(data) = v.and_then(Value::as_object) else {
            return false;
        };
        match data.get("groups") {
            None => true,
            Some(Value::Object(groups)) => groups.values().all(|g| {
                g.as_object().is_some_and(|g| {
                    g.get("label").is_some_and(Value::is_string)
                        && g.get("icon").is_some_and(Value::is_string)
                        && g.get("with").is_none_or(Value::is_string)
                })
            }),
            Some(_) => false,
        }
    };
    let Some(data) = f.export_ordered("updates.json", &[1.0], valid).await else {
        return Vec::new();
    };
    match field(&data, "groups") {
        Some(J::Obj(groups)) => groups
            .iter()
            .map(|(k, v)| (String::from_utf16_lossy(k), v.clone()))
            .collect(),
        _ => Vec::new(),
    }
}
fn fact(facts: &GroupFacts, id: &str, key: &str) -> Option<String> {
    let (_, g) = facts.iter().find(|(k, _)| k == id)?;
    text(field(g, key))
}
/// `titleCase`.
fn title_case(id: &str) -> String {
    id.split('-')
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(first) => first.to_uppercase().chain(c).collect(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
fn icon_of(name: &str, facts: &GroupFacts) -> Option<String> {
    let key = lookup(ICON_ALIAS, name).unwrap_or(name);
    if let Some(own) = lookup(ICON_FILES, key) {
        return Some(own.to_owned());
    }
    fact(facts, name, "icon").map(|i| format!("/{i}"))
}

/// `logStacks(ctx)`: stack → its containers, in the export's order; `{}`
/// when switches.json is missing or does not decode.
async fn log_stacks(f: &Facts) -> Vec<(String, Vec<String>)> {
    let strings = |v: &Value| v.as_array().is_some_and(|a| a.iter().all(Value::is_string));
    let valid = |v: Option<&Value>| {
        let Some(data) = v.and_then(Value::as_object) else {
            return false;
        };
        data.get("structural").is_none_or(strings)
            && data.get("why").is_none_or(|w| {
                w.as_object()
                    .is_some_and(|w| w.values().all(Value::is_string))
            })
            && data
                .get("stacks")
                .is_none_or(|w| w.as_object().is_some_and(|w| w.values().all(strings)))
    };
    let Some(data) = f.export_ordered("switches.json", &[1.0], valid).await else {
        return Vec::new();
    };
    match field(&data, "stacks") {
        Some(J::Obj(stacks)) => stacks
            .iter()
            .map(|(k, v)| {
                (
                    String::from_utf16_lossy(k),
                    items(Some(v))
                        .iter()
                        .filter_map(|m| text(Some(m)))
                        .collect(),
                )
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// A row as `serviceGroups` takes it: its key, and the container it groups by.
enum Groupable {
    Container(String),
    Manual {
        container: String,
        first: Option<String>,
        engine: bool,
    },
}

/// `serviceGroups(stacks, rows, facts)`.
fn service_groups(stacks: &[(String, Vec<String>)], rows: &[Groupable], facts: &GroupFacts) -> J {
    let mut owner: Vec<(String, String)> = Vec::new();
    for (stack, members) in stacks {
        for m in members {
            match owner.iter_mut().find(|(c, _)| c == m) {
                Some(held) => held.1 = stack.clone(),
                None => owner.push((m.clone(), stack.clone())),
            }
        }
    }
    let key_of = |container: &str| -> String {
        let k = owner
            .iter()
            .find(|(c, _)| c == container)
            .map_or(container, |(_, s)| s.as_str());
        lookup(FOLD, k)
            .map(str::to_owned)
            .or_else(|| fact(facts, k, "with"))
            .unwrap_or_else(|| k.to_owned())
    };
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for r in rows {
        let (id, key) = match r {
            Groupable::Container(c) => (key_of(c), format!("c:{c}")),
            Groupable::Manual {
                container,
                first,
                engine,
            } => {
                let id = match first {
                    Some(built) => key_of(built),
                    None if *engine => "daedalus".to_owned(),
                    None => key_of(container),
                };
                (id, format!("m:{container}"))
            }
        };
        match groups.iter_mut().find(|(g, _)| *g == id) {
            Some((_, members)) => members.push(key),
            None => groups.push((id, vec![key])),
        }
    }
    J::Arr(
        groups
            .into_iter()
            .map(|(id, members)| {
                let label = lookup(LABELS, &id)
                    .map(str::to_owned)
                    .or_else(|| fact(facts, &id, "label"))
                    .unwrap_or_else(|| title_case(&id));
                let icon = icon_of(&id, facts)
                    .or_else(|| members.iter().find_map(|m| icon_of(&m[2..], facts)));
                o(vec![
                    ("id", s(&id)),
                    ("label", s(&label)),
                    ("icon", icon.as_deref().map_or(NULL, s)),
                    ("members", J::Arr(members.iter().map(|m| s(m)).collect())),
                ])
            })
            .collect(),
    )
}

/// `readQueue(ctx)`: the store's queue, or the tab fails (`QueueMoving`).
async fn queue() -> Load {
    let raw = machines::call(ApiRequest::UpdatesQueueRead)
        .await?
        .map_err(|_| OpError::Failed)?;
    let snap: Value = serde_json::from_str(raw.get()).map_err(|_| OpError::Failed)?;
    if snap["owner"] != "rust" || snap["paused"] != false {
        return Err(OpError::Failed);
    }
    let parsed =
        reports::parse(snap["queue"].as_str().ok_or(OpError::Failed)?).ok_or(OpError::Failed)?;
    let valid = |row: &J| {
        ["container", "tag", "typed"]
            .iter()
            .all(|k| matches!(field(row, k), Some(J::Str(_))))
            && ["toTag", "ceremony"]
                .iter()
                .all(|k| matches!(field(row, k), Some(J::Null | J::Str(_))))
            && matches!(field(row, "lockstep"), Some(J::Arr(v)) if v.iter().all(|s| matches!(s, J::Str(_))))
    };
    match &parsed {
        J::Arr(v) if v.iter().all(valid) => Ok(parsed),
        _ => Err(OpError::Failed),
    }
}

/// `site.nixos` from `siteIdentity()`, the empty facts when the export is
/// missing.
async fn nixos(f: &Facts) -> J {
    let site = f.site().await;
    let nix = site.as_ref().and_then(|v| v.get("nixos"));
    let str_of = |k: &str| {
        s(nix
            .and_then(|n| n.get(k))
            .and_then(Value::as_str)
            .unwrap_or(""))
    };
    o(vec![
        ("version", str_of("version")),
        ("release", str_of("release")),
        ("codeName", str_of("codeName")),
        (
            "revision",
            nix.and_then(|n| n.get("revision"))
                .and_then(Value::as_str)
                .map_or(NULL, s),
        ),
        ("kernel", str_of("kernel")),
        ("stateVersion", str_of("stateVersion")),
    ])
}

/// `loadUpdates`.
pub(super) async fn load(f: &Facts) -> Load {
    let rows = rows(f, None)?;
    let manual = parse(&deploy::manual_rows_json())?;
    let status = answer(f, super::super::mcp::browser::image_status_entry).await?;
    let engine_status = answer(f, super::super::mcp::browser::engine_status_entry).await?;
    let engine = super::with(parse(&pending::engine_board())?, "status", engine_status);
    let stacks = log_stacks(f).await;
    let queue = queue().await?;
    let facts = group_facts(f).await;
    let row_items = items(Some(&rows));
    let manual_items = items(Some(&manual));
    let mut checked: Vec<J> = row_items
        .iter()
        .chain(manual_items)
        .filter_map(|r| match field(r, "freshness") {
            Some(fr @ J::Obj(_)) => field(fr, "checkedAt").cloned(),
            _ => None,
        })
        .collect();
    // `checked.sort()`: by each value's string.
    let key = |v: &J| -> Vec<u16> {
        match v {
            J::Str(u) => u.clone(),
            other => reports::stringify(Some(other)).encode_utf16().collect(),
        }
    };
    checked.sort_by_key(key);
    let groupable: Vec<Groupable> = row_items
        .iter()
        .filter_map(|r| text(field(r, "container")).map(Groupable::Container))
        .chain(manual_items.iter().filter_map(|r| {
            Some(Groupable::Manual {
                container: text(field(r, "container"))?,
                first: items(field(r, "containers"))
                    .first()
                    .and_then(|c| text(Some(c))),
                engine: field(r, "pinnedIn")
                    .and_then(|p| text(field(p, "repo")))
                    .as_deref()
                    == Some("engine"),
            })
        }))
        .collect();
    let behind = row_items
        .iter()
        .filter(|r| {
            matches!(
                text(field(r, "verdict")).as_deref(),
                Some("tag-moved" | "newer-tag")
            )
        })
        .count();
    Ok(o(vec![
        ("rows", rows.clone()),
        ("manual", manual.clone()),
        ("groups", service_groups(&stacks, &groupable, &facts)),
        ("behind", n(behind as f64)),
        ("checkedAt", checked.last().cloned().unwrap_or(NULL)),
        ("probeMissing", b(checked.is_empty())),
        ("status", status),
        ("queue", queue),
        ("engine", engine),
        ("nixos", nixos(f).await),
    ]))
}

#[cfg(test)]
pub(super) mod tests_api {
    use super::*;
    pub(in super::super) fn verdict(f: &J) -> &'static str {
        super::verdict(f)
    }
    pub(in super::super) fn title_case(id: &str) -> String {
        super::title_case(id)
    }
    pub(in super::super) struct Rows(Vec<Groupable>);
    /// `(kind, container, first built container, engine)`.
    pub(in super::super) fn rows(rows: &[(&str, &str, Option<&str>, bool)]) -> Rows {
        Rows(
            rows.iter()
                .map(|(kind, c, first, engine)| match *kind {
                    "c" => Groupable::Container((*c).to_owned()),
                    _ => Groupable::Manual {
                        container: (*c).to_owned(),
                        first: first.map(str::to_owned),
                        engine: *engine,
                    },
                })
                .collect(),
        )
    }
    pub(in super::super) fn groups(
        stacks: &[(String, Vec<String>)],
        rows: &Rows,
        facts: &GroupFacts,
    ) -> J {
        service_groups(stacks, &rows.0, facts)
    }
}
