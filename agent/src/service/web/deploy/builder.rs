//! `builds.builder_tab` (lib/apps/builder.ts `loadBuilder`): the ledger's
//! sections from the copy, the rest read as Node's container reads them.
//!
//! - The toolchain rows are Server › Updates' manual rows (lib/dashboard/
//!   update-rows.ts `manualRows`): the export's `images.json` pins, each
//!   reconciled against the image-freshness probe's file as
//!   `reconcileFreshness` does. The crate keeps the toolchain's two.
//! - The image-update status is the root verb's file, with a run that ended
//!   unreported read as failed (host/image-update.ts).
//! - The machinery is daedalus-builder-snapshot's file (host/builder-facts.ts).
//! - The refused-signature count is the controller's to fill (`logState:
//!   pending`), as Node leaves it.
//!
//! - The installation and GitHub's `/rate_limit` come through the deploy
//!   reader (reader.rs), which holds a grant of its own: this process never
//!   reads the primary token. Without the reader both read as Node reads
//!   them with no installation file.
//!
//! The MCP pending read shares the reconciled freshness and manual rows.
pub(in super::super) mod pending;
use daedalus_deploy::builder::{self, BuilderFacts, HISTORY_DAYS, HISTORY_ROWS};
use daedalus_deploy::offbox::{locale_compare, OffboxHost};
use daedalus_deploy::ojson::OJson;
use serde_json::Value;

use super::super::operations::{Context, OpError};
use super::files::{self, Shape, F};
use super::reads;
use super::{from_copy, Boxed};

// ── images.json (host/contract/domains/images.ts) ─────────────────────────

const PIN: Shape = &[
    ("image", F::S),
    ("repo", F::S),
    ("tag", F::S),
    ("digest", F::S),
    ("updatable", F::OB(true)),
    ("lockstep", F::Oas),
    ("ceremony", F::Ons),
    ("majorCeremony", F::Ons),
];

const MANUAL: Shape = &[
    ("image", F::NS),
    ("repo", F::NS),
    ("tag", F::NS),
    ("digest", F::NS),
    ("version", F::S),
    ("upstream", F::Ons),
    ("branch", F::Ons),
    ("local", F::OB(false)),
    ("sources", F::Oas),
    ("parts", F::Ors),
    ("containers", F::Oas),
    ("note", F::Ons),
    (
        "pinnedIn",
        F::O(&[("repo", F::L(&["engine", "config"])), ("path", F::S)]),
    ),
    ("updatable", F::OB(false)),
    ("ceremony", F::Ons),
    ("majorCeremony", F::Ons),
];

/// `optional(recordOf(obj(shape)), {})`: the entries in the file's order,
/// None when one fails.
fn record(v: Option<&OJson>, shape: Shape) -> Option<Vec<(String, OJson)>> {
    match v {
        None => Some(Vec::new()),
        Some(OJson::Object(pairs)) => pairs
            .iter()
            .map(|(k, x)| Some((k.clone(), files::obj(x, shape)?)))
            .collect(),
        _ => None,
    }
}

type Pins = Vec<(String, OJson)>;

/// The domain's `pins` and `manual`; both empty when the file is absent or
/// any part fails to decode (Node's fallback).
fn images() -> (Pins, Pins, super::super::feeds::Images) {
    let decoded = files::snapshot(files::export("images.json"), &[2.0]).and_then(|doc| {
        if !matches!(doc, OJson::Object(_)) {
            return None;
        }
        files::field(F::Ors, doc.get("tags"))?;
        Some((
            record(doc.get("pins"), PIN)?,
            record(doc.get("manual"), MANUAL)?,
            super::super::feeds::decode_images(Some(&doc.value()))?,
        ))
    });
    decoded.unwrap_or_default()
}

// ── the freshness probe (lib/dashboard/images.ts) ─────────────────────────

const FRESHNESS: Shape = &[
    ("image", F::S),
    ("tag", F::S),
    ("pinnedDigest", F::S),
    ("remoteDigest", F::NS),
    ("moved", F::B),
    ("remoteCreated", F::NS),
    ("remoteVersion", F::Ons),
    ("newerTag", F::Ons),
    ("candidates", F::Oas),
    ("checkedAt", F::S),
    ("error", F::NS),
    ("stale", F::OB(false)),
    ("unplaced", F::OB(false)),
];

/// Three days: the producer is daily (`FRESHNESS_MAX_AGE_MS`).
const FRESHNESS_MAX_AGE_MS: i64 = 3 * 86_400_000;

/// `cachedFreshness`: the probe's rows, or None when the file is absent,
/// broken or stale.
fn freshness() -> Option<Vec<(String, OJson)>> {
    let snap = files::read_snapshot(
        files::path("DAEDALUS_DEPLOY_IMAGE_FRESHNESS"),
        &[1.0],
        Some(FRESHNESS_MAX_AGE_MS),
        |v| match v {
            OJson::Object(_) => record(Some(v), FRESHNESS).map(OJson::Object),
            _ => None,
        },
    );
    match (snap.data, snap.stale) {
        (Some(OJson::Object(rows)), false) => Some(rows),
        _ => None,
    }
}

fn set(v: &mut OJson, key: &str, value: OJson) {
    if let OJson::Object(pairs) = v {
        if let Some(slot) = pairs.iter_mut().find(|(k, _)| k == key) {
            slot.1 = value;
        }
    }
}

fn text<'a>(v: &'a OJson, key: &str) -> Option<&'a str> {
    files::str_of(v.get(key))
}

fn strings(v: &OJson, key: &str) -> Vec<String> {
    match v.get(key) {
        Some(OJson::Array(items)) => items
            .iter()
            .filter_map(|i| files::str_of(Some(i)).map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

/// `reconcileFreshness`: the probe's row against the pin as it stands now;
/// the keys stay in the row's order.
fn reconcile(mut f: OJson, tag: &str, digest: &str) -> OJson {
    let same_ref = text(&f, "tag") == Some(tag);
    let remote = text(&f, "remoteDigest");
    let moved = same_ref
        && matches!(f.get("error"), Some(OJson::Null))
        && remote.is_some_and(|r| r != digest);
    let candidates = strings(&f, "candidates");
    let at = candidates.iter().position(|c| c == tag);
    let unplaced = !same_ref && at.is_none();
    let newer = if unplaced {
        None
    } else {
        match at {
            Some(0) => None,
            Some(_) => candidates.first().cloned(),
            None => text(&f, "newerTag")
                .filter(|n| *n != tag)
                .map(str::to_owned),
        }
    };
    set(&mut f, "pinnedDigest", OJson::str(digest));
    set(&mut f, "moved", OJson::Bool(moved));
    set(&mut f, "newerTag", newer.map_or(OJson::Null, OJson::str));
    set(&mut f, "stale", OJson::Bool(!same_ref));
    set(&mut f, "unplaced", OJson::Bool(unplaced));
    f
}

/// `imageFreshness(id)`.
fn image_freshness(
    id: &str,
    probe: Option<&[(String, OJson)]>,
    pins: &Pins,
    manual: &OJson,
) -> OJson {
    let Some(raw) = probe
        .and_then(|rows| rows.iter().find(|(k, _)| k == id))
        .map(|(_, v)| v.clone())
    else {
        return OJson::Null;
    };
    if let Some((_, pin)) = pins.iter().find(|(k, _)| k == id) {
        return reconcile(
            raw,
            text(pin, "tag").unwrap_or_default(),
            text(pin, "digest").unwrap_or_default(),
        );
    }
    match (text(manual, "tag"), text(manual, "digest")) {
        (Some(tag), Some(digest)) => reconcile(raw, tag, digest),
        _ => raw,
    }
}

/// `imagePins()` with each pin's `imageFreshness`, in the file's order,
/// as compact JSON `[[id, pin, freshness], …]`: what `updateRows` reads
/// (web/boards/system.rs).
pub(in super::super) fn container_pins() -> String {
    let (pins, _, _) = images();
    let probe = freshness();
    OJson::Array(
        pins.iter()
            .map(|(id, pin)| {
                OJson::Array(vec![
                    OJson::str(id),
                    pin.clone(),
                    image_freshness(id, probe.as_deref(), &pins, pin),
                ])
            })
            .collect(),
    )
    .compact()
}
/// `manualRows()` as compact JSON (web/boards/system.rs).
pub(in super::super) fn manual_rows_json() -> String {
    OJson::Array(manual_rows()).compact()
}

/// `imageFreshness(id)` as compact JSON, `null` when the probe has no row:
/// what a module board's tab carries (web/boards/facts.rs).
pub(in super::super) fn freshness_of(id: &str) -> String {
    let (pins, manual, _) = images();
    let probe = freshness();
    let manual = manual
        .iter()
        .find(|(k, _)| k == id)
        .map_or(OJson::Null, |(_, v)| v.clone());
    image_freshness(id, probe.as_deref(), &pins, &manual).compact()
}

/// The MCP list uses the same decoded pins and the same reconciled probe
/// as the builder. Nix prohibits a shared id between the two pin sets.
pub(in super::super) fn digest_pins(wanted: Option<&str>) -> String {
    let (pins, manual, _) = images();
    let probe = freshness();
    digest_rows(&pins, &manual, probe.as_deref(), wanted).compact()
}

fn digest_rows(
    pins: &Pins,
    manual: &Pins,
    probe: Option<&[(String, OJson)]>,
    wanted: Option<&str>,
) -> OJson {
    OJson::Object(
        manual
            .iter()
            .filter(|(_, p)| text(p, "digest").is_some())
            .chain(pins)
            .filter(|(id, _)| wanted.is_none_or(|name| name == id))
            .map(|(id, p)| {
                (
                    id.clone(),
                    OJson::obj(vec![
                        ("pin", p.clone()),
                        ("freshness", image_freshness(id, probe, pins, p)),
                    ]),
                )
            })
            .collect(),
    )
}

/// `verdictOf`.
fn verdict(f: &OJson) -> &'static str {
    let bool_at = |k| matches!(f.get(k), Some(OJson::Bool(true)));
    if matches!(f, OJson::Null)
        || !matches!(f.get("error"), Some(OJson::Null))
        || bool_at("unplaced")
    {
        "unknown"
    } else if bool_at("moved") {
        "tag-moved"
    } else if text(f, "newerTag").is_some() {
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

/// `manualRows`: every hand-moved pin, behind first, then by name.
fn manual_rows() -> Vec<OJson> {
    let (pins, manual, _) = images();
    let probe = freshness();
    manual_from(&pins, &manual, probe.as_deref())
}

fn manual_from(pins: &Pins, manual: &Pins, probe: Option<&[(String, OJson)]>) -> Vec<OJson> {
    let mut rows: Vec<(&'static str, String, OJson)> = manual
        .iter()
        .map(|(id, pin)| {
            let field = |k: &str| pin.get(k).cloned().unwrap_or(OJson::Null);
            let tag = text(pin, "tag");
            let freshness = if text(pin, "digest").is_none() {
                OJson::Null
            } else {
                image_freshness(id, probe, pins, pin)
            };
            let version = text(pin, "version").unwrap_or_default();
            let branch = text(pin, "branch");
            let shown: String = if branch.is_none() {
                version.to_owned()
            } else {
                version.chars().take(7).collect()
            };
            let verdict = verdict(&freshness);
            let local = matches!(pin.get("local"), Some(OJson::Bool(true)))
                && pin
                    .get("pinnedIn")
                    .and_then(|p| files::str_of(p.get("repo")))
                    == Some("config");
            let has_notes = local
                || text(pin, "upstream").is_some()
                || strings(pin, "containers")
                    .first()
                    .is_some_and(|c| pending::curated(c));
            let updatable =
                matches!(pin.get("updatable"), Some(OJson::Bool(true))) && tag.is_some();
            let target = match (updatable, tag) {
                (true, Some(tag)) if verdict == "tag-moved" => OJson::str(tag),
                (true, Some(_)) => freshness.get("newerTag").cloned().unwrap_or(OJson::Null),
                _ => OJson::Null,
            };
            let candidates = if updatable {
                freshness
                    .get("candidates")
                    .cloned()
                    .unwrap_or(OJson::Array(Vec::new()))
            } else {
                OJson::Array(Vec::new())
            };
            let row = OJson::obj(vec![
                ("kind", OJson::str("manual")),
                ("container", OJson::str(id)),
                ("image", field("image")),
                ("tag", field("tag")),
                ("digest", field("digest")),
                (
                    "running",
                    OJson::obj(vec![
                        ("version", OJson::str(&shown)),
                        ("source", OJson::str("pin")),
                        (
                            "revision",
                            if branch.is_none() {
                                OJson::Null
                            } else {
                                OJson::str(&shown)
                            },
                        ),
                    ]),
                ),
                ("freshness", freshness.clone()),
                ("verdict", OJson::str(verdict)),
                ("hasNotes", OJson::Bool(has_notes)),
                ("target", target),
                ("candidates", candidates),
                ("updatable", OJson::Bool(updatable)),
                ("lockstep", OJson::Array(Vec::new())),
                ("ceremony", field("ceremony")),
                ("majorCeremony", field("majorCeremony")),
                ("pinnedIn", field("pinnedIn")),
                ("parts", field("parts")),
                ("containers", field("containers")),
                ("note", field("note")),
            ]);
            (verdict, id.clone(), row)
        })
        .collect();
    rows.sort_by(|a, b| {
        rank(a.0)
            .cmp(&rank(b.0))
            .then_with(|| locale_compare(&a.1, &b.1))
    });
    rows.into_iter().map(|(_, _, row)| row).collect()
}

// ── the builder snapshot (host/builder-facts.ts) ──────────────────────────

const FACTS: Shape = &[
    (
        "buildkit",
        F::O(&[
            ("version", F::Ons),
            ("reachable", F::OB(false)),
            ("cacheBytes", F::Onn),
            ("reclaimableBytes", F::Onn),
        ]),
    ),
    (
        "storage",
        F::O(&[
            ("dataset", F::OS("")),
            ("mountpoint", F::OS("")),
            ("mounted", F::OB(false)),
            ("usedBytes", F::Onn),
            ("quotaBytes", F::Onn),
        ]),
    ),
    ("mise", F::Oao(&[("app", F::S), ("bytes", F::NN)])),
    ("fence", F::OO(&[("loaded", F::NB)], r#"{"loaded":null}"#)),
    (
        "credential",
        F::OO(&[("wellFormed", F::NB)], r#"{"wellFormed":null}"#),
    ),
    (
        "units",
        F::Oao(&[
            ("unit", F::S),
            ("active", F::OS("unknown")),
            ("sub", F::OS("")),
            ("result", F::Ons),
            ("lastExitAt", F::Ons),
        ]),
    ),
];

/// Written every minute; three intervals is a producer that has stopped.
const FACTS_MAX_AGE_MS: i64 = 3 * 60_000;

/// `readBuilderFacts`: the facts only when current, else why not.
fn machinery() -> OJson {
    let snap = files::read_snapshot(
        files::path("DAEDALUS_DEPLOY_BUILDER_FACTS"),
        &[1.0],
        Some(FACTS_MAX_AGE_MS),
        |v| files::obj(v, FACTS),
    );
    let missing = match (&snap.data, snap.broken, snap.stale) {
        (None, true, _) => Some("broken"),
        (None, false, _) => Some("absent"),
        (Some(_), _, true) => Some("stale"),
        (Some(_), _, false) => None,
    };
    OJson::obj(vec![
        (
            "facts",
            match missing {
                None => snap.data.unwrap_or(OJson::Null),
                Some(_) => OJson::Null,
            },
        ),
        ("missing", missing.map_or(OJson::Null, OJson::str)),
        (
            "generatedAt",
            snap.generated_at.map_or(OJson::Null, OJson::str),
        ),
    ])
}

// ── the handler ───────────────────────────────────────────────────────────

fn failed(error: impl std::fmt::Display) -> OpError {
    tracing::warn!(error = error.to_string(), "builder tab: copy read");
    OpError::Failed
}

/// `builds.builder_tab` (`loadBuilder`): input ignored, as Node's.
pub(in super::super) fn builder_tab_entry(_: &Context, _input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let image_status = reads::verb_status("image-update", files::IMAGE_UPDATE).await;
        let manual = manual_rows();
        let machinery = machinery();
        // As Node: the installation file, and GitHub's `/rate_limit` as the
        // App (free: GitHub does not count it against the budget it reports).
        let (installation, limits) = tokio::task::spawn_blocking(|| {
            let mut host = super::reader::Reader::new();
            (host.owner_installation(), host.gh("/rate_limit", None))
        })
        .await
        .map_err(|_| OpError::Failed)?;
        from_copy(move |copy| {
            let since = chrono::Utc::now().timestamp_millis() - HISTORY_DAYS * 86_400_000;
            let live = copy.ledger.live_builds().map_err(failed)?;
            let history = copy
                .ledger
                .builds_since(since, HISTORY_ROWS)
                .map_err(failed)?;
            let deliveries = copy.ledger.latest_deliveries(5).map_err(failed)?;
            let reported = copy.ledger.reported_builds(10).map_err(failed)?;
            Ok(builder::builder_tab(BuilderFacts {
                apps: copy.apps.iter().map(|a| a.name.clone()).collect(),
                live: &live,
                history: &history,
                manual_rows: &manual,
                image_status,
                machinery,
                rejected_24h: None,
                deliveries: &deliveries,
                installation: &installation,
                rate_limit: (
                    (limits.status != 0).then_some(limits.status),
                    limits.body.as_ref(),
                ),
                reported: &reported,
            }))
        })
        .await
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> OJson {
        serde_json::from_str(s).unwrap()
    }

    fn probe(tag: &str, newer: &str, candidates: &str) -> OJson {
        files::obj(
            &parse(&format!(
                r#"{{"image":"r:{tag}","tag":"{tag}","pinnedDigest":"sha256:a","remoteDigest":"sha256:b","moved":true,"remoteCreated":null,"newerTag":{newer},"candidates":{candidates},"checkedAt":"t","error":null}}"#
            )),
            FRESHNESS,
        )
        .unwrap()
    }

    #[test]
    fn reconcile_keeps_only_what_the_pin_still_makes_true() {
        // Same tag, the remote moved off the pinned digest: moved, top of list.
        let f = reconcile(probe("1.2", "null", r#"["1.2","1.1"]"#), "1.2", "sha256:a");
        assert_eq!(verdict(&f), "tag-moved");
        assert!(matches!(f.get("newerTag"), Some(OJson::Null)));
        // The pin moved to a tag the probe never listed: no claim at all.
        let f = reconcile(
            probe("1.2", r#""1.3""#, r#"["1.3","1.2"]"#),
            "2.0",
            "sha256:c",
        );
        assert_eq!(verdict(&f), "unknown");
        assert!(matches!(f.get("unplaced"), Some(OJson::Bool(true))));
        // A listed older tag: the list's top is the newer one, nothing moved.
        let f = reconcile(
            probe("1.2", "null", r#"["1.3","1.2","1.1"]"#),
            "1.1",
            "sha256:c",
        );
        assert_eq!(verdict(&f), "newer-tag");
        assert_eq!(text(&f, "newerTag"), Some("1.3"));
        assert!(matches!(f.get("stale"), Some(OJson::Bool(true))));
        // The keys stay in the probe's order.
        let keys: Vec<_> = match &f {
            OJson::Object(p) => p.iter().map(|(k, _)| k.as_str()).collect(),
            _ => panic!(),
        };
        assert_eq!(keys, FRESHNESS.iter().map(|(k, _)| *k).collect::<Vec<_>>());
    }

    #[test]
    fn the_facts_decode_with_nodes_defaults() {
        let facts = files::obj(&parse(r#"{"buildkit":{},"storage":{}}"#), FACTS).unwrap();
        assert_eq!(
            facts.compact(),
            r#"{"buildkit":{"version":null,"reachable":false,"cacheBytes":null,"reclaimableBytes":null},"storage":{"dataset":"","mountpoint":"","mounted":false,"usedBytes":null,"quotaBytes":null},"mise":[],"fence":{"loaded":null},"credential":{"wellFormed":null},"units":[]}"#
        );
        // `buildkit` is required, as Node's shape has it.
        assert!(files::obj(&parse(r#"{"storage":{}}"#), FACTS).is_none());
        assert!(files::obj(&parse(r#"{"buildkit":{},"storage":{},"fence":{}}"#), FACTS).is_none());
    }

    #[test]
    fn a_manual_pin_needs_its_where() {
        let pin = r#"{"image":null,"repo":null,"tag":null,"digest":null,"version":"1"}"#;
        assert!(files::obj(&parse(pin), MANUAL).is_none());
        let pin = pin.replace(
            r#""version":"1""#,
            r#""version":"1","pinnedIn":{"repo":"engine","path":"p"}"#,
        );
        let row = files::obj(&parse(&pin), MANUAL).unwrap();
        assert_eq!(
            row.compact(),
            r#"{"image":null,"repo":null,"tag":null,"digest":null,"version":"1","upstream":null,"branch":null,"local":false,"sources":[],"parts":{},"containers":[],"note":null,"pinnedIn":{"repo":"engine","path":"p"},"updatable":false,"ceremony":null,"majorCeremony":null}"#
        );
    }
}
