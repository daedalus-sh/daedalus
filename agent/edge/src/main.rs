//! Service adapter readiness and optional private HTTP ingress.
#![forbid(unsafe_code)]
mod actions;
mod cloudflare;
mod daily;
mod deploy;
mod diagnostics;
mod feed;
mod host;
mod indexer;
mod ingress;
mod listener;
mod mcp;
mod modules;
mod observed;
mod outbound;
mod registration;
mod reporting;
mod runners;
mod service;
mod services;
mod viewer;
mod vpn;
mod wanted;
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
    if matches!(
        role.as_deref(),
        Some("--check-feed" | "--check-observed" | "--check-actions" | "--check-registration")
    ) {
        if std::env::var_os("DAEDALUS_INGRESS").is_some() {
            return Err(io::Error::other("conflicting edge roles"));
        }
        if role.as_deref() == Some("--check-observed") {
            return observed::check();
        }
        if role.as_deref() == Some("--check-actions") {
            return actions::check();
        }
        if role.as_deref() == Some("--check-registration") {
            return registration::check();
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
    if role.as_deref() == Some("--check-indexer") {
        return UnixStream::connect(indexer::SOCKET).map(drop);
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
    if role.as_deref() == Some("--check-feeds") {
        return feed::live::check();
    }
    if role.as_deref() == Some("--check-metrics") {
        return UnixStream::connect(daily::SOCKET).map(drop);
    }
    if role.as_deref() == Some("--check-mcp") {
        return mcp::check();
    }
    if role.as_deref() == Some("--check-modules") {
        return UnixStream::connect(modules::SOCKET).map(drop);
    }
    if matches!(
        role.as_deref(),
        Some(
            "--indexer-daemon"
                | "--indexer-reader"
                | "--sonarr-reader"
                | "--modules-reader"
                | "--modules-host-reader"
                | "--radarr-reader"
                | "--metrics-reader"
                | "--feed-reader"
                | "--host-reader"
                | "--services-reader"
                | "--cloudflare-reader"
                | "--deploy-reader"
                | "--deploy-reporter"
                | "--runner-reader"
                | "--daily-reader"
                | "--service-reader"
        )
    ) {
        if std::env::var_os("DAEDALUS_INGRESS").is_some() {
            return Err(io::Error::other("conflicting edge roles"));
        }
        return if role.as_deref() == Some("--indexer-reader") {
            indexer::run()
        } else if role.as_deref() == Some("--sonarr-reader") {
            wanted::run(wanted::App::Sonarr)
        } else if role.as_deref() == Some("--radarr-reader") {
            wanted::run(wanted::App::Radarr)
        } else if role.as_deref() == Some("--indexer-daemon") {
            indexer::daemon()
        } else if role.as_deref() == Some("--modules-reader") {
            modules::daemon(false)
        } else if role.as_deref() == Some("--modules-host-reader") {
            modules::daemon(true)
        } else if role.as_deref() == Some("--feed-reader") {
            feed::live::daemon()
        } else if role.as_deref() == Some("--host-reader") {
            host::daemon()
        } else if role.as_deref() == Some("--services-reader") {
            services::daemon()
        } else if role.as_deref() == Some("--cloudflare-reader") {
            cloudflare::daemon()
        } else if role.as_deref() == Some("--deploy-reporter") {
            reporting::daemon()
        } else if role.as_deref() == Some("--deploy-reader") {
            deploy::daemon()
        } else if role.as_deref() == Some("--runner-reader") {
            runners::daemon()
        } else if role.as_deref() == Some("--metrics-reader") {
            daily::daemon()
        } else if role.as_deref() == Some("--daily-reader") {
            daily::run()
        } else {
            service::run()
        };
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
