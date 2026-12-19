//! Fixed feed destinations and version policies shared with Updates, and the
//! bindings a box's own modules declare beside themselves (module.json
//! `updates.releases`, mounted at `DAEDALUS_RELEASES` by controller.nix): the
//! engine's tables name no stack outside its catalog.
use super::{Release, MAX_PAGE};
use daedalus_queries::release::Numeric;
use serde::Deserialize;
use std::io;
#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Format {
    #[default]
    Standard,
    Short,
    Build,
    N8n,
    Torrent,
    Date,
    Hermes,
    /// `CALENDAR_TAG` alone, no title: Lemonade's releases.
    Calendar,
}

/// Where a binding's versions are read when it is not a forge's release
/// list (`ReleaseKind` in `app/src/lib/dashboard/github.ts`).
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Kind {
    #[default]
    Releases,
    /// python.org's release list: CPython cuts no GitHub Releases.
    Python,
    /// A GitHub tag list: a version and a link, never a note.
    Tags,
    /// PostgreSQL's own pages, as the vendor `postgres` query reads them.
    Postgres,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Source {
    pub(super) repo: String,
    #[serde(default)]
    same_major: bool,
    #[serde(default)]
    format: Format,
    /// What precedes the x.y.z version in each tag: a box module names its
    /// own prefix (`tagPrefix`), never a format the engine would have to know.
    tag_prefix: Option<String>,
    /// The notes of the pinned container of this name (a box binding's
    /// `container`); the engine's own say so by the table they are in.
    #[serde(default)]
    container: bool,
    pub(super) branch: Option<String>,
    #[serde(default)]
    pub(super) notes_when_unknown: bool,
    // Some feeds include large asset lists. Reduce the request size there
    // without weakening the response byte limit for every source.
    page_size: Option<usize>,
    #[serde(default)]
    pub(super) kind: Kind,
}

/// python.org's list, one request, every release CPython has published.
pub(super) const PYTHON: &str =
    "https://www.python.org/api/v2/downloads/release/?is_published=true";

pub(super) const GARAGE: &str = "git.deuxfleurs.fr/Deuxfleurs/garage";

// Compile the same module manifests as the existing Updates reader. No
// hostname, project, credential or request path comes from the caller.
// A service dependency is eligible by explicit upstream only. Its ID does
// not prove that a container of the same name runs that dependency.
const SERVICES: &str = include_str!("../../../../app/src/lib/feeds.json");
const CONTAINERS: &[&str] = &[
    include_str!("../../../../app/src/lib/dashboard/feeds.json"),
    include_str!("../../../../app/src/modules/ai/feeds.json"),
    include_str!("../../../../app/src/modules/communications/feeds.json"),
    include_str!("../../../../app/src/modules/database/feeds.json"),
    include_str!("../../../../app/src/modules/gaming/feeds.json"),
    include_str!("../../../../app/src/modules/health/feeds.json"),
    include_str!("../../../../app/src/modules/home/feeds.json"),
    include_str!("../../../../app/src/modules/media/feeds.json"),
    include_str!("../../../../app/src/modules/monitoring/feeds.json"),
    include_str!("../../../../app/src/modules/network/feeds.json"),
];

pub(super) fn inventory() -> io::Result<std::collections::BTreeMap<String, Source>> {
    inventory_with(declared()?)
}

pub(super) fn curated() -> io::Result<std::collections::BTreeMap<String, Source>> {
    curated_with(declared()?)
}

/// The engine's bindings and the box's (`boxed`, a module.json
/// `updates.releases` map): an id the two both bind is refused.
pub(super) fn inventory_with(
    boxed: Option<&'static str>,
) -> io::Result<std::collections::BTreeMap<String, Source>> {
    bindings(CONTAINERS.iter().copied().chain([SERVICES]).chain(boxed))
}

/// The containers whose notes are curated: the engine's container tables,
/// and the box's bindings that say `container`.
fn curated_with(
    boxed: Option<&'static str>,
) -> io::Result<std::collections::BTreeMap<String, Source>> {
    let mut all = bindings(CONTAINERS.iter().copied())?;
    let mut declared = bindings(boxed.into_iter())?;
    declared.retain(|_, s| s.container);
    for (id, source) in declared {
        if all.insert(id, source).is_some() {
            return Err(io::Error::other("invalid or duplicate release binding"));
        }
    }
    Ok(all)
}

/// The box's own bindings, read once from `DAEDALUS_RELEASES`: a store file
/// of this generation, so it cannot change under the reader. None where the
/// variable is unset (a test, a checkout).
fn declared() -> io::Result<Option<&'static str>> {
    static DOC: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    if let Some(doc) = DOC.get() {
        return Ok(doc.as_deref());
    }
    let read = match std::env::var_os("DAEDALUS_RELEASES") {
        None => None,
        Some(path) => {
            let meta = std::fs::metadata(&path)?;
            if !meta.is_file() || meta.len() > 1 << 20 {
                return Err(io::Error::other(
                    "module release bindings are not a small file",
                ));
            }
            Some(std::fs::read_to_string(path)?)
        }
    };
    Ok(DOC.get_or_init(|| read).as_deref())
}

fn bindings(
    docs: impl Iterator<Item = &'static str>,
) -> io::Result<std::collections::BTreeMap<String, Source>> {
    let mut sources = std::collections::BTreeMap::new();
    for doc in docs {
        for (id, source) in serde_json::from_str::<std::collections::BTreeMap<String, Source>>(doc)?
        {
            if id.is_empty()
                || !(valid_repo(&source.repo) || source.repo == GARAGE)
                || !(1..=MAX_PAGE).contains(&source.page_size())
                || source.tag_prefix.as_deref().is_some_and(|p| {
                    p.is_empty() || p.len() > 64 || !p.bytes().all(|b| b.is_ascii_graphic())
                })
                || sources.insert(id, source).is_some()
            {
                return Err(io::Error::other("invalid or duplicate release binding"));
            }
        }
    }
    Ok(sources)
}

pub(super) fn source(component: &str) -> io::Result<Source> {
    inventory()?
        .remove(component)
        .ok_or_else(|| io::Error::other("unknown release source"))
}

/// Lemonade's own releases (`LEMONADE_REPO`, `CALENDAR_TAG`), for its notes:
/// a fixed repository, never a binding a caller names.
pub(super) fn lemonade() -> Source {
    Source {
        repo: "lemonade-sdk/lemonade".into(),
        same_major: false,
        format: Format::Calendar,
        tag_prefix: None,
        container: false,
        branch: None,
        notes_when_unknown: false,
        page_size: None,
        kind: Kind::Releases,
    }
}
pub(super) fn valid_repo(repo: &str) -> bool {
    let valid = |s: &str| {
        !matches!(s, "" | "." | "..")
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
    };
    repo.split_once('/')
        .is_some_and(|(owner, name)| valid(owner) && valid(name))
}

impl Source {
    /// One cache cell per list read: python.org's is one list for every
    /// binding of that kind.
    pub(super) fn cache_key(&self) -> String {
        match self.kind {
            Kind::Python => "python.org".into(),
            Kind::Tags => format!("tags:{}", self.repo),
            Kind::Releases | Kind::Postgres => self.repo.clone(),
        }
    }

    pub(super) fn page_size(&self) -> usize {
        self.page_size
            .unwrap_or(if self.repo == GARAGE { 50 } else { MAX_PAGE })
    }

    pub(super) fn rule(&self) -> Numeric<'_> {
        Numeric {
            prefix: match self.format {
                _ if self.tag_prefix.is_some() => self.tag_prefix.as_deref(),
                Format::N8n => Some("n8n@"),
                Format::Torrent => Some("release-"),
                Format::Date | Format::Hermes | Format::Calendar => Some(""),
                _ => None,
            },
            segments: if self.format == Format::Build { 4 } else { 3 },
            optional_patch: self.format == Format::Short,
            same_major: self.same_major,
        }
    }

    pub(super) fn version_tag<'a>(&self, row: &'a Release) -> Option<&'a str> {
        match self.format {
            Format::Hermes => {
                let title = row.name.as_deref()?.strip_prefix("Hermes Agent v")?;
                let mut parts = title.splitn(3, '.');
                let major = parts.next()?;
                let minor = parts.next()?;
                let patch = parts.next()?.bytes().take_while(u8::is_ascii_digit).count();
                title.get(..major.len() + minor.len() + 2 + patch)
            }
            Format::Date => {
                let bytes = row.tag_name.as_bytes();
                (bytes.len() == 10 && bytes[4] == b'.' && bytes[7] == b'.')
                    .then_some(row.tag_name.as_str())
            }
            _ => Some(&row.tag_name),
        }
    }

    // Only title-based releases have an explicit "cannot place" state.
    // Never echo arbitrary CLI text into a display note.
    pub(super) fn unplaced_note(&self, installed: &str) -> Option<String> {
        let bare = installed.strip_prefix('v').unwrap_or(installed);
        if self.format != Format::Hermes
            || bare.len() > 128
            || bare.split('.').count() != 3
            || !bare
                .split('.')
                .all(|s| s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u64>().is_ok())
        {
            return None;
        }
        Some(format!(
            "{installed} is not among {}'s releases — cannot say how far behind",
            self.repo
        ))
    }

    pub(super) fn same_major(&self) -> bool {
        self.same_major
    }

    /// Node's `GapOptions.tag` (`app/src/lib/release-sources.ts`) applied to
    /// a tag: the version it captures. JavaScript's `\d` is ASCII and its
    /// `$` the end of input, so each is a plain scan.
    pub(super) fn node_tag<'a>(&self, tag: &'a str) -> Option<&'a str> {
        let bare = |s: &'a str| s.strip_prefix('v').unwrap_or(s);
        let (rest, min, max) = match self.format {
            _ if self.tag_prefix.is_some() => {
                (tag.strip_prefix(self.tag_prefix.as_deref()?)?, 3, 3)
            }
            Format::Standard => (bare(tag), 3, 3),
            Format::Short => (bare(tag), 2, 3),
            Format::Build => (bare(tag), 4, 4),
            Format::N8n => (tag.strip_prefix("n8n@")?, 3, 3),
            Format::Torrent => (tag.strip_prefix("release-")?, 3, 3),
            Format::Date => {
                let b = tag.as_bytes();
                let shape = b.len() == 10
                    && b.iter().enumerate().all(|(i, c)| match i {
                        4 | 7 => *c == b'.',
                        _ => c.is_ascii_digit(),
                    });
                return shape.then_some(tag);
            }
            Format::Hermes | Format::Calendar => {
                // `^v(\d{4}\.\d{1,2}\.\d+)$`
                let rest = tag.strip_prefix('v')?;
                let mut parts = rest.split('.');
                let ok = matches!(
                    (parts.next(), parts.next(), parts.next(), parts.next()),
                    (Some(y), Some(w), Some(n), None)
                        if y.len() == 4 && (1..=2).contains(&w.len()) && !n.is_empty()
                            && [y, w, n].iter().all(|s| s.bytes().all(|b| b.is_ascii_digit()))
                );
                return ok.then_some(rest);
            }
        };
        let parts = rest.split('.').collect::<Vec<_>>();
        ((min..=max).contains(&parts.len())
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())))
        .then_some(rest)
    }

    /// Node's `GapOptions.byName`: `Some` for the format ordered by release
    /// title, holding what `^Hermes Agent v(\d+\.\d+\.\d+)` captures.
    pub(super) fn node_by_name<'a>(&self, name: &'a str) -> Option<Option<&'a str>> {
        if self.format != Format::Hermes {
            return None;
        }
        let capture = || {
            let rest = name.strip_prefix("Hermes Agent v")?;
            let mut end = 0;
            for segment in 0..3 {
                let digits = rest[end..].bytes().take_while(u8::is_ascii_digit).count();
                if digits == 0 {
                    return None;
                }
                end += digits;
                if segment < 2 {
                    rest[end..].strip_prefix('.')?;
                    end += 1;
                }
            }
            Some(&rest[..end])
        };
        Some(capture())
    }

    pub(super) fn running<'a>(&self, installed: &'a str, rows: &'a [Release]) -> Option<&'a str> {
        let bare = installed.strip_prefix('v').unwrap_or(installed);
        if self.format != Format::Hermes {
            return Some(bare);
        }
        // A calendar tag identifies the deployment, not its engine version.
        let calendar = format!("(v{bare})");
        let mut matched = rows.iter().filter(|r| {
            r.tag_name.strip_prefix('v').unwrap_or(&r.tag_name) == bare
                || self.version_tag(r) == Some(bare)
                || r.name.as_deref().is_some_and(|s| s.contains(&calendar))
        });
        let version = self.version_tag(matched.next()?)?;
        matched.next().is_none().then_some(version)
    }
}

// An explicit manual upstream describes the build dependency. Its pin ID
// can also name an unrelated service. Never substitute that service, fall
// through to a label or construct a request from the supplied strings.
pub(super) fn manual_binding<'a>(
    catalog: &'a std::collections::BTreeMap<String, Source>,
    repo: &str,
    branch: Option<&str>,
) -> io::Result<&'a str> {
    let mut matches = catalog.iter().filter(|(_, s)| {
        s.repo.eq_ignore_ascii_case(repo)
            && s.branch.as_deref() == branch
            && !s.same_major
            && s.format == Format::Standard
            && s.tag_prefix.is_none()
            && !s.notes_when_unknown
    });
    // A project bound twice the same way (a service and the container that
    // runs it) is one source; bound two ways, it is ambiguous.
    match matches.next() {
        Some((id, first)) if matches.all(|(_, s)| s.kind == first.kind) => Ok(id),
        _ => Err(io::Error::other("unknown or ambiguous manual upstream")),
    }
}

// Resolve only. No request, including for a registered project.
pub(super) fn check_manual(args: &[String]) -> io::Result<()> {
    let (repo, branch) = match args {
        [repo] => (repo, None),
        [repo, branch] => (repo, Some(branch.as_str())),
        _ => return Err(io::Error::other("expected project and optional branch")),
    };
    println!("{}", manual_binding(&inventory()?, repo, branch)?);
    Ok(())
}

/// What a box's modules might declare (module.json `updates.releases`).
#[cfg(test)]
pub(super) const BOXED: &str = r#"{
        "connector": {"repo": "Example/connector", "branch": "main"},
        "bridge-mcp": {"repo": "example/bridge-mcp", "branch": "main"},
        "log-bridge": {"repo": "python/cpython", "kind": "python", "container": true},
        "mcp-tool": {"repo": "example/tool", "tagPrefix": "tool@", "container": true}
    }"#;

#[cfg(test)]
mod manual_tests {
    use super::*;

    #[test]
    fn box_bindings_join_and_cannot_rebind_the_engine_s() {
        let all = inventory_with(Some(BOXED)).unwrap();
        assert_eq!(all.len(), inventory_with(None).unwrap().len() + 4);
        let curated = curated_with(Some(BOXED)).unwrap();
        assert!(curated.contains_key("log-bridge") && curated.contains_key("mcp-tool"));
        assert!(!curated.contains_key("connector"));
        assert_eq!(all["mcp-tool"].node_tag("tool@1.2.3"), Some("1.2.3"));
        assert_eq!(all["mcp-tool"].node_tag("v1.2.3"), None);
        assert_eq!(all["mcp-tool"].rule().prefix, Some("tool@"));
        for bad in [
            r#"{"grafana": {"repo": "grafana/grafana"}}"#,
            r#"{"x": {"repo": "a/b", "tagPrefix": ""}}"#,
            r#"{"x": {"repo": "a/b", "format": "nope"}}"#,
            r#"{"x": {"repo": "a/b/c"}}"#,
        ] {
            assert!(inventory_with(Some(bad)).is_err(), "{bad}");
        }
        assert!(curated_with(Some(r#"{"grafana": {"repo": "a/b", "container": true}}"#)).is_err());
    }

    #[test]
    fn manual_source_must_match_project_branch_and_policy() {
        let mut all = inventory_with(Some(BOXED)).unwrap();
        for (repo, id) in [
            ("nodejs/node", "node-runtime"),
            ("python/cpython", "cpython"),
            ("openSUSE/catatonit", "catatonit"),
            ("railwayapp/railpack", "railpack"),
        ] {
            assert_eq!(manual_binding(&all, repo, None).unwrap(), id);
        }
        assert_eq!(
            manual_binding(&all, "example/connector", Some("main")).unwrap(),
            "connector"
        );
        // Our own repos with no releases, and the engine: commits on main.
        for (repo, id) in [
            ("example/bridge-mcp", "bridge-mcp"),
            ("daedalus-sh/matrix-bridge-mcp", "matrix-mcp"),
            ("daedalus-sh/daedalus", "daedalus-edge"),
        ] {
            assert_eq!(manual_binding(&all, repo, Some("main")).unwrap(), id);
            assert!(manual_binding(&all, repo, None).is_err());
        }
        // The ofsm container is curated by its own name.
        assert_eq!(
            curated().unwrap()["factorio"].repo,
            "OpenFactorioServerManager/factorio-server-manager"
        );
        for (repo, branch) in [
            ("nodejs/node", Some("main")),
            ("Example/connector", None),
            ("example/tool", None),
            ("https://github.com/nodejs/node", None),
            ("unknown/repo", None),
            ("nodejs/node/..", None),
        ] {
            assert!(manual_binding(&all, repo, branch).is_err());
        }
        // Bound the same way twice is one source; two ways, ambiguous.
        assert_eq!(
            manual_binding(&all, "python/cpython", None).unwrap(),
            "cpython"
        );
        assert_eq!(all["log-bridge"].kind, Kind::Python);
        for (repo, id, kind) in [
            ("postgres/postgres", "postgresql", Kind::Postgres),
            ("pgvector/pgvector", "pgvector", Kind::Tags),
        ] {
            assert_eq!(manual_binding(&all, repo, None).unwrap(), id);
            assert_eq!(all[id].kind, kind);
        }
        let mut duplicate = source("node-runtime").unwrap();
        all.insert("same".into(), source("node-runtime").unwrap());
        assert_eq!(
            manual_binding(&all, "nodejs/node", None).unwrap(),
            "node-runtime"
        );
        duplicate.kind = Kind::Tags;
        all.insert("duplicate".into(), duplicate);
        assert!(manual_binding(&all, "nodejs/node", None).is_err());
    }
}

#[test]
fn controller_container_names_match_the_reviewed_feed_catalog() {
    let bindings = curated().unwrap();
    assert_eq!(
        daedalus_queries::release::curated_containers(),
        bindings.keys().map(String::as_str).collect::<Vec<_>>()
    );
}
