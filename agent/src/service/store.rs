//! An unavailable future store must not prevent agent links, recovery,
//! or the legacy app from starting during the side-by-side migration.
use daedalus_store::{catalog::Catalog, Store};
use std::path::PathBuf;

pub(super) fn open() -> Option<Store> {
    let file = PathBuf::from(std::env::var_os("DAEDALUS_CONTROLLER_STORE")?);
    let store = match Store::open(&file) {
        Ok(db) => db,
        Err(error) => {
            tracing::error!(%error, "controller store unavailable");
            return None;
        }
    };
    tracing::info!("controller store ready");
    if let (Some(site), Some(export)) = (
        std::env::var_os("DAEDALUS_CONTROLLER_SITE"),
        std::env::var_os("DAEDALUS_CONTROLLER_EXPORT"),
    ) {
        // Read-only compatibility check. At boot the exporter can start
        // later than core. Never treat missing input as an empty site.
        match Catalog::load(site.as_ref(), export.as_ref()) {
            Ok(view) => tracing::info!(
                modules = view.modules.modules.len(),
                apps = view.apps.apps.len(),
                "controller inventory read"
            ),
            Err(error) => tracing::warn!(%error,"controller inventory unavailable"),
        }
    }
    Some(store)
}
