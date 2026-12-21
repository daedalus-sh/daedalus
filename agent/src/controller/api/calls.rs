//! `modules.call` (D19): a call a module declares for its own page, made by
//! the modules reader (`agent/edge/src/modules.rs`), which holds the keys
//! and answers with the call's declared fields alone. The table nix renders
//! from every module's declaration (`DAEDALUS_MODULES_CALLS`) says which
//! instance serves a call: the container (`DAEDALUS_MODULES_SOCKET`) or the
//! host instance (`DAEDALUS_MODULES_HOST_SOCKET`), for the services on the
//! host's own network. Each is asked only when its peer is the reader's own
//! user: the container's adapter uid (`DAEDALUS_MODULES_UID`), the host
//! instance's dynamic user (the owner of its socket's directory, neither
//! root nor the controller's own).
use super::{wire, ApiError, ErrorCode};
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

pub(super) fn call(p: wire::ModulesCall) -> Result<wire::ModuleCalled, ApiError> {
    let request = CallRequest {
        module: p.module,
        call: p.call,
        inputs: p.inputs,
    };
    let table = table()
        .ok_or_else(|| ApiError::new(ErrorCode::Unavailable, "no declared calls on this box"))?;
    let Some((_, service, _, _)) = table.resolve(&request) else {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            format!(
                "`modules.call`: `{}.{}` with these inputs is not declared",
                request.module, request.call
            ),
        ));
    };
    Ok(wire::ModuleCalled {
        value: ask(&request, service.on_host).unwrap_or(serde_json::Value::Null),
    })
}

/// One declared call the controller makes for itself: a host module's
/// declared page data (`tab.read`, service/web/boards/declared.rs), asked
/// of the same reader, under the same table, fence and timeouts as
/// `modules.call`. None where it is not declared or not answered.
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

#[cfg(target_os = "linux")]
fn ask(request: &CallRequest, on_host: bool) -> Option<serde_json::Value> {
    use std::io::{Read, Write};
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;
    let socket = std::env::var_os(if on_host {
        "DAEDALUS_MODULES_HOST_SOCKET"
    } else {
        "DAEDALUS_MODULES_SOCKET"
    })?;
    let socket = std::path::PathBuf::from(socket);
    let own = std::fs::metadata("/proc/self").ok()?.uid();
    let expected = if on_host {
        let owner = std::fs::metadata(socket.parent()?).ok()?.uid();
        (owner != 0 && owner != own).then_some(owner)?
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

#[cfg(target_os = "linux")]
fn peer_uid(stream: &std::os::unix::net::UnixStream) -> Option<u32> {
    use std::os::fd::AsRawFd;
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: SO_PEERCRED fills a ucred of the length given.
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    (rc == 0).then_some(cred.uid)
}

#[cfg(not(target_os = "linux"))]
fn ask(_: &CallRequest, _: bool) -> Option<serde_json::Value> {
    None
}
