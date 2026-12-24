//! Whether a paired device may ask what it asks by its token alone, read under
//! the enrollment witness; grants nothing (service/web/phone.rs).
use daedalus_controller_core::operations::Action;

/// Whether the paired device its token's digest names may do this action now.
pub(crate) fn device(digest: &[u8; 32], action: &Action) -> anyhow::Result<()> {
    use crate::controller::enrollment::host::Host;
    use anyhow::Context;
    use daedalus_store::Store;
    use std::{env, path::PathBuf};
    let path = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .context("missing enrollment path")
    };
    let identity =
        crate::identity::load_at(&crate::core::paths::data_dir().join(crate::identity::FILE))?;
    let file = path("DAEDALUS_CONTROLLER_STORE")?;
    let (authority, witness) = (
        path("DAEDALUS_ENROLLMENT_AUTHORITY")?,
        path("DAEDALUS_ENROLLMENT_WITNESS")?,
    );
    let mut store = Store::enrollment_reader(&file)?;
    let mut host = Host {
        authority: &authority,
        witness: &witness,
        identity: &identity,
        store: &mut store,
    };
    let (exchange, due) = host.inspect(|c, at| {
        let (_, exchange) = c.device_operation(digest, action, at)?;
        let (_, seen) = c
            .store
            .device_seen(&exchange)?
            .context("missing device record")?;
        let due = seen.is_none_or(|t| at - t >= 60);
        Ok((exchange, due))
    })?;
    if due {
        // Shown on the owner's list and decides nothing: a write that fails
        // never refuses the request it came with.
        let touched = Store::open(&file).and_then(|mut store| {
            Host {
                authority: &authority,
                witness: &witness,
                identity: &identity,
                store: &mut store,
            }
            .inspect(|c, at| c.store.touch_device(&exchange, at))
        });
        if let Err(error) = touched {
            tracing::debug!(%error, "a phone's last seen was not recorded");
        }
    }
    Ok(())
}
