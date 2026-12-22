//! A declared call (D19): a call a module declares for its own page, made by
//! the modules reader (`agent/edge/src/modules.rs`), which holds the keys
//! and answers with the call's declared fields alone. The table nix renders
//! from every module's declaration (`DAEDALUS_MODULES_CALLS`) says which
//! instance serves a call: the container (`DAEDALUS_MODULES_SOCKET`) or the
//! host instance (`DAEDALUS_MODULES_HOST_SOCKET`), for the services on the
//! host's own network. Each is asked only when its peer is the reader's own
//! user: the container's adapter uid (`DAEDALUS_MODULES_UID`), the host
//! instance's dynamic user (the owner of its socket's directory, neither
//! root nor the controller's own).
use daedalus_queries::service::calls::{CallRequest, Table};
use std::sync::OnceLock;

/// The reply, at most (the reader's own cap).
const REPLY: usize = daedalus_queries::service::reader::REPLY;

fn table() -> Option<&'static Table> {
    static TABLE: OnceLock<Option<Table>> = OnceLock::new();
    TABLE
        .get_or_init(|| {
            let path = std::env::var_os("DAEDALUS_MODULES_CALLS")?;
            Table::parse(&std::fs::read(path).ok()?)
        })
        .as_ref()
}

/// One declared call the controller makes for itself: a host module's
/// declared page data (`tab.read`, service/web/boards/declared.rs), asked
/// of the reader. None where it is not declared or not answered.
pub(crate) fn declared(
    module: String,
    call: String,
    inputs: std::collections::BTreeMap<String, String>,
) -> Option<serde_json::Value> {
    let request = CallRequest {
        module,
        call,
        inputs,
    };
    let (_, service, _, _) = table()?.resolve(&request)?;
    ask(&request, service.on_host)
}

fn ask(request: &CallRequest, on_host: bool) -> Option<serde_json::Value> {
    use crate::os::neighbours::{blocking::UnixStream, neighbour, peer_uid};
    use std::io::{Read, Write};
    use std::time::Duration;
    let socket = std::env::var_os(if on_host {
        "DAEDALUS_MODULES_HOST_SOCKET"
    } else {
        "DAEDALUS_MODULES_SOCKET"
    })?;
    let socket = std::path::PathBuf::from(socket);
    let expected = if on_host {
        neighbour(&socket).ok()?
    } else {
        match std::env::var("DAEDALUS_MODULES_UID") {
            Ok(v) => v.parse().ok().filter(|u| *u != 0)?,
            Err(_) => return None,
        }
    };
    let mut stream = UnixStream::connect(&socket).ok()?;
    if peer_uid(&stream)? != expected {
        return None;
    }
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .ok()?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .ok()?;
    stream.write_all(&request.encode()).ok()?;
    let mut body = Vec::new();
    stream.take(REPLY as u64 + 1).read_to_end(&mut body).ok()?;
    if body.len() > REPLY {
        return None;
    }
    serde_json::from_slice(&body).ok()
}
