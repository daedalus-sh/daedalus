//! Service adapter readiness and optional private HTTP ingress.
#![forbid(unsafe_code)]
mod cloudflare;
mod daily;
mod deploy;
mod diagnostics;
mod feed;
mod host;
mod ingress;
mod listener;
mod models;
mod modules;
mod outbound;
mod registration;
mod reporting;
mod runners;
mod services;
mod sources;
mod viewer;
mod vpn;
mod webhook;
use std::{io, os::unix::net::UnixStream, time::Duration};
fn check() -> io::Result<()> {
    let stream = UnixStream::connect("/run/edge/core.sock")?;
    let timeout = Some(Duration::from_secs(2));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    daedalus_edge_protocol::probe(stream)
}
fn main() -> io::Result<()> {
    let role = std::env::args().nth(1);
    if role.as_deref() == Some("--probe-vpn") {
        return vpn::probe();
    }
    if role.as_deref() == Some("--check-vpn") {
        return UnixStream::connect(vpn::SOCKET).map(drop);
    }
    if role.as_deref() == Some("--vpn-broker") {
        if std::env::var_os("DAEDALUS_INGRESS").is_some() {
            return Err(io::Error::other("conflicting edge roles"));
        }
        return vpn::run();
    }
    if role.as_deref() == Some("--check-feed") {
        if std::env::var_os("DAEDALUS_INGRESS").is_some() {
            return Err(io::Error::other("conflicting edge roles"));
        }
        return feed::check();
    }
    if matches!(
        role.as_deref(),
        Some("--github-webhook" | "--check-webhook")
    ) {
        if std::env::var_os("DAEDALUS_INGRESS").is_some() || std::env::args().len() != 2 {
            return Err(io::Error::other("conflicting edge roles"));
        }
        return webhook::http::run(role.as_deref() == Some("--check-webhook"));
    }
    if role.as_deref() == Some("--check-services") {
        return UnixStream::connect(services::SOCKET).map(drop);
    }
    if role.as_deref() == Some("--check-cloudflare") {
        return UnixStream::connect(cloudflare::SOCKET).map(drop);
    }
    if role.as_deref() == Some("--check-runners") {
        return UnixStream::connect(runners::SOCKET).map(drop);
    }
    if role.as_deref() == Some("--check-deploy-reporter") {
        return UnixStream::connect(reporting::SOCKET).map(drop);
    }
    if role.as_deref() == Some("--check-deploy") {
        return UnixStream::connect(deploy::SOCKET).map(drop);
    }
    if role.as_deref() == Some("--check-sources") {
        return UnixStream::connect(sources::SOCKET).map(drop);
    }
    if role.as_deref() == Some("--check-models") {
        return models::check();
    }
    if role.as_deref() == Some("--check-feeds") {
        return feed::live::check();
    }
    if role.as_deref() == Some("--check-metrics") {
        return UnixStream::connect(daily::SOCKET).map(drop);
    }
    if role.as_deref() == Some("--check-modules") {
        return UnixStream::connect(modules::SOCKET).map(drop);
    }
    let daemon: Option<fn() -> io::Result<()>> = match role.as_deref() {
        Some("--modules-reader") => Some(|| modules::daemon(false)),
        Some("--modules-host-reader") => Some(|| modules::daemon(true)),
        Some("--feed-reader") => Some(feed::live::daemon),
        Some("--host-reader") => Some(host::daemon),
        Some("--services-reader") => Some(services::daemon),
        Some("--cloudflare-reader") => Some(cloudflare::daemon),
        Some("--deploy-reporter") => Some(reporting::daemon),
        Some("--deploy-reader") => Some(deploy::daemon),
        Some("--sources-reader") => Some(sources::daemon),
        Some("--models") => Some(models::run),
        Some("--runner-reader") => Some(runners::daemon),
        Some("--metrics-reader") => Some(daily::daemon),
        _ => None,
    };
    if let Some(daemon) = daemon {
        if std::env::var_os("DAEDALUS_INGRESS").is_some() {
            return Err(io::Error::other("conflicting edge roles"));
        }
        return daemon();
    }
    if std::env::args().nth(1).as_deref() == Some("--check") {
        check()?;
        // The ingress relays to the controller's web socket: a dead adapter
        // behind a live core socket is an unhealthy edge, not a green one.
        if std::env::var_os("DAEDALUS_INGRESS").is_some() {
            return ingress::check();
        }
        return Ok(());
    }
    if std::env::var_os("DAEDALUS_INGRESS").is_some() {
        return ingress::run();
    }
    let mut previous = None;
    loop {
        let result = check();
        if previous != Some(result.is_ok()) {
            match &result {
                Ok(()) => eprintln!("controller connected"),
                Err(err) => eprintln!("controller unavailable: {err}"),
            }
            previous = Some(result.is_ok());
        }
        std::thread::sleep(Duration::from_secs(if result.is_ok() { 30 } else { 5 }));
    }
}
