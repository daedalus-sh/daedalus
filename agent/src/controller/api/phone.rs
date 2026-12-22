//! Which device or installed phone a phone API request comes from, read under
//! the enrollment witness; grants nothing (service/web/phone/door.rs).

#[cfg(target_os = "linux")]
fn preserved_by<T>(
    read: impl FnOnce(&mut daedalus_store::Store, daedalus_store::ownership::Fence) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    use crate::controller::authority::Authority;
    use anyhow::{ensure, Context};
    use daedalus_store::{ownership::Executor, Store};
    use std::{env, path::PathBuf};
    let path = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .context("missing enrollment path")
    };
    let generation: i64 = env::var("DAEDALUS_ENROLLMENT_GENERATION")?.parse()?;
    ensure!(generation > 0, "invalid generation");
    let identity =
        crate::identity::load_at(&crate::core::paths::data_dir().join(crate::identity::FILE))?;
    let authority = Authority::load(&path("DAEDALUS_ENROLLMENT_AUTHORITY")?, &identity)?;
    let fence = authority.fence(Executor::Rust, generation);
    let mut store = Store::enrollment_reader(&path("DAEDALUS_CONTROLLER_STORE")?)?;
    store.with_current_sessions(&path("DAEDALUS_ENROLLMENT_WITNESS")?, fence, |s| {
        read(s, fence)
    })
}

/// The machine an installed phone's token digest names, as the phone API
/// shows it: its id, its display name (or hostname) and its system.
#[cfg(target_os = "linux")]
pub(crate) fn preserved(digest: &str) -> anyhow::Result<Option<(String, String, String)>> {
    let machine = preserved_by(|s, fence| s.preserved_machine(fence, digest))?;
    Ok(machine.and_then(|m| {
        let text = |k: &str| m.get(k).and_then(serde_json::Value::as_str);
        let name = m
            .get("policy")
            .and_then(|p| p.get("displayName"))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .or(text("hostname"))?;
        Some((text("id")?.into(), name.into(), text("os")?.into()))
    }))
}
#[cfg(not(target_os = "linux"))]
pub(crate) fn preserved(_: &str) -> anyhow::Result<Option<(String, String, String)>> {
    Ok(None)
}

/// The paired phone its token digest names, allowed this operation now: its
/// id, and the name its owner approved it under.
#[cfg(target_os = "linux")]
pub(crate) fn device(p: &super::wire::EnrollmentDevice) -> anyhow::Result<(String, String)> {
    use crate::controller::enrollment::host::Host;
    use anyhow::{ensure, Context};
    use daedalus_controller_core::operations::{Catalog, Endpoint};
    use daedalus_store::Store;
    use std::{env, path::PathBuf};
    let path = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .context("missing enrollment path")
    };
    let generation: i64 = env::var("DAEDALUS_ENROLLMENT_GENERATION")?.parse()?;
    ensure!(
        generation > 0 && p.digest.len() == 64,
        "invalid device lookup"
    );
    let mut digest = [0; 32];
    hex::decode_to_slice(&p.digest, &mut digest)?;
    let catalog = Catalog::load().map_err(anyhow::Error::msg)?;
    let endpoint = Endpoint::Phone {
        method: p.method.clone(),
        route: p.route.clone(),
    };
    let mut ops = catalog
        .phone_operations()
        .filter(|(e, _)| *e == &endpoint)
        .map(|(_, op)| op);
    let first = ops.next().context("unknown phone route")?;
    let op = if ops.next().is_none() {
        ensure!(p.operation.is_none(), "unexpected phone operation");
        first
    } else {
        p.operation.as_deref().context("missing phone operation")?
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
        generation,
        store: &mut store,
    };
    let (id, exchange, name, due) = host.inspect(|c, at| {
        let (key, exchange) = c.device_operation(&digest, &catalog, &endpoint, op, at)?;
        let (name, seen) = c
            .store
            .device_seen(&exchange)?
            .context("missing device record")?;
        let due = seen.is_none_or(|t| at - t >= 60);
        Ok((crate::identity::node_id_of(&key), exchange, name, due))
    })?;
    if due {
        // Shown on the owner's list and decides nothing: a write that fails
        // never refuses the request it came with.
        let touched = Store::open(&file).and_then(|mut store| {
            Host {
                authority: &authority,
                witness: &witness,
                identity: &identity,
                generation,
                store: &mut store,
            }
            .inspect(|c, at| c.store.touch_device(&exchange, at))
        });
        if let Err(error) = touched {
            tracing::debug!(%error, "a phone's last seen was not recorded");
        }
    }
    Ok((id, name))
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn device(_: &super::wire::EnrollmentDevice) -> anyhow::Result<(String, String)> {
    anyhow::bail!("no local enrollment")
}
