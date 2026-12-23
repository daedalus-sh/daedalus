//! When each service's data was last copied (7.7): the newest snapshot of the
//! dataset that holds it, and the newest one on its mirror. Where the data is
//! comes from the host's `copies` export (nix/lib/manifest/copies.nix), when
//! it was copied from the host snapshot. What nothing copies says so.
use super::host::{self, HostFacts};
use super::operations::{ignored, output, read_bounded, Context, OpError, Reply};
use super::runs::{now, Owner, Ownership};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, future::Future, pin::Pin};

const LIMIT: u64 = 1024 * 1024;
/// Snapshots are taken every hour or day: one older than this was taken by
/// hand, or its timer has stopped.
const OLD: i64 = 2 * 86400;

#[derive(Serialize, Clone, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CopyList {
    pub checked_at: i64,
    pub services: Vec<ServiceCopies>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ServiceCopies {
    pub owner: Owner,
    pub copied: Copied,
    /// The oldest of its places' newest copies: everything it keeps was
    /// copied at least this recently. Null while a place has no copy.
    pub last_at: Option<i64>,
    pub says: String,
    /// Empty when it keeps nothing this host knows of.
    pub places: Vec<Place>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Copied {
    All,
    Some,
    None,
    /// It keeps nothing of its own.
    Nothing,
    /// The host did not say.
    Unknown,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub what: Kept,
    pub paths: Vec<String>,
    pub dataset: Option<String>,
    pub copied: PlaceCopied,
    pub snapshot_at: Option<i64>,
    /// The dataset it is mirrored to, and that copy's newest snapshot.
    pub mirror: Option<String>,
    pub mirror_at: Option<i64>,
    pub says: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Kept {
    Files,
    /// The large collections: films, books, photos, shared files.
    Library,
    Database,
    Objects,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum PlaceCopied {
    /// Snapshots, and a second copy in another pool.
    Mirrored,
    /// Snapshots on the same disks alone.
    Snapshots,
    /// The newest copy is old: nothing keeps it up to date.
    Old,
    No,
    Unknown,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Export {
    domain: String,
    schema_version: u32,
    data: Kepts,
}
#[derive(Deserialize)]
struct Kepts {
    services: BTreeMap<String, Vec<Held>>,
}
#[derive(Deserialize)]
struct Held {
    what: Kept,
    dataset: Option<String>,
    paths: Vec<String>,
}

fn place(held: &Held, facts: Option<&HostFacts>, now: i64) -> Place {
    let name = held.dataset.as_deref();
    let dataset = name.and_then(|n| facts?.datasets.iter().find(|d| d.name == n));
    let pair = name.and_then(|n| facts?.replication.iter().find(|p| p.source == n));
    let snapshot_at = dataset.and_then(|d| d.latest_at);
    let mirror_at = pair.and_then(|p| p.target_at);
    let fresh = |at: Option<i64>| at.is_some_and(|at| now - at <= OLD);
    let copied = match name {
        // Outside any dataset there is nothing to snapshot.
        None => PlaceCopied::No,
        Some(_) if dataset.is_none() => PlaceCopied::Unknown,
        Some(_) if fresh(mirror_at) => PlaceCopied::Mirrored,
        Some(_) if fresh(snapshot_at) => PlaceCopied::Snapshots,
        Some(_) if snapshot_at.or(mirror_at).is_some() => PlaceCopied::Old,
        Some(_) => PlaceCopied::No,
    };
    let says = match (copied, pair) {
        (PlaceCopied::Mirrored, Some(p)) => {
            format!("Snapshots, and a second copy in {}.", p.target)
        }
        (PlaceCopied::Snapshots, Some(p)) => format!(
            "Snapshots on the same disks. The second copy in {} is behind.",
            p.target
        ),
        (PlaceCopied::Mirrored | PlaceCopied::Snapshots, None) => {
            "Snapshots on the same disks, no second copy.".into()
        }
        (PlaceCopied::Old, _) => "Nothing copies it now: its newest copy is old.".into(),
        (PlaceCopied::No, _) => "Not copied.".into(),
        (PlaceCopied::Unknown, _) => "This server did not say when it was copied.".into(),
    };
    Place {
        what: held.what,
        paths: held.paths.clone(),
        dataset: held.dataset.clone(),
        copied,
        snapshot_at,
        mirror: pair.map(|p| p.target.clone()),
        mirror_at,
        says,
    }
}

fn service(owner: Owner, held: &[Held], facts: Option<&HostFacts>, now: i64) -> ServiceCopies {
    let places: Vec<Place> = held.iter().map(|h| place(h, facts, now)).collect();
    let is = |p: &Place| matches!(p.copied, PlaceCopied::Mirrored | PlaceCopied::Snapshots);
    let copied = if places.is_empty() {
        Copied::Nothing
    } else if places.iter().any(|p| p.copied == PlaceCopied::Unknown) {
        Copied::Unknown
    } else if places.iter().all(is) {
        Copied::All
    } else if places.iter().any(is) {
        Copied::Some
    } else {
        Copied::None
    };
    let newest: Option<Vec<i64>> = places
        .iter()
        .map(|p| p.snapshot_at.max(p.mirror_at))
        .collect();
    let says = match copied {
        Copied::All if places.iter().all(|p| p.copied == PlaceCopied::Mirrored) => {
            "Everything it keeps has snapshots and a second copy.".into()
        }
        Copied::All => "Everything it keeps has snapshots, not all of it a second copy.".into(),
        Copied::Some => {
            let bare: Vec<&str> = places
                .iter()
                .filter(|p| !is(p))
                .flat_map(|p| p.paths.iter().map(String::as_str))
                .collect();
            format!("Not copied: {}.", bare.join(", "))
        }
        Copied::None => "Nothing it keeps is copied.".into(),
        Copied::Nothing => "It keeps no data of its own here.".into(),
        Copied::Unknown => "This server did not say when it was copied.".into(),
    };
    ServiceCopies {
        owner,
        copied,
        last_at: newest.and_then(|all| all.into_iter().min()),
        says,
        places,
    }
}

fn join(kept: &Kepts, own: &Ownership, facts: Option<&HostFacts>, now: i64) -> CopyList {
    let mut services: Vec<ServiceCopies> = kept
        .services
        .iter()
        .filter_map(|(owner, held)| Some(service(own.named(owner)?, held, facts, now)))
        .collect();
    services.sort_by(|a, b| a.owner.cmp(&b.owner));
    CopyList {
        checked_at: now,
        services,
    }
}

pub(super) async fn list(ctx: &Context) -> Result<CopyList, OpError> {
    let path = ctx.export.as_ref().ok_or(OpError::Unavailable)?;
    let bytes = read_bounded(&path.join("copies.json"), LIMIT)
        .await
        .ok_or(OpError::Unavailable)?;
    let kept = parse(&bytes).ok_or(OpError::Failed)?;
    let own = Ownership::read(ctx).await.ok_or(OpError::Unavailable)?;
    Ok(join(&kept, &own, host::facts().await.as_ref(), now()))
}
fn parse(bytes: &[u8]) -> Option<Kepts> {
    let export: Export = serde_json::from_slice(bytes).ok()?;
    (export.domain == "copies" && export.schema_version == 1).then_some(export.data)
}

pub(super) fn list_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(async move {
        ignored(input);
        output(&list(ctx).await?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::web::runs::tests::ownership;
    use serde_json::json;

    const NOW: i64 = 1_700_000_000;

    fn facts() -> HostFacts {
        serde_json::from_value(json!({
            "datasets": [
                {"name": "tank/state", "latestAt": NOW - 600, "snapshots": 39},
                {"name": "tank/media", "latestAt": null, "snapshots": 0},
                {"name": "tank/root", "latestAt": NOW - 90 * 86400, "snapshots": 7},
                {"name": "tank/photos", "latestAt": NOW - 3600, "snapshots": 30},
            ],
            "replication": [
                {"source": "tank/state", "target": "pond/state", "sourceAt": NOW - 600,
                 "targetAt": NOW - 2400, "lagSeconds": 1800},
            ],
        }))
        .unwrap()
    }
    fn read(services: Value, facts: Option<&HostFacts>) -> Vec<ServiceCopies> {
        let kept = parse(
            &serde_json::to_vec(&json!({"daedalusExport": 1, "domain": "copies",
                "schemaVersion": 1, "data": {"services": services}}))
            .unwrap(),
        )
        .unwrap();
        join(&kept, &ownership(), facts, NOW).services
    }
    fn held(what: &str, dataset: Option<&str>, path: &str) -> Value {
        json!({"what": what, "dataset": dataset, "paths": [path]})
    }

    #[test]
    fn each_service_says_when_everything_it_keeps_was_copied() {
        let rows = read(
            json!({
                "module:web": [
                    held("database", Some("tank/state"), "/srv/state/db"),
                    held("library", Some("tank/photos"), "/media/photos"),
                ],
                "app:notes": [held("database", Some("tank/state"), "/srv/state/db")],
                "module:chat": [],
            }),
            Some(&facts()),
        );
        let of = |id: &str| rows.iter().find(|r| r.owner.id == id).unwrap();
        let web = of("web");
        assert_eq!(web.owner.name, "Web");
        assert_eq!(web.copied, Copied::All);
        // The library's snapshot is the older of the two.
        assert_eq!(web.last_at, Some(NOW - 3600));
        assert_eq!(
            web.says,
            "Everything it keeps has snapshots, not all of it a second copy."
        );
        let db = &web.places[0];
        assert_eq!(db.copied, PlaceCopied::Mirrored);
        assert_eq!(db.mirror.as_deref(), Some("pond/state"));
        assert_eq!(
            (db.snapshot_at, db.mirror_at),
            (Some(NOW - 600), Some(NOW - 2400))
        );
        assert_eq!(web.places[1].copied, PlaceCopied::Snapshots);
        assert_eq!(
            of("notes").says,
            "Everything it keeps has snapshots and a second copy."
        );
        let chat = of("chat");
        assert_eq!((chat.copied, chat.last_at), (Copied::Nothing, None));
    }

    #[test]
    fn what_nothing_copies_is_said() {
        let rows = read(
            json!({
                "module:web": [
                    held("files", Some("tank/state"), "/srv/state/web"),
                    held("library", Some("tank/media"), "/media/films"),
                ],
                "module:chat": [held("files", Some("tank/root"), "/var/lib/chat")],
                "daedalus": [held("files", None, "/boot")],
            }),
            Some(&facts()),
        );
        let of = |id: &str| rows.iter().find(|r| r.owner.id == id).unwrap();
        assert_eq!(of("web").copied, Copied::Some);
        assert_eq!(of("web").says, "Not copied: /media/films.");
        assert_eq!(of("web").last_at, None);
        // A snapshot somebody took by hand months ago is no backup.
        assert_eq!(of("chat").copied, Copied::None);
        assert_eq!(of("chat").places[0].copied, PlaceCopied::Old);
        assert_eq!(of("chat").last_at, Some(NOW - 90 * 86400));
        assert_eq!(of("daedalus").places[0].copied, PlaceCopied::No);
    }

    #[test]
    fn a_mirror_that_stopped_is_not_a_second_copy() {
        let mut facts = facts();
        facts.replication[0].target_at = Some(NOW - 5 * 86400);
        let rows = read(
            json!({"module:web": [held("files", Some("tank/state"), "/srv/state/web")]}),
            Some(&facts),
        );
        assert_eq!(rows[0].places[0].copied, PlaceCopied::Snapshots);
        assert!(rows[0].places[0].says.contains("is behind"));
    }

    #[test]
    fn without_the_hosts_reading_nothing_is_claimed() {
        let rows = read(
            json!({"module:web": [held("files", Some("tank/state"), "/srv/state/web")]}),
            None,
        );
        assert_eq!(rows[0].copied, Copied::Unknown);
        assert_eq!(rows[0].last_at, None);
    }
}
