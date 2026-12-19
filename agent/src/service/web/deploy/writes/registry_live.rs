//! Registry mutations behind a live, authorized deploy grant. Read the
//! publishing facts and commit the app edit while holding the helper's site
//! lock. Release it before talking to GitHub or asking the helper to publish.
use super::super::{files, hook, reads, settlement};
use super::{now_ms, owned, registry, OJson, OpError, Reply, Value};
use anyhow::{ensure, Context, Result};
use daedalus_deploy::{
    apps::{self, App, RegisterHost, RegisterRequest, RetryHost},
    builds::is_app_name,
    create::{self, CreateHost, InstallationRepo, LinkHost},
    desired::PublicClientSettings,
    ledger::{owned::source::Publishing, Ledger},
    webhook::owned::Host as _,
};
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io::{ErrorKind, Read},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    sync::Mutex,
};

// Serialize create through its pin and first build. A delete and recreate
// must not let a new app inherit an earlier create request's first build.
// The ownership fence separately prevents a second controller generation.
static EDIT: Mutex<()> = Mutex::new(());

fn regular(path: &Path) -> std::io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(file)
}
fn lock(path: &Path) -> Result<File> {
    let file = regular(path)?;
    file.try_lock()?;
    Ok(file)
}
pub(crate) fn site_lock() -> Result<File> {
    lock(&files::path("DAEDALUS_DEPLOY_SITE_LOCK").context("missing site lock")?)
}

// Only inspect key names in the encrypted dotenv, never decrypt it or
// include a line or its contents in diagnostics. Missing is normal. All
// other failures must block an env edit instead of assuming no collision.
fn names(site: &Path, name: &str) -> Result<Vec<String>> {
    ensure!(is_app_name(name), "invalid app name");
    let mut dir = site.to_path_buf();
    for part in ["vault", "apps"] {
        dir.push(part);
        match dir.symlink_metadata() {
            Ok(m) => ensure!(m.is_dir(), "invalid vault directory"),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
            Err(_) => anyhow::bail!("unreadable vault directory"),
        }
    }
    let file = match regular(&dir.join(format!("{name}-env.sops"))) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
        Err(_) => anyhow::bail!("unreadable encrypted environment"),
    };
    const MAX: u64 = 8 << 20;
    let mut text = String::new();
    file.take(MAX + 1).read_to_string(&mut text)?;
    ensure!(text.len() as u64 <= MAX, "oversize encrypted environment");
    Ok(text
        .lines()
        .filter_map(|line| {
            let (key, _) = line.split_once('=')?;
            registry::secret_key_error(Some(&Value::String(key.into())))
                .is_none()
                .then(|| key.to_owned())
        })
        .collect())
}
pub(crate) fn discard_manifest() -> Result<Vec<apps::ManifestEntry>> {
    reads::manifest().map_err(|_| anyhow::anyhow!("missing app manifest"))
}
pub(crate) fn sealed_keys(name: &str) -> Result<Vec<String>> {
    names(
        &files::path("DAEDALUS_CONTROLLER_SITE").context("missing site")?,
        name,
    )
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Published {
    taken_hostnames: Vec<String>,
    reserved_labels: BTreeMap<String, String>,
}

fn edit<T>(
    name: &str,
    environment: bool,
    write: impl FnOnce(&Publishing<'_>) -> Result<T>,
) -> Result<T> {
    let _site = site_lock()?;
    let base_domain = std::env::var("DAEDALUS_DEPLOY_BASE_DOMAIN")?;
    ensure!(!base_domain.is_empty(), "missing domain");
    let published: Published = serde_json::from_value(
        files::snapshot(files::export("publishing.json"), &[1.])
            .context("missing publishing facts")?
            .value(),
    )?;
    let manifest_names = reads::manifest()
        .map_err(|_| anyhow::anyhow!("missing app manifest"))?
        .into_iter()
        .map(|m| m.name)
        .collect::<Vec<_>>();
    let doc = files::snapshot(files::export("apps.json"), &[1.])
        .context("missing app policy")?
        .value();
    let policy = PublicClientSettings::from_export(&doc);
    let secret_keys = if environment {
        sealed_keys(name)?
    } else {
        vec![]
    };
    write(&Publishing {
        base_domain: &base_domain,
        taken_hostnames: &published.taken_hostnames,
        reserved_labels: &published.reserved_labels,
        manifest_names: &manifest_names,
        secret_keys: &secret_keys,
        policy: &policy,
    })
}

fn saved() -> OJson {
    OJson::obj(vec![("ok", OJson::Bool(true))])
}

fn save_fields(
    ledger: &mut Ledger,
    name: &str,
    patch: &registry::Ordered,
) -> Result<registry::Saved, String> {
    use daedalus_deploy::ledger::owned::source::SaveRefusal;
    let _guard = EDIT.try_lock().map_err(|_| "busy".to_owned())?;
    edit(name, patch.get("env").is_some(), |facts| {
        ledger.save_owned_app(name, patch, facts, now_ms())
    })
    .map_err(|error| match error.downcast::<SaveRefusal>() {
        Ok(reason) => reason.0,
        Err(_) => "save refused".into(),
    })
}

pub(super) async fn save(input: Value, name: String, patch: registry::Ordered) -> Reply {
    owned::execute_raw(
        "registry.save_app",
        format!("deploy/app/{name}"),
        input,
        move |ledger, _| Ok(save_fields(ledger, &name, &patch).map(|_| saved())),
    )
    .await
}

/// app.update returns the validated field names in submitted order.
/// Keep untrusted record values out of durable request fingerprints.
pub(in crate::service::web) async fn update(name: String, patch: registry::Ordered) -> Reply {
    let fields = patch.0.iter().map(|(k, _)| k).collect::<Vec<_>>();
    let intent = serde_json::json!({"name":name,"fields":fields});
    owned::execute(
        "registry.save_app",
        format!("deploy/app/{name}"),
        intent,
        move |ledger, _| Ok(save_fields(ledger, &name, &patch).map(|saved| reads::ordered(&saved))),
    )
    .await
}

pub(super) async fn delete(input: Value, name: String) -> Reply {
    owned::execute_raw(
        "registry.delete_app",
        format!("deploy/app/{name}"),
        input,
        move |ledger, actor| {
            let Ok(_guard) = EDIT.try_lock() else {
                return Ok(Err("busy".into()));
            };
            {
                let Ok(_lock) = site_lock() else {
                    return Ok(Err("site busy".into()));
                };
                if ledger.delete_owned_app(&name).is_err() {
                    return Ok(Err("delete refused".into()));
                }
            }
            // As in deleteAppFn, deletion stands if registration must wait.
            if let Ok(mut host) = settlement::new() {
                let _ = apps::register_awaiting(&mut host, actor);
            }
            Ok(Ok(saved()))
        },
    )
    .await
}

pub(super) async fn retry(input: Value, name: String) -> Reply {
    owned::execute(
        "registry.retry_app_setup",
        format!("deploy/app/{name}"),
        input,
        move |_, actor| {
            let Ok(_guard) = EDIT.try_lock() else {
                return Ok(Err("Registry busy. Try again.".into()));
            };
            let Ok(mut host) = settlement::new() else {
                return Ok(Err("Setup is unavailable.".into()));
            };
            Ok(apps::retry_setup(&mut host, &name, actor).map(|_| OJson::Null))
        },
    )
    .await
}

pub(super) async fn create(input: Value, fields: serde_json::Map<String, Value>) -> Reply {
    let new = registry::validate_new_app(&fields).map_err(|_| OpError::Failed)?;
    let name = new
        .name
        .trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
        .to_lowercase();
    if !is_app_name(&name) {
        return Err(OpError::Failed);
    }
    owned::execute_raw(
        "registry.create_app",
        format!("deploy/app/{name}"),
        input,
        move |ledger, actor| {
            let Ok(_guard) = EDIT.try_lock() else {
                return Ok(Err("busy".into()));
            };
            let mut host = Create {
                ledger,
                setup: None,
            };
            Ok(create::create_app(&mut host, &fields, actor))
        },
    )
    .await
}

struct Create<'a> {
    ledger: &'a mut Ledger,
    setup: Option<settlement::Host>,
}
impl CreateHost for Create<'_> {
    fn create(&mut self, new: &registry::NewApp) -> Result<String, String> {
        let name = edit(&new.name, false, |facts| {
            self.ledger.create_owned_app(new, facts, now_ms())
        })
        .map_err(|_| "create refused")?;
        // This snapshot must include the committed new row. A read failure
        // after insertion keeps the row and reports a failed link.
        self.setup = settlement::new().ok();
        Ok(name)
    }
    fn get_app(&mut self, name: &str) -> Option<App> {
        self.setup.as_mut()?.get_app(name)
    }
    fn build_now(&mut self, name: &str, actor: &str) -> Result<(), String> {
        self.setup
            .as_mut()
            .ok_or("setup unavailable")?
            .build_now(name, actor)
    }
    fn warn(&mut self, _: &str) {
        tracing::warn!("new app awaits setup")
    }
}
impl LinkHost for Create<'_> {
    fn installation_repos(&mut self) -> Result<Vec<InstallationRepo>, String> {
        hook::Inputs::new()
            .listing()
            .map_err(|_| "The installation listing is unavailable.".into())
    }
    fn pin_repo(&mut self, id: &str, repo: i64) -> bool {
        self.ledger.pin_repository(id, repo).unwrap_or(false)
    }
    fn pinned_repo(&mut self, name: &str) -> Option<i64> {
        let record = self.get_app(name)?;
        self.ledger
            .owned_apps()
            .ok()?
            .into_iter()
            .find(|a| a.id == record.id)?
            .github_repo_id
    }
    fn log(&mut self, _: &str) {
        tracing::info!("new app linked to its repository")
    }
}
impl RegisterHost for Create<'_> {
    fn public_client_settings(&self) -> PublicClientSettings {
        self.setup
            .as_ref()
            .map(RegisterHost::public_client_settings)
            .unwrap_or_default()
    }
    fn list_apps(&mut self) -> Vec<App> {
        self.setup
            .as_mut()
            .map(RegisterHost::list_apps)
            .unwrap_or_default()
    }
    fn committed_registry(&mut self) -> Option<String> {
        self.setup.as_mut()?.committed_registry()
    }
    fn commit_switch(&mut self) -> Value {
        self.setup
            .as_mut()
            .map(RegisterHost::commit_switch)
            .unwrap_or(Value::Null)
    }
    fn remember_register(&mut self, text: &str) {
        if let Some(host) = &mut self.setup {
            host.remember_register(text)
        }
    }
    fn start_register(&mut self, input: &RegisterRequest) -> Result<String, String> {
        self.setup
            .as_mut()
            .ok_or("setup unavailable")?
            .start_register(input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_site_lock_must_exist_and_exclude_other_descriptors() -> Result<()> {
        let path = std::env::temp_dir().join(crate::util::mint_id());
        assert!(lock(&path).is_err());
        File::create_new(&path)?;
        let holder = lock(&path)?;
        assert!(lock(&path).is_err());
        drop(holder);
        drop(lock(&path)?);
        std::fs::remove_file(path)?;
        Ok(())
    }

    #[test]
    fn read_only_valid_encrypted_key_names_and_reject_links() -> Result<()> {
        let site = std::env::temp_dir().join(crate::util::mint_id());
        let dir = site.join("vault/apps");
        std::fs::create_dir_all(&dir)?;
        assert!(names(&site, "demo")?.is_empty());
        assert!(names(&site, "../escape").is_err());
        let path = dir.join("demo-env.sops");
        std::fs::write(
            &path,
            "ALPHA=ENC[fixture]\nsops_mac=fixture\nBAD NAME=s\n_B=ENC[other]\n",
        )?;
        assert_eq!(names(&site, "demo")?, ["ALPHA", "_B"]);
        std::os::unix::fs::symlink(&path, dir.join("alias-env.sops"))?;
        assert!(names(&site, "alias").is_err());
        std::fs::remove_dir_all(site)?;
        Ok(())
    }
}

#[cfg(test)]
mod fixture;
