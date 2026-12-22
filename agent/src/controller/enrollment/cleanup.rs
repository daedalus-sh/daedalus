//! Revisit interrupted provisioning and withdrawn grants. Provisioning and
//! removal share the witness lock, including provider calls. Never acknowledge
//! a timeout, an unverified peer, or a missing provider as a successful removal.
use super::{host::Host, Identity, Store};
use crate::{
    controller::{authority::Authority, vpn::Provider},
    util::Shutdown,
};
use anyhow::{ensure, Context, Result};
use std::{env, path::PathBuf, time::Duration};

struct Worker {
    authority: PathBuf,
    witness: PathBuf,
    file: PathBuf,
    identity: Identity,
    provider: Option<Provider>,
}

impl Worker {
    fn poll(&self) -> Result<()> {
        ensure!(
            self.file.symlink_metadata()?.is_file(),
            "missing enrollment store"
        );
        let mut db = Store::enrollment_reader(&self.file)?;
        let mut host = Host {
            authority: &self.authority,
            witness: &self.witness,
            identity: &self.identity,
            store: &mut db,
        };
        let (signed, legacy) = host.inspect(|c, _| {
            let a = c.authority();
            Ok((
                !c.store.outstanding_enrollments(&a)?.is_empty(),
                !c.store.withdrawn_tunnels(c.epoch)?.is_empty(),
            ))
        })?;
        if !signed && !legacy {
            return Ok(());
        }
        let mut db = Store::open(&self.file)?;
        let mut host = Host {
            authority: &self.authority,
            witness: &self.witness,
            identity: &self.identity,
            store: &mut db,
        };
        let signed_result = if signed {
            host.reconcile(|exchange, peer| {
                self.provider
                    .as_ref()
                    .context("missing VPN adapter")?
                    .remove(exchange, peer)
            })
            .map(|_| ())
        } else {
            Ok(())
        };
        if legacy {
            let provider = self.provider.as_ref().context("missing VPN adapter")?;
            let a = Authority::load(&self.authority, &self.identity)?;
            let epoch = a.epoch();
            db.witnessed_enrollment(&self.witness, epoch, |store| {
                provider.withdraw_legacy(store, epoch)
            })?;
        }
        signed_result
    }
}

fn configured(identity: Identity) -> Result<Worker> {
    let path = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .context("missing enrollment path")
    };
    Ok(Worker {
        identity,
        file: path("DAEDALUS_CONTROLLER_STORE")?,
        authority: path("DAEDALUS_ENROLLMENT_AUTHORITY")?,
        witness: path("DAEDALUS_ENROLLMENT_WITNESS")?,
        provider: Provider::configured()?,
    })
}

/// A witnessed machine withdrawal must not report success before the
/// provider confirms removal. Retry independently of the caller on failure.
pub(crate) fn after_withdrawal() -> Result<()> {
    let id = crate::identity::load_at(&crate::core::paths::data_dir().join(crate::identity::FILE))?;
    configured(id)?
        .poll()
        .context("withdrawal recorded, tunnel cleanup pending")
}

pub fn start(identity: Identity, stop: &Shutdown) -> Result<()> {
    if env::var_os("DAEDALUS_ENROLLMENT_AUTHORITY").is_none() {
        return Ok(());
    }
    let worker = configured(identity)?;
    let stop = stop.clone();
    std::thread::Builder::new()
        .name("enrollment-cleanup".into())
        .spawn(move || {
            let mut failing: Option<String> = None;
            loop {
                let failed = worker.poll().err().map(|e| {
                    if daedalus_store::from_store(&e) {
                        crate::service::faults::store_error("cleanup");
                    }
                    format!("{e:#}")
                });
                match &failed {
                    Some(error) if failing.as_ref() != Some(error) => {
                        tracing::warn!(%error, "enrollment cleanup incomplete, retrying");
                    }
                    None if failing.is_some() => tracing::info!("enrollment cleanup recovered"),
                    _ => {}
                }
                failing = failed;
                if stop.wait(Duration::from_secs(5)) {
                    break;
                }
            }
        })?;
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
pub(crate) fn poll_without_provider(host: &super::host::Host<'_>, file: PathBuf) -> Result<()> {
    Worker {
        authority: host.authority.to_owned(),
        witness: host.witness.to_owned(),
        identity: host.identity.clone(),
        file,
        provider: None,
    }
    .poll()
}
