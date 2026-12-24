//! The local parts of loadUpdates. One export and one probe are used
//! for both kinds of rows. A label never selects a feed destination.
use super::*;
use crate::service::web::feeds;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

pub(super) fn curated(name: &str) -> bool {
    static NAMES: LazyLock<Vec<&str>> =
        LazyLock::new(daedalus_queries::release::curated_containers);
    NAMES.binary_search(&name).is_ok()
}

#[derive(Default)]
pub(in crate::service::web) struct Labels {
    rows: BTreeMap<String, feeds::Labels>,
    github: BTreeSet<String>,
    /// The containers whose notes the box's own modules declare beside
    /// themselves (`/export/updates.json` `releases` that say `container`).
    declared: BTreeSet<String>,
}

pub(in crate::service::web) fn labels(v: Option<&Value>) -> Option<Labels> {
    static GITHUB: LazyLock<regex_automata::meta::Regex> = LazyLock::new(|| {
        regex_automata::meta::Regex::new(r"^https?://github\.com/[^/]+/[^/#?]+?(?:\.git)?/?$")
            .expect("image label binding")
    });
    let rows = feeds::decode_labels(v)?;
    let github = v?
        .as_object()?
        .iter()
        .filter(|(_, row)| {
            row["source"]
                .as_str()
                .is_some_and(|s| GITHUB.is_match(s.as_bytes()))
        })
        .map(|(k, _)| k.clone())
        .collect();
    Some(Labels {
        rows,
        github,
        declared: BTreeSet::new(),
    })
}

/// The box's module-declared container bindings (selection.nix `releases`):
/// the engine's reviewed list names no stack outside its catalog.
fn declared() -> BTreeSet<String> {
    let Some(doc) = files::snapshot(files::export("updates.json"), &[1.0]) else {
        return BTreeSet::new();
    };
    let Some(OJson::Object(releases)) = doc.get("releases") else {
        return BTreeSet::new();
    };
    releases
        .iter()
        .filter(|(_, b)| matches!(b.get("container"), Some(OJson::Bool(true))))
        .map(|(id, _)| id.clone())
        .collect()
}

fn field(v: &OJson, k: &str) -> OJson {
    v.get(k).cloned().unwrap_or(OJson::Null)
}

fn image(
    id: &str,
    running: OJson,
    pin: &OJson,
    target: OJson,
    verdict: &str,
    candidates: &OJson,
    notes: bool,
) -> OJson {
    let newer = match candidates.get("candidates") {
        Some(OJson::Array(a)) => a.iter().take(5).cloned().collect(),
        _ => vec![],
    };
    OJson::obj(vec![
        ("container", OJson::str(id)),
        ("running", running),
        ("tag", field(pin, "tag")),
        ("target", target),
        ("verdict", OJson::str(verdict)),
        ("newer", OJson::Array(newer)),
        ("updatable", field(pin, "updatable")),
        ("ceremony", field(pin, "ceremony")),
        ("majorCeremony", field(pin, "majorCeremony")),
        ("movesWith", field(pin, "lockstep")),
        ("hasChangelog", OJson::Bool(notes)),
    ])
}

fn behind(
    pins: &Pins,
    manual: &Pins,
    versions: &feeds::Images,
    labels: &Labels,
    probe: Option<&[(String, OJson)]>,
) -> (Option<String>, Vec<OJson>) {
    let mut checked: Option<String> = None;
    let mut observe = |v: &OJson| {
        if let Some(t) = text(v, "checkedAt") {
            if checked
                .as_ref()
                .is_none_or(|a| a.encode_utf16().cmp(t.encode_utf16()).is_lt())
            {
                checked = Some(t.to_owned());
            }
        }
    };
    let mut rows = Vec::new();
    for (id, pin) in pins {
        let f = image_freshness(id, probe, pins, pin);
        observe(&f);
        let verdict = verdict(&f);
        let target = match verdict {
            "tag-moved" => field(pin, "tag"),
            "newer-tag" => field(&f, "newerTag"),
            _ => continue,
        };
        let running = feeds::image_version(versions, &labels.rows, id)
            .0
            .map_or(OJson::Null, OJson::str);
        let notes = curated(id) || labels.declared.contains(id) || labels.github.contains(id);
        rows.push((
            rank(verdict),
            id,
            image(id, running, pin, target, verdict, &f, notes),
        ));
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| locale_compare(a.1, b.1)));
    let mut images: Vec<_> = rows.into_iter().map(|(_, _, v)| v).collect();
    // Node concatenates the two already-sorted groups, containers first.
    for row in manual_from(pins, manual, probe) {
        if let Some(f) = row.get("freshness") {
            observe(f)
        }
        let Some(verdict @ ("tag-moved" | "newer-tag")) = text(&row, "verdict") else {
            continue;
        };
        images.push(image(
            text(&row, "container").unwrap_or_default(),
            field(&field(&row, "running"), "version"),
            &row,
            field(&row, "target"),
            verdict,
            &row,
            matches!(row.get("hasNotes"), Some(OJson::Bool(true))),
        ));
    }
    (checked, images)
}

pub(in crate::service::web) fn read(mut labels: Labels) -> (Option<String>, Vec<OJson>, OJson) {
    labels.declared = declared();
    let (pins, manual, versions) = images();
    let (checked, images) = behind(&pins, &manual, &versions, &labels, freshness().as_deref());
    (checked, images, engine())
}

/// The repo facts' engine lock (decoded, `repoFacts().data.engine`), the
/// engine's clone (`workspaceFor(ENGINE_REPO)`), each null when absent or
/// stale, and the committed site's `developer.engineOverride`.
fn engine_reads() -> (Option<OJson>, Option<OJson>, bool) {
    const LOCK: Shape = &[
        ("rev", F::S),
        ("lastModified", F::Ons),
        ("type", F::OS("")),
        ("url", F::Ons),
        ("ref", F::Ons),
    ];
    let repo = files::read_snapshot(
        files::path("DAEDALUS_DEPLOY_REPO_FACTS"),
        &[7., 8.],
        Some(15 * 60_000),
        |doc| {
            repo_revision(doc)?;
            files::obj(doc.get("engine")?, LOCK)
        },
    );
    let workspaces = files::read_snapshot(
        files::path("DAEDALUS_DEPLOY_WORKSPACES"),
        &[1.],
        Some(90 * 60_000),
        |doc| {
            let (_, rows) = files::decode_workspaces(doc)?;
            rows.into_iter().find(|row| {
                text(row, "remote").is_some_and(|s| s.eq_ignore_ascii_case(daedalus_names::REPO))
            })
        },
    );
    let enabled = files::path("DAEDALUS_CONTROLLER_SITE")
        .and_then(|p| files::json(&p.join("site.json")))
        .map(|doc| doc.value())
        .is_some_and(|doc| {
            daedalus_controller_core::render::decodes(&doc)
                && doc["developer"]["engineOverride"] == true
        });
    (
        repo.data.filter(|_| !repo.stale),
        workspaces.data.filter(|_| !workspaces.stale),
        enabled,
    )
}

/// The newest release, on a server that follows releases (nix
/// `fleet.daedalus.follow`); None on one that follows `main`.
fn engine_release() -> Option<Newest> {
    if std::env::var("DAEDALUS_ENGINE_FOLLOW").as_deref() != Ok("releases") {
        return None;
    }
    // Three days, as the registries' answers beside it.
    let read = files::read_snapshot(
        files::path("DAEDALUS_ENGINE_RELEASE"),
        &[1.],
        Some(3 * 86_400_000),
        |doc| match doc.get("newest")? {
            OJson::Null => Some(OJson::Null),
            newest => files::obj(
                newest,
                &[("tag", F::S), ("build", F::S), ("release", F::Ons)],
            ),
        },
    );
    Some(Newest {
        at: read.generated_at,
        release: read.data.filter(|_| !read.stale),
    })
}

/// What the daily look at the release feed wrote (host/engine-release.sh).
struct Newest {
    /// When it was asked.
    at: Option<String>,
    /// `{tag, build, release}`, Null when nothing was newer, None when nobody
    /// asked or it was too long ago.
    release: Option<OJson>,
}

impl Newest {
    /// The release that would be installed: newer than the build that runs,
    /// which may have moved since the feed was asked.
    fn ahead(&self) -> Option<&OJson> {
        let newest = self.release.as_ref()?;
        let build = semver::Version::parse(text(newest, "build")?).ok()?;
        (build > semver::Version::parse(env!("CARGO_PKG_VERSION")).ok()?).then_some(newest)
    }

    fn verdict(&self) -> &'static str {
        match &self.release {
            None => "unknown",
            Some(_) if self.ahead().is_some() => "released",
            Some(_) => "current",
        }
    }
}

fn engine() -> OJson {
    let (lock, clone, enabled) = engine_reads();
    engine_facts(
        lock.as_ref().and_then(|l| text(l, "rev")),
        clone.as_ref(),
        enabled,
        engine_release().as_ref(),
    )
}

/// `loadEngine` but its status, as compact JSON `{ pinned, clone, verdict,
/// override, follow, release, checkedAt }`: Server › Updates (web/boards/system.rs).
pub(in crate::service::web) fn engine_board() -> String {
    let (lock, clone, enabled) = engine_reads();
    let newest = engine_release();
    let facts = engine_facts(
        lock.as_ref().and_then(|l| text(l, "rev")),
        clone.as_ref(),
        enabled,
        newest.as_ref(),
    );
    OJson::obj(vec![
        ("pinned", lock.unwrap_or(OJson::Null)),
        ("clone", clone.unwrap_or(OJson::Null)),
        ("verdict", field(&facts, "verdict")),
        ("override", OJson::Bool(enabled)),
        (
            "follow",
            OJson::str(if newest.is_some() { "releases" } else { "main" }),
        ),
        (
            "release",
            newest
                .as_ref()
                .and_then(Newest::ahead)
                .cloned()
                .unwrap_or(OJson::Null),
        ),
        (
            "checkedAt",
            newest.and_then(|n| n.at).map_or(OJson::Null, OJson::str),
        ),
    ])
    .compact()
}

fn engine_facts(
    pin: Option<&str>,
    clone: Option<&OJson>,
    enabled: bool,
    newest: Option<&Newest>,
) -> OJson {
    let behind = clone.map_or(OJson::Null, |w| field(w, "behind"));
    let verdict = match newest {
        Some(newest) => newest.verdict(),
        None => match (pin, clone.and_then(|w| text(w, "head"))) {
            (Some(_), Some(_)) if behind.value().as_f64().is_some_and(|n| n > 0.) => {
                "behind-origin"
            }
            (Some(rev), Some(head)) if !rev.starts_with(head) => "unpinned",
            (Some(_), Some(_)) => "current",
            _ => "unknown",
        },
    };
    OJson::obj(vec![
        ("verdict", OJson::str(verdict)),
        (
            "pinned",
            pin.map_or(OJson::Null, |r| {
                OJson::str(r.chars().take(12).collect::<String>())
            }),
        ),
        ("behindOrigin", behind),
        ("override", OJson::Bool(enabled)),
    ])
}

// repoFacts drops the entire snapshot on a malformed sibling field. Check
// those shapes too before attributing any release to this generation.
fn repo_revision(doc: &OJson) -> Option<OJson> {
    const COMMIT: Shape = &[
        ("rev", F::S),
        ("subject", F::OS("")),
        ("committedAt", F::OS("")),
    ];
    const FILE: Shape = &[
        (
            "status",
            F::OL(
                &[
                    "absent",
                    "untracked",
                    "staged",
                    "modified",
                    "clean",
                    "unversioned",
                ],
                "absent",
            ),
        ),
        ("sha256", F::Ons),
    ];
    const RECORD: Shape = &[("setAt", F::S), ("actor", F::OS("")), ("rev", F::OS(""))];
    const CHANGE: Shape = &[("rev", F::S), ("committedAt", F::S), ("subject", F::S)];
    fn members(v: Option<&OJson>) -> Option<&[(String, OJson)]> {
        match v {
            None => Some(&[]),
            Some(OJson::Object(pairs)) => Some(pairs),
            _ => None,
        }
    }
    let numbers = |v: &OJson, keys: &[&str]| {
        keys.iter()
            .all(|k| v.get(k).is_none_or(|n| n.value().is_number()))
    };
    files::obj(
        doc,
        &[("path", F::OS("")), ("remote", F::Ons), ("branch", F::Ons)],
    )?;
    for key in ["head", "lastApply"] {
        if let Some(v) = doc.get(key).filter(|v| !matches!(v, OJson::Null)) {
            files::obj(v, COMMIT)?;
        }
    }
    if let Some(v) = doc.get("tree") {
        if !matches!(v, OJson::Object(_)) || !numbers(v, &["modified", "untracked"]) {
            return None;
        }
    }
    if let Some(v) = doc.get("upstream").filter(|v| !matches!(v, OJson::Null)) {
        text(v, "ref")?;
        numbers(v, &["ahead", "behind"]).then_some(())?;
    }
    if let Some(v) = doc.get("site") {
        files::obj(
            v,
            &[
                ("path", F::OS("")),
                ("exists", F::OB(false)),
                ("toplevel", F::Ons),
                ("inThisRepo", F::OB(false)),
            ],
        )?;
        if let Some(dir) = v.get("files") {
            if !matches!(dir, OJson::Object(_)) {
                return None;
            }
            for key in [
                "site.json",
                "apps.json",
                "README.md",
                "daedalus.json",
                "nodes.json",
            ] {
                if let Some(file) = dir.get(key) {
                    files::obj(file, FILE)?;
                }
            }
        }
        for (_, app) in members(v.get("appSecrets"))? {
            for (_, metadata) in members(Some(app))? {
                files::obj(metadata, RECORD)?;
            }
        }
    }
    for (_, p) in members(doc.get("localPins"))? {
        files::obj(
            p,
            &[
                ("path", F::S),
                ("version", F::S),
                ("sources", F::Oas),
                ("state", F::L(&["read", "unread", "unaskable", "no-since"])),
                ("commits", F::Oao(CHANGE)),
            ],
        )?;
        if let Some(s) = p.get("since").filter(|v| !matches!(v, OJson::Null)) {
            files::obj(s, &[("rev", F::S), ("committedAt", F::S)])?;
        }
    }
    let pin = doc.get("engine")?;
    files::obj(
        pin,
        &[
            ("rev", F::S),
            ("lastModified", F::Ons),
            ("type", F::OS("")),
            ("url", F::Ons),
            ("ref", F::Ons),
        ],
    )?;
    pin.get("rev").cloned()
}

/// `releaseSourceFor(container) !== null` for a pinned container, as the
/// pending list decides `hasChangelog` (web/boards/system.rs `updateRows`).
pub(in crate::service::web) fn has_notes(labels_doc: Option<&Value>, id: &str) -> bool {
    let github = labels(labels_doc).is_some_and(|l| l.github.contains(id));
    curated(id) || declared().contains(id) || github
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn obj(v: Value) -> OJson {
        OJson::from(&v)
    }
    #[test]
    fn containers_then_manual_use_the_same_probe_and_reviewed_sources() {
        let pin = |tag: &str| {
            files::obj(&obj(json!({"image":"i","repo":"r","tag":tag,"digest":"old","lockstep":["other"],"ceremony":"typed"})),PIN).unwrap()
        };
        let pins = vec![
            ("a".into(), pin("1.2")),
            ("z".into(), pin("rolling")),
            ("current".into(), pin("stable")),
        ];
        let base = |first: &str| {
            files::obj(&obj(json!({"image":"i","repo":"r","tag":"base","digest":"old","version":"abc123456","branch":"main","pinnedIn":{"repo":"engine","path":"nix"},"containers":[first]})),MANUAL).unwrap()
        };
        let manual = vec![
            ("base".into(), base("factorio")),
            ("third".into(), base("z")),
        ];
        let f = |name: &str, tag: &str, digest: &str, when: &str| {
            (
                name.to_string(),
                files::obj(
                    &obj(json!({
                        "image":name,"tag":tag,"pinnedDigest":"old","remoteDigest":digest,
                        "moved":false,"remoteCreated":null,"error":null,"checkedAt":when,
                        "candidates":["2","1.2","0","x","y","z"]
                    })),
                    FRESHNESS,
                )
                .unwrap(),
            )
        };
        let probe = vec![
            f("a", "1.2", "old", "1"),
            f("z", "rolling", "new", "2"),
            f("current", "stable", "old", "9"),
            f("base", "base", "new", "3"),
            f("third", "base", "new", "4"),
        ];
        let mut versions = feeds::Images::default();
        versions.tags.insert("a".into(), "v1.2".into());
        let labels=labels(Some(&json!({"a":{"configVersion":"1.2.3","source":"https://github.com/owner/project/issues"},"z":{"version":"v3.1.2","source":"https://github.com/a/b.git/"}}))).unwrap();
        let (when, rows) = behind(&pins, &manual, &versions, &labels, Some(&probe));
        assert_eq!(when.as_deref(), Some("9"));
        assert_eq!(rows.len(), 4);
        assert_eq!(
            rows[0].compact(),
            r#"{"container":"z","running":"3.1.2","tag":"rolling","target":"rolling","verdict":"tag-moved","newer":["2","1.2","0","x","y"],"updatable":true,"ceremony":"typed","majorCeremony":null,"movesWith":["other"],"hasChangelog":true}"#
        );
        assert_eq!(rows[1].value()["running"], "1.2.3");
        assert_eq!(rows[1].value()["target"], "2");
        assert_eq!(rows[1].value()["hasChangelog"], false);
        assert_eq!(
            rows[2].compact(),
            r#"{"container":"base","running":"abc1234","tag":"base","target":null,"verdict":"tag-moved","newer":[],"updatable":false,"ceremony":null,"majorCeremony":null,"movesWith":[],"hasChangelog":true}"#
        );
        // An unreviewed manual pin cannot borrow the first container's OCI source.
        assert_eq!(rows[3].value()["hasChangelog"], false);
        assert!(!curated("claude-code"));
        assert_eq!(
            behind(&pins, &manual, &versions, &labels, None),
            (None, vec![])
        );
        // A container a box's module declares its notes for has a changelog.
        let mut labels = labels;
        labels.declared.insert("a".into());
        let (_, rows) = behind(&pins, &manual, &versions, &labels, Some(&probe));
        assert_eq!(rows[1].value()["hasChangelog"], true);
    }
    #[test]
    fn engine_distinguishes_the_clone_from_the_origin_and_unpublished_lock() {
        let rev = "0123456789abcdef";
        let doc = obj(json!({"engine":{"rev":rev}}));
        assert_eq!(repo_revision(&doc).unwrap().value(), rev);
        assert!(repo_revision(&obj(json!({"engine":{"rev":rev},"head":{}}))).is_none());
        let clone = obj(json!({"head":"0123456789ab","behind":0}));
        assert_eq!(
            engine_facts(Some(rev), Some(&clone), true, None).compact(),
            r#"{"verdict":"current","pinned":"0123456789ab","behindOrigin":0,"override":true}"#
        );
        assert_eq!(
            engine_facts(None, Some(&clone), false, None).value()["verdict"],
            "unknown"
        );
        assert_eq!(
            engine_facts(Some("other"), Some(&clone), false, None).value()["verdict"],
            "unpinned"
        );
        let clone = obj(json!({"head":"other","behind":2}));
        assert_eq!(
            engine_facts(Some(rev), Some(&clone), false, None).value()["verdict"],
            "behind-origin"
        );
        // A server that follows releases: the clone says nothing of them.
        let said = |release| {
            let newest = Newest { at: None, release };
            engine_facts(Some(rev), Some(&clone), false, Some(&newest)).value()["verdict"].clone()
        };
        let of = |build: &str| Some(obj(json!({"tag":"t","build":build,"release":"9.9"})));
        assert_eq!(said(None), "unknown");
        assert_eq!(said(Some(OJson::Null)), "current");
        assert_eq!(said(of("999.0.0")), "released");
        // The one the feed named is the one that runs by now.
        assert_eq!(said(of(env!("CARGO_PKG_VERSION"))), "current");
    }
}
