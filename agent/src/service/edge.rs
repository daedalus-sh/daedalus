//! Private readiness socket for the NixOS service adapter. Never mount
//! the app API, controller data or root socket into the edge container.
use crate::ipc::door::{Peer, Policy};
use crate::os;
use anyhow::{Context, Result};
use std::{path::Path, sync::Arc, time::Duration};

pub(super) fn open(path: &Path) -> Result<os::LocalSocket> {
    let uid = os::own_uid().context("edge socket owner")?;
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
        open_to_others: false,
    };
    os::serve_local(path, &policy, |c| {
        let _ = daedalus_edge_protocol::respond(c.reader, c.writer);
    })
}
