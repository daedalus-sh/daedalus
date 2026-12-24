//! An unavailable future store must not prevent agent links, recovery,
//! or the legacy app from starting during the side-by-side migration.
use daedalus_store::Store;
use std::path::PathBuf;

pub(super) fn open() -> Option<Store> {
    let file = PathBuf::from(std::env::var_os("DAEDALUS_CONTROLLER_STORE")?);
    let mut store = match Store::open(&file) {
        Ok(db) => db,
        Err(error) => {
            tracing::error!(%error, "controller store unavailable");
            return None;
        }
    };
    tracing::info!("controller store ready");
    first_server_parts(&mut store);
    Some(store)
}

/// What the server is built of, handed over once by the host as
/// `{"case":"<id>", …}`: read while the store never held a part, never again.
fn first_server_parts(store: &mut Store) {
    let Ok(chosen) = std::env::var("DAEDALUS_SERVER_PARTS") else {
        return;
    };
    let done = serde_json::from_str(&chosen)
        .map_err(anyhow::Error::from)
        .and_then(|chosen| store.first_server_parts(&chosen));
    match done {
        Ok(true) => tracing::info!("the server's parts are taken from the host"),
        Ok(false) => {}
        Err(error) => tracing::warn!(%error, "the host's parts of the server are not taken"),
    }
}
