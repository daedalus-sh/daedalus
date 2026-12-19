//! Temporary read-only compatibility for installed phones. This method uses
//! the existing credential-checked Unix API and grants no enrollment rights.
use super::wire::EnrollmentPhone;

#[cfg(target_os = "linux")]
pub(super) fn allowed(p: &EnrollmentPhone) -> anyhow::Result<bool> {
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
        s.preserved_phone(fence, &p.id, &p.digest)
    })
}

#[cfg(not(target_os = "linux"))]
pub(super) fn allowed(_: &EnrollmentPhone) -> anyhow::Result<bool> {
    Ok(false)
}

#[cfg(target_os = "linux")]
pub(super) fn device(p: &super::wire::EnrollmentDevice) -> anyhow::Result<String> {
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
    let mut store = Store::enrollment_reader(&path("DAEDALUS_CONTROLLER_STORE")?)?;
    Host {
        authority: &path("DAEDALUS_ENROLLMENT_AUTHORITY")?,
        witness: &path("DAEDALUS_ENROLLMENT_WITNESS")?,
        identity: &identity,
        generation,
        store: &mut store,
    }
    .inspect(|c, at| {
        let (key, _) = c.device_operation(&digest, &catalog, &endpoint, op, at)?;
        Ok(crate::identity::node_id_of(&key))
    })
}

#[cfg(not(target_os = "linux"))]
pub(super) fn device(_: &super::wire::EnrollmentDevice) -> anyhow::Result<String> {
    anyhow::bail!("no local enrollment")
}
