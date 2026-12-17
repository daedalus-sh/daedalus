//! Private readiness socket for the NixOS service adapter. Never mount
//! the app API, controller data or root socket into the edge container.
use crate::ipc::door::{Peer, Policy};
use crate::os;
use anyhow::{Context, Result};
use std::{path::Path, sync::Arc, time::Duration};

/// The uid a service adapter runs as, as this process sees it:
/// `DAEDALUS_<ROLE>_UID` (`EDGE`: the ingress and readiness adapter, which
/// dials the controller; `QUERY`: the metrics reader, which the controller
/// dials) when the host runs it as an unprivileged user of its own, else
/// this process's own uid. A value that does not parse, or root, admits
/// nobody.
pub(super) fn adapter_uid(role: &str) -> Option<u32> {
    match std::env::var(format!("DAEDALUS_{role}_UID")) {
        Ok(value) => value.parse().ok().filter(|uid| *uid != 0),
        Err(std::env::VarError::NotPresent) => os::own_uid(),
        Err(_) => None,
    }
}

/// The adapter's own user reaches the socket through its directory, which
/// the host makes traversable by the operator and the adapter's group
/// alone: the socket is then open (0666) and the peer check is the gate.
pub(super) fn open(path: &Path) -> Result<os::LocalSocket> {
    let own = os::own_uid().context("edge socket owner")?;
    let uid = adapter_uid("EDGE").context("DAEDALUS_EDGE_UID")?;
    let timeout = Duration::from_secs(2);
    let policy = Policy {
        what: "edge",
        allow: Arc::new(move |peer| peer == Some(&Peer::Uid(uid))),
        refusal: Arc::new(|_| "denied\n".into()),
        busy: "busy\n".into(),
        max_connections: 2,
        first_line: timeout,
        write_timeout: timeout,
        whole: Some(timeout),
        open_to_others: uid != own,
    };
    os::serve_local(path, &policy, |c| {
        let _ = daedalus_edge_protocol::respond(c.reader, c.writer);
    })
}
