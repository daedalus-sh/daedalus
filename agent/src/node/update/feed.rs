//! The release feed: GitHub's releases of the engine repository, and the
//! signed manifest that says what each one is.
//!
//! GitHub's answer is trusted for nothing but where to look: which tags
//! exist and where their files are. What a release IS — its product, its
//! version and tag, and for each target and role the asset's name, size
//! and SHA-256 — is `release.json`, signed once with the release key under
//! a context of its own (signature.rs), and every decision is taken from
//! it: the version must be its tag's and newer than this one, and the
//! assets are chosen by this binary's own target table (`os::ASSETS`).
//! So a re-uploaded old asset, another target's binary under this one's
//! name, or a tag moved onto an older build is refused (audit D3).

use std::io::Read;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde::Deserialize;

use super::*;

/// The manifest's file name in a release, and its signature's.
pub const MANIFEST: &str = "release.json";
pub const MANIFEST_SIG: &str = "release.json.sig";
/// What the manifest says it is for.
pub const PRODUCT: &str = "daedalus-agent";
/// The asset that says what people call this release (`About`). An agent from
/// before it reads the role as one it does not know, and passes over it.
pub const ROLE_ABOUT: &str = "about";
/// The longest `about.json` read.
const MAX_ABOUT: u64 = 4 * 1024;
/// The longest manifest or signature read.
const MAX_MANIFEST: u64 = 64 * 1024;

/// The release the updater looks for: the newest one newer than this agent,
/// or exactly the newer one the server asks for (`Policy::agent_pin`, mod.rs
/// `asked_of`) — never another, never an older one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Want {
    Newest,
    Pinned(semver::Version),
}

/// A release as its signed manifest states it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub product: String,
    pub version: String,
    pub tag: String,
    pub assets: Vec<ManifestAsset>,
}

/// One asset of a release: the Rust target and role it is for, its file
/// name in the release, and what it must hash to and weigh. The role is
/// free text: `service` and `tray` are what Windows and Linux install,
/// `bundle` ([`ROLE_BUNDLE`]) what a Mac installs, `about` ([`ROLE_ABOUT`])
/// says what people call the release, and any other (`installer`, the Mac's
/// disk image) is read and ignored.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestAsset {
    pub target: String,
    pub role: String,
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

/// One asset to install: where it is, what it is called here, and what the
/// manifest says of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    pub local_name: &'static str,
    pub url: String,
    pub sha256: [u8; 32],
    pub size: u64,
}

/// The role of a macOS app bundle: one `.app.zip` for its target, in place
/// of the bare service and tray (`os::ASSETS` on a Mac).
pub const ROLE_BUNDLE: &str = "bundle";

/// `about.json`, an asset like the others, so the signed manifest answers for
/// it too: the release people see (0.6), beside the build that updates compare
/// (0.47.0, the manifest's `version`). Not a field of the manifest, because
/// every agent up to 0.46 refuses a manifest with a field it does not know.
/// What this agent does not know in it is passed over.
#[derive(Debug, Clone, PartialEq, Deserialize)]
struct About {
    release: String,
    build: String,
}

#[derive(Debug, Clone)]
pub struct Release {
    pub tag: String,
    /// The build number: what updates compare, and nobody is shown while
    /// there is a `name`.
    pub version: semver::Version,
    /// What people call it; None when it does not say.
    pub name: Option<String>,
    pub assets: Vec<Asset>,
}

#[derive(Deserialize)]
pub(super) struct ApiRelease {
    pub(super) tag_name: String,
    pub(super) draft: bool,
    pub(super) prerelease: bool,
    pub(super) assets: Vec<ApiAsset>,
}

#[derive(Deserialize)]
pub(super) struct ApiAsset {
    pub(super) name: String,
    pub(super) browser_download_url: String,
}

/// A version without its build metadata (`0.21.0+g1a2b3c4` is `0.21.0`):
/// what releases are compared as.
pub(super) fn release_version(v: &semver::Version) -> semver::Version {
    semver::Version {
        build: semver::BuildMetadata::EMPTY,
        ..v.clone()
    }
}

pub fn running_version() -> semver::Version {
    release_version(&semver::Version::parse(crate::VERSION).expect("the version is semver"))
}

/// The role an asset plays, from the file it becomes here: a Mac's app
/// bundle, the tray, or the service.
pub(super) fn role_of(local: &str) -> &'static str {
    if local.ends_with(".app.zip") {
        ROLE_BUNDLE
    } else if local.starts_with("daedalus-agent-tray") {
        "tray"
    } else {
        "service"
    }
}

/// The candidates GitHub lists, newest first: `agent-v<semver>` tags,
/// neither drafts nor prereleases, newer than `running` and not `refused`.
/// Nothing here is trusted yet; the manifest decides.
pub(super) fn candidates(
    releases: Vec<ApiRelease>,
    running: &semver::Version,
    refused: Option<&semver::Version>,
) -> Vec<(semver::Version, ApiRelease)> {
    let mut out: Vec<(semver::Version, ApiRelease)> = releases
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let v = semver::Version::parse(r.tag_name.strip_prefix(TAG_PREFIX)?).ok()?;
            (v > *running && refused != Some(&v)).then_some((v, r))
        })
        .collect();
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out
}

/// The product, the tag GitHub listed the manifest under, its version that
/// tag's and the one wanted — newer than `running`, or the pin, which is
/// never `running` itself — not `refused`.
fn checked_version(
    m: &Manifest,
    r: &ApiRelease,
    running: &semver::Version,
    want: &Want,
    refused: Option<&semver::Version>,
) -> Result<semver::Version> {
    if m.product != PRODUCT {
        bail!("the manifest is for {:?}, not {PRODUCT}", m.product);
    }
    if m.tag != r.tag_name {
        bail!("the manifest is {}'s, not {}'s", m.tag, r.tag_name);
    }
    let version = semver::Version::parse(&m.version).context("the manifest's version")?;
    if format!("{TAG_PREFIX}{}", m.version) != m.tag || !version.build.is_empty() {
        bail!("version {} is not its tag {}'s", m.version, m.tag);
    }
    match want {
        Want::Newest if version <= *running => {
            bail!("{version} is not newer than this agent ({running})")
        }
        Want::Pinned(pin) if version != *pin => {
            bail!("{version} is not the release the server asks for ({pin})")
        }
        Want::Pinned(_) if version == *running => bail!("{version} is this agent already"),
        // Never a downgrade (mod.rs `asked_of`); refused here too.
        Want::Pinned(_) if version < *running => {
            bail!("{version} is older than this agent ({running}): an update never downgrades")
        }
        _ => {}
    }
    if refused == Some(&version) {
        bail!("this machine rolled back from {version}");
    }
    Ok(version)
}

/// A manifest whose signature held, checked against the release it came
/// in and this machine: the product, the tag GitHub listed it under, its
/// version that tag's and the one wanted (`checked_version`) — then this
/// target's assets (required, and the optional ones `installed` has),
/// each with the URL GitHub gives for its name.
pub(super) fn assets_of(
    m: &Manifest,
    r: &ApiRelease,
    running: &semver::Version,
    want: &Want,
    refused: Option<&semver::Version>,
    installed: impl Fn(&str) -> bool,
) -> Result<(semver::Version, Vec<Asset>)> {
    let version = checked_version(m, r, running, want, refused)?;
    let url_of = |name: &str| {
        r.assets
            .iter()
            .find(|a| a.name == name)
            .map(|a| a.browser_download_url.clone())
    };
    let pick = |(target, name, local): &(&str, &str, &'static str)| -> Result<Option<Asset>> {
        let Some(entry) = m
            .assets
            .iter()
            .find(|a| a.target == *target && a.role == role_of(local) && a.name == *name)
        else {
            return Ok(None);
        };
        let sha: [u8; 32] = hex::decode(&entry.sha256)
            .ok()
            .and_then(|b| b.try_into().ok())
            .with_context(|| format!("{name}: the manifest's sha256 is not 64 hex characters"))?;
        let url =
            url_of(name).with_context(|| format!("{name} is in the manifest, not the release"))?;
        Ok(Some(Asset {
            local_name: local,
            url,
            sha256: sha,
            size: entry.size,
        }))
    };
    let mut out = Vec::new();
    for a in ASSETS {
        out.push(pick(a)?.with_context(|| format!("no {} for {} in the manifest", a.1, a.0))?);
    }
    for a in OPTIONAL_ASSETS.iter().filter(|a| installed(a.2)) {
        if let Some(asset) = pick(a)? {
            out.push(asset);
        }
    }
    Ok((version, out))
}

/// Ask the feed for the release `want` names. `Ok(None)` is "nothing to
/// install": nothing newer, or the pinned release is this agent already; an
/// error is the feed not answering, or — for a pin — the pinned release not
/// installable, which the caller reports and retries later.
///
/// The newest: GitHub's last releases, and the newest this machine can
/// install is offered; a release whose manifest is missing, unsigned or
/// wrong is skipped, and the next older one is looked at. One asked for: that
/// tag and no other, newer than this agent (never an older one), and when
/// it cannot be installed nothing is, never a release in its place.
/// `refused` is a version this machine rolled back from
/// (`State::rolled_back`), which is never offered again, pinned or not.
pub fn check(refused: Option<&str>, want: &Want) -> Result<Option<Release>> {
    let keys = verifying_keys()?;
    let running = running_version();
    let refused = refused.and_then(|v| semver::Version::parse(v).ok());
    let dir = install_dir().ok();
    let installed = |local: &str| dir.as_ref().is_some_and(|d| d.join(local).exists());
    if let Want::Pinned(pin) = want {
        if *pin == running {
            return Ok(None);
        }
        if *pin < running {
            bail!("the server asks for {pin}, older than this agent ({running}): an update never downgrades");
        }
        if refused.as_ref() == Some(pin) {
            bail!("the server asks for {pin}, which this machine rolled back from");
        }
        let url = format!(
            "https://api.github.com/repos/{}/releases/tags/{TAG_PREFIX}{pin}",
            crate::core::config::DEFAULT_REPO
        );
        let r: ApiRelease =
            serde_json::from_slice(&fetch_capped(&url, 1 << 20).with_context(|| {
                format!("asking GitHub for {TAG_PREFIX}{pin}, the pinned release")
            })?)
            .context("reading the pinned release")?;
        let release = fetched(&r, &keys, &running, want, refused.as_ref(), installed)
            .with_context(|| format!("{TAG_PREFIX}{pin}, the pinned release"))?;
        return Ok(Some(release));
    }
    for (_, r) in candidates(listed()?, &running, refused.as_ref()) {
        match fetched(&r, &keys, &running, want, refused.as_ref(), installed) {
            Ok(release) => return Ok(Some(release)),
            Err(e) => tracing::warn!(
                tag = r.tag_name,
                error = format!("{e:#}"),
                "release skipped"
            ),
        }
    }
    Ok(None)
}

/// GitHub's last releases, as it lists them.
fn listed() -> Result<Vec<ApiRelease>> {
    let url = format!(
        "https://api.github.com/repos/{}/releases?per_page=20",
        crate::core::config::DEFAULT_REPO
    );
    serde_json::from_slice(&fetch_capped(&url, 4 << 20).context("asking GitHub for releases")?)
        .context("reading the release list")
}

/// The newest release newer than this build, for a server that builds Daedalus
/// from the source its tag names (nix/stacks/daedalus/host/engine-run.sh): its
/// manifest is signed like any other, and no file of it is wanted.
pub fn newest_source() -> Result<Option<Release>> {
    let keys = verifying_keys()?;
    let running = running_version();
    for (_, r) in candidates(listed()?, &running, None) {
        let read = || {
            let (manifest, sig) = manifest_of(&r)?;
            let m = signed_for(&r, &manifest, &sig, &keys)?;
            let version = checked_version(&m, &r, &running, &Want::Newest, None)?;
            Ok::<_, anyhow::Error>(Release {
                name: called(&manifest, &r, &version),
                tag: r.tag_name.clone(),
                version,
                assets: vec![],
            })
        };
        match read() {
            Ok(release) => return Ok(Some(release)),
            Err(e) => tracing::warn!(
                tag = r.tag_name,
                error = format!("{e:#}"),
                "release skipped"
            ),
        }
    }
    Ok(None)
}

/// A release's manifest and its signature, downloaded and not yet trusted.
fn manifest_of(r: &ApiRelease) -> Result<(Vec<u8>, Vec<u8>)> {
    let url_of = |name: &str| {
        r.assets
            .iter()
            .find(|a| a.name == name)
            .map(|a| a.browser_download_url.clone())
            .with_context(|| format!("no {name}"))
    };
    Ok((
        fetch_capped(&url_of(MANIFEST)?, MAX_MANIFEST)?,
        fetch_capped(&url_of(MANIFEST_SIG)?, MAX_MANIFEST)?,
    ))
}

/// What a verified manifest's release is called. Only words: a release that
/// does not say is installed all the same.
fn called(manifest: &[u8], r: &ApiRelease, version: &semver::Version) -> Option<String> {
    let about = about_of(manifest, r)?;
    fetch_capped(&about.url, MAX_ABOUT)
        .and_then(|bytes| name_in(&bytes, &about, version))
        .inspect_err(|e| tracing::warn!(error = format!("{e:#}"), "release not named"))
        .ok()
}

/// One release GitHub listed, its manifest and signature downloaded and
/// handed to `verified`.
fn fetched(
    r: &ApiRelease,
    keys: &[ed25519_dalek::VerifyingKey],
    running: &semver::Version,
    want: &Want,
    refused: Option<&semver::Version>,
    installed: impl Fn(&str) -> bool,
) -> Result<Release> {
    let (manifest, sig) = manifest_of(r)?;
    let (version, assets) = verified(r, &manifest, &sig, keys, running, want, refused, installed)?;
    Ok(Release {
        tag: r.tag_name.clone(),
        name: called(&manifest, r, &version),
        version,
        assets,
    })
}

/// Where a verified manifest says its `about.json` is.
pub(super) fn about_of(manifest: &[u8], r: &ApiRelease) -> Option<Asset> {
    let m: Manifest = serde_json::from_slice(manifest).ok()?;
    let entry = m.assets.iter().find(|a| a.role == ROLE_ABOUT)?;
    let listed = r.assets.iter().find(|a| a.name == entry.name)?;
    Some(Asset {
        local_name: "about.json",
        url: listed.browser_download_url.clone(),
        sha256: hex::decode(&entry.sha256).ok()?.try_into().ok()?,
        size: entry.size,
    })
}

/// The name `bytes` give the release `version`: they must be the ones the
/// manifest signed for, and about this very build.
pub(super) fn name_in(bytes: &[u8], about: &Asset, version: &semver::Version) -> Result<String> {
    use sha2::Digest;
    if bytes.len() as u64 != about.size || sha2::Sha256::digest(bytes)[..] != about.sha256 {
        bail!("about.json is not the one the manifest names");
    }
    let said: About = serde_json::from_slice(bytes).context("about.json")?;
    if said.build != version.to_string() {
        bail!("about.json is about {}, not {version}", said.build);
    }
    let parts: Vec<&str> = said.release.split('.').collect();
    let number = |p: &&str| !p.is_empty() && p.len() <= 4 && p.bytes().all(|b| b.is_ascii_digit());
    if !matches!(parts.len(), 2 | 3) || !parts.iter().all(number) {
        bail!("{:?} is not a release's name", said.release);
    }
    Ok(said.release)
}

/// A release GitHub listed, taken only on its manifest: published (neither
/// a draft nor a prerelease), the manifest signed with a key compiled in
/// (signature.rs), then checked against the release and this machine
/// (`assets_of`). Nothing unsigned is ever installed, pinned or not.
#[allow(clippy::too_many_arguments)]
pub(super) fn verified(
    r: &ApiRelease,
    manifest: &[u8],
    sig: &[u8],
    keys: &[ed25519_dalek::VerifyingKey],
    running: &semver::Version,
    want: &Want,
    refused: Option<&semver::Version>,
    installed: impl Fn(&str) -> bool,
) -> Result<(semver::Version, Vec<Asset>)> {
    let m = signed_for(r, manifest, sig, keys)?;
    assets_of(&m, r, running, want, refused, installed)
}

/// A published release's manifest, once its signature holds.
fn signed_for(
    r: &ApiRelease,
    manifest: &[u8],
    sig: &[u8],
    keys: &[ed25519_dalek::VerifyingKey],
) -> Result<Manifest> {
    if r.draft || r.prerelease {
        bail!("{} is not a published release", r.tag_name);
    }
    verify_manifest(manifest, sig, keys)?;
    serde_json::from_slice(manifest).context("the manifest")
}

/// A small download, whole, refused past `cap` bytes.
pub(super) fn fetch_capped(url: &str, cap: u64) -> Result<Vec<u8>> {
    let mut req = crate::http::agent()
        .get(url)
        .timeout(Duration::from_secs(30));
    if url.starts_with("https://api.github.com/") {
        req = req.set("Accept", "application/vnd.github+json");
    }
    let resp = req.call().with_context(|| format!("downloading {url}"))?;
    let mut bytes = Vec::new();
    resp.into_reader()
        .take(cap + 1)
        .read_to_end(&mut bytes)
        .with_context(|| format!("reading {url}"))?;
    if bytes.len() as u64 > cap {
        bail!("{url} is larger than {cap} bytes");
    }
    Ok(bytes)
}
