//! The live feed reader's private socket, and the two values it answers
//! with. The reader (`daedalus-edge --feed-reader`) fetches; the controller
//! asks it for one row or the NixOS card and re-encodes the reply through
//! these types before a browser sees it, so the key order is always the one
//! Node writes and nothing the reader adds reaches the page.
//!
//! Node's shapes: `UpdateNotes`, `VersionGap`, `ReleaseNote` and `CommitGap`
//! (`app/src/lib/dashboard/{update-rows,github}.ts`), `NixosRelease`
//! (`app/src/core/settings/types.ts`) with `NixosCycle`, `Support` and
//! `NixosNotes` (`app/src/lib/nixos.ts`). Field order below IS the wire.
use serde::{Deserialize, Serialize};

/// One request, at most this long. A container name, two version strings
/// and a manual pin's few fields fit many times over.
pub const MAX_REQUEST: usize = 16 * 1024;
/// One reply. Eight releases of eight items of 400 characters, or two NixOS
/// manuals of twelve items per section, stay far below it.
pub const MAX_REPLY: usize = 2 * 1024 * 1024;
/// The most accounts one `Profiles` query may name: twenty faces of at most
/// 64 kB each, base64, stay under `MAX_REPLY`. A longer roster is asked in
/// batches.
pub const PROFILES: usize = 20;

/// What the controller may ask. No URL, repository, host or credential:
/// the reader resolves a container against its compiled catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Request {
    Notes(NotesQuery),
    Nixos(NixosQuery),
    Vendor(VendorQuery),
    Gap(GapQuery),
    Installer(InstallerQuery),
    /// The Actions tabs' collection (`actions::tabs::Collection`): every
    /// repository the host watches, read with the host's read-only `actions`
    /// grant (`edge/src/feed/live/actions.rs`). No parameter: the host names
    /// the repositories beside the grant, never the controller.
    Actions,
    /// Every watched repository's self-hosted runners
    /// (`actions::tabs::RunnersCollection`), with the same grant, page cache
    /// and allowance as `Actions`. No parameter, for the same reason.
    Runners,
    /// A Java name to the account Mojang says it is (a game server's roster,
    /// `players.add_player`): `api.mojang.com`'s profile lookup and
    /// nothing else. The reply is a [`PlayerLookup`]; none when Mojang did
    /// not answer.
    Player(PlayerQuery),
}

/// The name to look up: Mojang's rule for a Java name, 1 to 16 letters,
/// digits or underscores, checked before anything is sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerQuery {
    pub name: String,
}
impl PlayerQuery {
    pub fn valid(&self) -> bool {
        (1..=16).contains(&self.name.len())
            && self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    }
}

/// What Mojang said of a name (core/site/players.ts `lookupMojang`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "kebab-case", deny_unknown_fields)]
pub enum PlayerLookup {
    /// The account, with the spelling Mojang keeps and its dashed,
    /// lower-case id.
    Found { name: String, uuid: String },
    /// A 404 or a 204: no account is called that.
    NoAccount,
    /// A 200 that is not an account.
    NotAnAccount,
}

/// The installer a machine would be pinned to: `resolveRunnerRelease(os, arch)`
/// or `resolveLemonadeRelease(target, version)`. The reply is a
/// `ProviderPin`-shaped object `{version, url, size, sha256}`; no reply when
/// Node would answer `{ok: false}`. Metadata only: nothing is downloaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerQuery {
    pub provider: InstallerKind,
    /// `windows`, `macos` or `linux`.
    pub os: String,
    pub arch: String,
    /// Lemonade on Linux: the distribution's name and release; empty when unknown.
    #[serde(default)]
    pub os_name: String,
    #[serde(default)]
    pub os_version: String,
    /// Lemonade only: the release asked for, `v2026.40.0` or `2026.40.0`.
    pub version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallerKind {
    Runner,
    Lemonade,
}

/// `versionGap(repo, running, opts)` for one release binding of the catalog
/// (`app/src/**/feeds.json`), named by its key: the binding carries the
/// repo and the options Node passes, so the reader never reads a repository
/// the caller spells. A binding that follows a branch has no version gap.
/// The reply is a `VersionGap`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GapQuery {
    pub binding: String,
    /// What runs, as the tab reads it; `None` when it could not be read.
    pub running: Option<String>,
}

/// One of the outside feeds that is not a GitHub release list, with only
/// the facts its tab reads locally: a version, a build, a node's platform,
/// the applied domain. Never a URL: each feed's hosts are the reader's own.
/// The reply is the reader's JSON value for that tab (`feed/live/vendors.rs`
/// names the Node function each one answers for).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "feed", rename_all = "lowercase")]
pub enum VendorQuery {
    /// `postgresGap(reported)`: the server's reported version.
    Postgres { reported: Option<String> },
    /// `browserLatest(kinds, os, arch)`: a node's browsers and platform.
    Browsers {
        kinds: Vec<String>,
        os: String,
        arch: String,
    },
    /// The Minecraft tab's feeds: the pinned game and Paper build.
    Minecraft { version: String, build: String },
    /// The Factorio tab's feeds: the pinned headless version.
    Factorio { installed: String },
    /// `boardReleases(id)` for an MSI, Apple or unknown board: the SMBIOS
    /// vendor, product and BIOS version. A Gigabyte board is read from the
    /// box's browser snapshot, not by the reader: no reply.
    Board {
        vendor: Option<String>,
        product: Option<String>,
        bios_version: Option<String>,
    },
    /// `macosReleases(osVersion, target)` for `macos`, `iosReleases(os,
    /// osVersion, model)` for `ios`, `ipados` and `watchos`: what the machine
    /// reports, its version (with the build in parentheses or not) and its
    /// board target or device model.
    Apple {
        os: String,
        os_version: String,
        model: Option<String>,
    },
    /// `rdap(domain)`: the applied base domain.
    Registration {
        domain: String,
        /// The controller's UTC offset in minutes, for `expiresOn`'s local day.
        offset_minutes: i32,
    },
    /// `catalogue(patch, locale)` (`app/src/core/league/catalogue.ts`): the
    /// purchasable Summoner's Rift items of Data Dragon's list for the
    /// client's patch (the newest without one) in `locale`, as `worthOf`'s
    /// totals and as `parseCatalogue`'s items: `{version, totals: [[id,
    /// total], …], items: [[id, name, total, from, into, tags], …]}`, in the
    /// list's order; no reply when Data Dragon gave none.
    League {
        patch: Option<String>,
        locale: String,
    },
    /// `names()`'s fetched half (`app/src/core/aoe/catalogue.ts`): the
    /// SiegeEngineers datasets as the tables `parseNames` reads, with `whole`
    /// false when the reference data or the tree did not answer.
    Aoe,
    /// `lemonadeNotes(installed)` (`app/src/host/providers/lemonade-release.ts`):
    /// Lemonade's releases between what runs and the newest, a `VersionGap`
    /// read by calendar tag (`v2026.40.0`). The repository is the reader's own.
    Lemonade { installed: Option<String> },
    /// `resolvePublic(name)` (`network/data/wireguard.ts`): the name's first
    /// A record as 1.1.1.1 answers it over HTTPS, `{ip, ttl}`, both `null`
    /// when it has none or does not answer. An empty name is asked nothing.
    Resolve { name: String },
    /// `profileOf(uuid)` for each roster row (`app/src/core/site/players.ts`):
    /// the name Mojang's session server has for the account now, its skin's
    /// arm model, whether it wears a cape, and its face from crafthead as a
    /// `data:` URL. `{profiles: [...]}`, one per uuid in order, each
    /// `{name, model, cape, head}`, or null where neither the session server
    /// nor crafthead answered. At most `PROFILES` uuids, each 32 hex digits,
    /// dashed or not; a query with any other is answered with nothing.
    Profiles { uuids: Vec<String> },
}

/// `loadUpdateNotes(container)`'s local half, already resolved by the
/// controller from the export and the image labels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotesQuery {
    pub container: String,
    /// What runs, as `imageVersion` reads it; for a manual pin, its version.
    pub version: Option<String>,
    /// The short commit the image was built from; for a manual pin that
    /// borrows a container's binding, that container's.
    pub revision: Option<String>,
    /// The manual pin of this id, when there is one: manual ids win.
    pub manual: Option<ManualQuery>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManualQuery {
    pub upstream: Option<String>,
    pub branch: Option<String>,
    pub containers: Vec<String>,
    pub version: String,
}

/// `nixosRelease(site.data.nixos)`: the two facts it reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NixosQuery {
    pub release: String,
    pub revision: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateNotes {
    pub container: String,
    pub gap: Option<VersionGap>,
    pub build: Option<CommitGap>,
    pub repo: Option<String>,
    /// Why the GitHub reads behind this row go without the feed reader's
    /// grant (refused, expired, revoked, its allowance spent). Absent when
    /// the grant carries them, and on a box that gives the reader none; Node
    /// never sets it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anonymous: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VersionGap {
    pub installed: Option<String>,
    pub latest: Option<String>,
    pub behind: Vec<String>,
    pub releases: Vec<ReleaseNote>,
    pub note: Option<String>,
}

/// A release's notes; the NixOS manual's take the same shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseNote {
    pub version: String,
    pub date: String,
    pub url: String,
    pub sections: Vec<Section>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub name: String,
    pub items: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CommitGap {
    pub running: Option<String>,
    pub built_on: Option<String>,
    pub behind: Vec<Commit>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Commit {
    pub sha: String,
    pub date: String,
    pub subject: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NixosRelease {
    pub checked_at: String,
    pub running: Option<NixosCycle>,
    pub support: Option<Support>,
    pub latest: Option<NixosCycle>,
    pub latest_support: Option<Support>,
    pub channel: Channel,
    pub notes: Vec<ReleaseNote>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NixosCycle {
    pub cycle: String,
    pub codename: String,
    pub release_date: String,
    pub eol: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Support {
    pub state: String,
    pub eol: String,
    pub days: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Channel {
    pub branch: String,
    pub head: Option<Head>,
    pub newer: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Head {
    pub sha: String,
    pub date: String,
}

impl NixosRelease {
    /// Node's answer while the site export is missing: no request is made.
    pub fn export_missing(checked_at: String) -> Self {
        Self {
            checked_at,
            running: None,
            support: None,
            latest: None,
            latest_support: None,
            channel: Channel {
                branch: String::new(),
                head: None,
                newer: None,
            },
            notes: Vec::new(),
            note: Some("the site export is missing, so the release is unknown".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_tagged_and_closed() {
        let notes: Request = serde_json::from_str(
            r#"{"op":"notes","container":"alloy","version":"1.2.3","revision":null,"manual":null}"#,
        )
        .unwrap();
        assert!(matches!(notes, Request::Notes(ref q) if q.container == "alloy"));
        assert_eq!(
            serde_json::to_string(&notes).unwrap(),
            r#"{"op":"notes","container":"alloy","version":"1.2.3","revision":null,"manual":null}"#
        );
        for bad in [
            r#"{"op":"notes","container":"a","version":null,"revision":null,"manual":null,"url":"x"}"#,
            r#"{"op":"fetch","url":"https://example.org"}"#,
            r#"{"op":"nixos","release":"26.05","revision":null,"repo":"x"}"#,
        ] {
            assert!(serde_json::from_str::<Request>(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn values_keep_node_key_order() {
        let row = UpdateNotes {
            container: "c".into(),
            gap: None,
            build: Some(CommitGap {
                running: Some("abcdef0".into()),
                built_on: None,
                behind: vec![],
                note: None,
            }),
            repo: Some("o/r".into()),
            anonymous: None,
        };
        assert_eq!(
            serde_json::to_string(&row).unwrap(),
            r#"{"container":"c","gap":null,"build":{"running":"abcdef0","builtOn":null,"behind":[],"note":null},"repo":"o/r"}"#
        );
        // Only a row whose GitHub reads went without the grant says so.
        let said = UpdateNotes {
            anonymous: Some("why".into()),
            ..row
        };
        let bytes = serde_json::to_string(&said).unwrap();
        assert!(bytes.ends_with(r#","repo":"o/r","anonymous":"why"}"#));
        assert_eq!(serde_json::from_str::<UpdateNotes>(&bytes).unwrap(), said);
        let card = NixosRelease::export_missing("2026-01-01T00:00:00.000Z".into());
        assert_eq!(
            serde_json::to_string(&card).unwrap(),
            r#"{"checkedAt":"2026-01-01T00:00:00.000Z","running":null,"support":null,"latest":null,"latestSupport":null,"channel":{"branch":"","head":null,"newer":null},"notes":[],"note":"the site export is missing, so the release is unknown"}"#
        );
    }
}
