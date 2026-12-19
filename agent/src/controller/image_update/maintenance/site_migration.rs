//! Engine update: read only the locked candidate's data contract. The caller
//! supplies a private, disposable checkout. No hooks, scripts, filenames or
//! patch paths come from the candidate. Nix still validates the resolved
//! options, private settings, effective network plan and vault references.
//! Commit these changes and flake.lock together or discard the entire copy.
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

mod schema;
#[cfg(test)]
mod tests;
mod unique;

const CONTRACT: &str = "agent/updates/src/site-files.json";
const CURRENT: &[u8] = include_bytes!("../../../../updates/src/site-files.json");
const LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum SiteFile {
    Site,
    Infrastructure,
    Modules,
    Network,
    Nodes,
    Storage,
    Images,
    Apps,
    Dispatch,
}
impl SiteFile {
    const ALL: [Self; 9] = [
        Self::Site,
        Self::Infrastructure,
        Self::Modules,
        Self::Network,
        Self::Nodes,
        Self::Storage,
        Self::Images,
        Self::Apps,
        Self::Dispatch,
    ];
    pub fn path(self) -> &'static str {
        match self {
            Self::Site => "site/site.json",
            Self::Infrastructure => "site/infrastructure.json",
            Self::Modules => "site/modules.json",
            Self::Network => "site/network.json",
            Self::Nodes => "site/nodes.json",
            Self::Storage => "site/storage.json",
            Self::Images => "site/images.lock.json",
            Self::Apps => "site/apps.json",
            Self::Dispatch => "site/dispatch.json",
        }
    }
    fn name(self) -> &'static str {
        &self.path()["site/".len()..]
    }
}

pub struct Change {
    pub file: SiteFile,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
}

type Hash = [u8; 32];
pub struct Migration {
    pub changes: Vec<Change>,
    pub inactive: Vec<String>,
    hashes: BTreeMap<SiteFile, Option<Hash>>,
}

fn hash(bytes: &[u8]) -> Hash {
    Sha256::digest(bytes).into()
}

impl Migration {
    /// Validate all slots, including absences and files the migration left alone.
    pub fn verify(&self, checkout: &Path, migrated: bool) -> Result<()> {
        directory(checkout)?;
        directory(&checkout.join("site"))?;
        for (&file, &original) in &self.hashes {
            let expected = if migrated {
                self.changes
                    .iter()
                    .find(|c| c.file == file)
                    .map(|c| hash(&c.after))
                    .or(original)
            } else {
                original
            };
            let actual = read(&checkout.join(file.path()))?.as_deref().map(hash);
            ensure!(actual == expected, "{} changed since preview", file.path());
        }
        Ok(())
    }
}

fn directory(path: &Path) -> Result<()> {
    ensure!(
        path.symlink_metadata()?.is_dir(),
        "expected a directory, not a link"
    );
    Ok(())
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    let file = match File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    ensure!(file.metadata()?.is_file(), "expected a regular site file");
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= LIMIT, "oversized site input");
    Ok(Some(bytes))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Contract {
    format: u32,
    files: BTreeMap<String, Rule>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    min: u32,
    max: u32,
    legacy: Vec<u32>,
    required: BTreeMap<String, String>,
    optional: BTreeMap<String, String>,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    from: u32,
    defaults: Map<String, Value>,
}

impl Contract {
    fn parse(bytes: &[u8]) -> Result<Self> {
        serde_json::from_value(unique::parse(bytes)?)
            .map_err(|_| anyhow::anyhow!("invalid site contract"))
    }

    fn load(engine: &Path) -> Result<Self> {
        directory(engine)?;
        for dir in ["agent", "agent/updates", "agent/updates/src"] {
            directory(&engine.join(dir))?;
        }
        let bytes = read(&engine.join(CONTRACT))?.context("missing engine site contract")?;
        let release = Self::parse(&bytes)?;
        let base = Self::parse(CURRENT)?;
        ensure!(
            release.format == 1 && release.files.len() == SiteFile::ALL.len(),
            "unsupported site contract or file set"
        );
        for file in SiteFile::ALL {
            let rule = release
                .files
                .get(file.name())
                .context("incomplete site contract")?;
            rule.check(&base.files[file.name()])
                .with_context(|| file.path())?;
        }
        Ok(release)
    }
}

impl Rule {
    fn check(&self, base: &Self) -> Result<()> {
        ensure!(
            self.min >= 1
                && self.min <= self.max
                && self.max <= 64
                && self.steps.len() == (self.max - 1) as usize,
            "unsupported version range or incomplete steps"
        );
        ensure!(
            self.required == base.required
                && self.optional == base.optional
                && (self.legacy.is_empty() || self.legacy == base.legacy),
            "unsupported base schema"
        );
        let mut names: BTreeSet<&str> = ["managedBy", "version", "schemaVersion", "_type"]
            .into_iter()
            .chain(
                self.required
                    .keys()
                    .chain(self.optional.keys())
                    .map(String::as_str),
            )
            .collect();
        for (i, step) in self.steps.iter().enumerate() {
            ensure!(
                step.from == i as u32 + 1,
                "steps must be consecutive from v1"
            );
            for (key, default) in &step.defaults {
                ensure!(
                    key.starts_with(|c: char| c.is_ascii_alphabetic())
                        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        && names.insert(key)
                        && !default.is_null(),
                    "invalid or conflicting default"
                );
            }
        }
        Ok(())
    }

    fn plan(
        &self,
        file: SiteFile,
        bytes: &[u8],
        catalog: &mut schema::Catalog,
    ) -> Result<Option<Vec<u8>>> {
        let mut doc = unique::parse(bytes)?;
        let body = doc.as_object_mut().context("expected a JSON object")?;
        if !body.contains_key("managedBy") && !body.contains_key("version") {
            let legacy = body
                .get("schemaVersion")
                .and_then(Value::as_u64)
                .context("missing managed header")?;
            ensure!(
                self.legacy.iter().any(|&v| u64::from(v) == legacy),
                "unlisted legacy format"
            );
            schema::legacy(file, &doc, bytes, catalog)?;
            return Ok(None);
        }
        let version = body
            .remove("version")
            .and_then(|v| v.as_u64())
            .and_then(|v| u32::try_from(v).ok())
            .context("expected integer version")?;
        let header = format!("{{\"managedBy\":\"daedalus\",\"version\":{version},");
        ensure!(
            body.remove("managedBy").is_some_and(|v| v == "daedalus")
                && bytes.starts_with(header.as_bytes())
                && bytes.ends_with(b"\n"),
            "invalid managed header or missing newline"
        );
        ensure!(
            version >= 1 && version <= self.max,
            "unsupported version or downgrade"
        );
        for key in self.required.keys() {
            ensure!(body.contains_key(key), "missing {key}");
        }
        for (key, value) in body.iter() {
            if let Some(kind) = self.required.get(key).or_else(|| self.optional.get(key)) {
                ensure!(
                    match kind.as_str() {
                        "object" => value.is_object(),
                        "integer" => value.is_u64(),
                        _ => false,
                    },
                    "invalid {key}"
                );
            } else {
                let default = self
                    .steps
                    .iter()
                    .take((version - 1) as usize)
                    .find_map(|s| s.defaults.get(key));
                ensure!(default.is_some_and(|d|std::mem::discriminant(d)==std::mem::discriminant(value)), "unknown or invalid field {}",schema::field(key));
            }
        }
        schema::managed(file, body, bytes, version, catalog)?;
        if version >= self.min {
            return Ok(None);
        }
        // A step can only add new optional root keys. Existing data (including
        // unknown disabled modules and array order) always survives unchanged.
        for step in &self.steps[(version - 1) as usize..(self.min - 1) as usize] {
            for (key, default) in &step.defaults {
                ensure!(
                    body.insert(key.clone(), default.clone()).is_none(),
                    "migration would overwrite a field"
                );
            }
        }
        let after =
            daedalus_controller_core::site_modules::render_version(body, self.min).into_bytes();
        ensure!(after.len() as u64 <= LIMIT, "oversized migration");
        Ok(Some(after))
    }
}

pub fn migrate(candidate_engine: &Path, staged_checkout: &Path) -> Result<Migration> {
    let contract = Contract::load(candidate_engine).context(CONTRACT)?;
    directory(staged_checkout)?;
    ensure!(
        matches!(staged_checkout.join(".git").symlink_metadata(),Err(e) if e.kind()==ErrorKind::NotFound),
        "migration requires a disposable archive without .git"
    );
    directory(&staged_checkout.join("site"))?;
    let mut catalog = schema::Catalog::load(candidate_engine, staged_checkout)?;
    let mut changes = Vec::new();
    let mut hashes = BTreeMap::new();
    for file in SiteFile::ALL {
        let before = read(&staged_checkout.join(file.path())).with_context(|| file.path())?;
        hashes.insert(file, before.as_deref().map(hash));
        let Some(before) = before else {
            ensure!(file != SiteFile::Site, "missing site/site.json");
            continue;
        };
        if let Some(after) = contract.files[file.name()]
            .plan(file, &before, &mut catalog)
            .with_context(|| file.path())?
        {
            changes.push(Change {
                file,
                before,
                after,
            });
        }
    }
    let plan = Migration {
        changes,
        inactive: catalog.inactive.into_iter().collect(),
        hashes,
    };
    plan.verify(staged_checkout, false)?;
    // Never edit a hard-linked source inode. A failed stage is disposable:
    // no partial result is returned for committing or building.
    for c in &plan.changes {
        let path = staged_checkout.join(c.file.path());
        let tmp = path.with_extension("json.migrating");
        let mut out = File::options()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)?;
        out.write_all(&c.after)?;
        out.sync_all()?;
        fs::rename(tmp, path)?;
    }
    plan.verify(staged_checkout, true)?;
    Ok(plan)
}

/// Keep the exact preview stable across the separate build and commit
/// processes. Include absent files, unrelated managed inputs and the lock.
/// A digest never authenticates the bytes: the caller separately checks the
/// base commit and keeps the expected hashes in private run state.
fn fingerprint(checkout: &Path) -> Result<String> {
    directory(checkout)?;
    directory(&checkout.join("site"))?;
    let mut digest = Sha256::new();
    digest.update(b"daedalus-site-preview-v1\0");
    for path in SiteFile::ALL
        .map(SiteFile::path)
        .into_iter()
        .chain(["flake.lock"])
    {
        let bytes = read(&checkout.join(path)).with_context(|| path)?;
        digest.update((path.len() as u64).to_be_bytes());
        digest.update(path.as_bytes());
        digest.update([u8::from(bytes.is_some())]);
        let data = bytes.as_deref().unwrap_or_default();
        digest.update((data.len() as u64).to_be_bytes());
        digest.update(data);
    }
    Ok(format!("{:x}", digest.finalize()))
}

/// Helper protocol: stdout carries only the requested digest or changed
/// relative filenames. Diagnostics belong to stderr, never in a Git path list.
pub fn run(args: &[String]) -> Result<()> {
    let [engine, stage] = args else {
        anyhow::bail!("expected locked engine and staged checkout")
    };
    if engine == "--fingerprint" {
        println!("{}", fingerprint(Path::new(stage))?);
        return Ok(());
    }
    let plan = migrate(Path::new(engine), Path::new(stage))?;
    for id in &plan.inactive {
        eprintln!("site/modules.json modules.{id}: disabled module unavailable");
    }
    for change in plan.changes {
        println!("{}", change.file.path());
    }
    Ok(())
}
