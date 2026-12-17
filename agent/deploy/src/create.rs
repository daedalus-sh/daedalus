//! A new app, from the create form to its first queued build:
//! lib/apps/create.ts (`loadNewAppOptions`, `appPreflight`,
//! `createAppLinked`), lib/apps/image-gate.ts (`gatedReference`) and
//! core/builds/link.ts (`linkAppRepo`). GitHub, the box's registry and the
//! store are host reads and writes; the decisions are here.

use crate::apps::{register_awaiting, App, RegisterHost, Site};
use crate::js;
use crate::ojson::OJson;
use crate::registry::{validate_new_app, NewApp};

/// `loadNewAppOptions`: the names spoken for (the store's, then the
/// manifest's, each once), the reserved labels, and the repository list's
/// own fields spread after them.
pub fn new_app_options(
    store_names: &[String],
    manifest_names: &[String],
    reserved: OJson,
    repos: &OJson,
) -> OJson {
    let mut taken: Vec<&String> = Vec::new();
    for n in store_names.iter().chain(manifest_names) {
        if !taken.contains(&n) {
            taken.push(n);
        }
    }
    let mut out = vec![
        (
            "taken".to_owned(),
            OJson::Array(taken.into_iter().map(OJson::str).collect()),
        ),
        ("reservedLabels".to_owned(), reserved),
    ];
    if let OJson::Object(pairs) = repos {
        for (k, v) in pairs {
            match out.iter_mut().find(|(x, _)| x == k) {
                Some(slot) => slot.1 = v.clone(),
                None => out.push((k.clone(), v.clone())),
            }
        }
    }
    OJson::Object(out)
}

/// The box-registry reference an app's container pulls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GatedRef {
    pub image: String,
    pub repo: String,
    pub reference: String,
}

/// JavaScript's `.`: anything but a line terminator.
fn js_dot(c: char) -> bool {
    !matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// `gatedReference`: None when the image is not one the box can check (a
/// nix-declared or local-source app, or an image on another registry).
pub fn gated_reference(
    site: &Site,
    name: &str,
    image: Option<&str>,
    source_mode: &str,
    managed_in_nix: bool,
) -> Option<GatedRef> {
    if managed_in_nix || source_mode != "registry" {
        return None;
    }
    let image = image.map(js::trim).filter(|i| !i.is_empty()).map_or_else(
        || format!("{}/{name}:latest", site.registry_host),
        str::to_owned,
    );
    // ^<host>/(?<repo>[^:@]+)(?<ref>[:@].+)?$
    let rest = image.strip_prefix(&format!("{}/", site.registry_host))?;
    let cut = rest.find([':', '@']).unwrap_or(rest.len());
    let (repo, tail) = rest.split_at(cut);
    if repo.is_empty() {
        return None;
    }
    let reference = if tail.is_empty() {
        "latest".to_owned()
    } else {
        let after = &tail[1..];
        if after.is_empty() || !after.chars().all(js_dot) {
            return None;
        }
        after.to_owned()
    };
    Some(GatedRef {
        image: image.clone(),
        repo: repo.to_owned(),
        reference,
    })
}

/// A repository file as `repoFileExists` reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepoFile {
    Present,
    Absent,
    Unknown,
}

/// `repoBuild`: how the box would build the repo. Railpack's file wins, then
/// a Dockerfile; asked in that order, the second only when the first is
/// known absent. `dockerfile` is called only when needed.
pub fn repo_build(railpack: RepoFile, dockerfile: impl FnOnce() -> RepoFile) -> &'static str {
    match railpack {
        RepoFile::Present => "railpack",
        RepoFile::Unknown => "unknown",
        RepoFile::Absent => match dockerfile() {
            RepoFile::Present => "dockerfile",
            RepoFile::Absent => "none",
            RepoFile::Unknown => "unknown",
        },
    }
}

pub trait PreflightHost {
    fn site(&mut self) -> Site;
    /// The box registry's manifest digest for repo:reference, if any.
    fn image_digest(&mut self, repo: &str, reference: &str) -> Option<String>;
    /// `repoFileExists(owner/name, path)`.
    fn repo_file(&mut self, full_name: &str, path: &str) -> RepoFile;
}

/// `appPreflight`: whether the image exists yet, and how the repo would be
/// built. Neither is a gate.
pub fn preflight(host: &mut dyn PreflightHost, name: &str, image: Option<&str>) -> OJson {
    let site = host.site();
    let effective = image.map(js::trim).filter(|i| !i.is_empty()).map_or_else(
        || format!("{}/{name}:latest", site.registry_host),
        str::to_owned,
    );
    let state = match gated_reference(&site, name, image, "registry", false) {
        None => "unverifiable",
        Some(r) => match host.image_digest(&r.repo, &r.reference) {
            Some(_) => "present",
            None => "missing",
        },
    };
    let full = format!("{}/{name}", site.owner);
    let railpack = host.repo_file(&full, "railpack.json");
    let build = repo_build(railpack, || host.repo_file(&full, "Dockerfile"));
    OJson::obj(vec![
        ("effectiveImage", OJson::str(effective)),
        ("imageState", OJson::str(state)),
        ("repoBuild", OJson::str(build)),
    ])
}

/// One repository the installed App sees.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallationRepo {
    pub id: i64,
    pub name: String,
    pub full_name: String,
    /// What the sweep reads the head of.
    #[serde(default)]
    pub default_branch: String,
}

pub trait LinkHost {
    /// The installation's repositories, or why GitHub did not say.
    fn installation_repos(&mut self) -> Result<Vec<InstallationRepo>, String>;
    /// Pin the repository id when none is pinned yet; false when raced.
    fn pin_repo(&mut self, app_id: &str, repo_id: i64) -> bool;
    /// The app's pinned repository id, read again.
    fn pinned_repo(&mut self, name: &str) -> Option<i64>;
    fn log(&mut self, line: &str);
}

/// `linkAppRepo`: the app's pin, or the repository the App sees under the
/// app's name, pinned now. Ok is `{repoId, fullName}`.
pub fn link_app_repo(host: &mut dyn LinkHost, app: &App) -> Result<(i64, Option<String>), String> {
    if let Some(id) = app.github_repo_id {
        return Ok((id, None));
    }
    let repos = host
        .installation_repos()
        .map_err(|r| format!("Could not ask GitHub for the App's repositories: {r}"))?;
    let want = app.name.to_lowercase();
    let Some(named) = repos.iter().find(|r| r.name.to_lowercase() == want) else {
        return Err(format!(
            "The GitHub App cannot see a repository named {}. Give the installation access to it on GitHub, then try again.",
            app.name
        ));
    };
    if host.pin_repo(&app.id, named.id) {
        host.log(&format!(
            "[builds] pinned {} to {} (repository id {})",
            app.name, named.full_name, named.id
        ));
        return Ok((named.id, Some(named.full_name.clone())));
    }
    match host.pinned_repo(&app.name) {
        Some(id) => Ok((id, None)),
        None => Err(format!("{} could not be linked; try again.", app.name)),
    }
}

/// The link as the page reads it.
pub fn link_answer(link: &Result<(i64, Option<String>), String>) -> OJson {
    match link {
        Ok((id, full)) => OJson::obj(vec![
            ("ok", OJson::Bool(true)),
            (
                "value",
                OJson::obj(vec![
                    ("repoId", OJson::int(*id)),
                    ("fullName", OJson::opt_str(full.as_deref())),
                ]),
            ),
        ]),
        Err(reason) => OJson::obj(vec![
            ("ok", OJson::Bool(false)),
            ("reason", OJson::str(reason)),
        ]),
    }
}

pub trait CreateHost: LinkHost + RegisterHost {
    /// `createApp`: the row, awaiting its image; Err is the store's throw.
    fn create(&mut self, app: &NewApp) -> Result<String, String>;
    fn get_app(&mut self, name: &str) -> Option<App>;
    /// `buildNow({app, actor})`.
    fn build_now(&mut self, app: &str, actor: &str) -> Result<(), String>;
    fn warn(&mut self, line: &str);
}

/// `createAppLinked`: create the entry, link it, register it and queue its
/// first build. The entry stands whatever happens after; a step that did not
/// start is reported beside it (the link) or logged (register, build). Err is
/// what Node throws: the validation's refusal or the store's.
pub fn create_app(
    host: &mut dyn CreateHost,
    input: &serde_json::Map<String, serde_json::Value>,
    actor: &str,
) -> Result<OJson, String> {
    let new = validate_new_app(input)?;
    let name = host.create(&new)?;
    let record = host.get_app(&name);
    let link = match &record {
        None => Err(format!(
            "{name} was created, but could not be read back to link it."
        )),
        Some(r) => link_app_repo(host, r),
    };
    if let Err(reason) = register_awaiting(host, actor) {
        host.warn(&format!("[setup] {name}: not registered yet: {reason}"));
    }
    if link.is_ok() && record.as_ref().is_some_and(|r| r.build_on_box) {
        if let Err(reason) = host.build_now(&name, actor) {
            host.warn(&format!("[setup] {name}: first build not queued: {reason}"));
        }
    }
    Ok(OJson::obj(vec![
        ("name", OJson::str(&name)),
        ("link", link_answer(&link)),
    ]))
}
