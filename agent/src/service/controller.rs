//! The controller's parts and doors (the `controller` feature): its keys,
//! the registry of machines and the session host, built before the shared
//! state; then the app's API, the machines' listener and the metrics page.

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context, Result};

use crate::controller::{link, metrics_page, rotation, session_host};
use crate::core::config::Config;
use crate::core::paths;
use crate::core::shared::{ControllerParts, Shared};
use crate::util::Shutdown;

/// `start_controller`'s outcome: the parts the shared state holds, and the
/// address the machines' listener takes once the API is up.
pub struct ControllerStart {
    pub parts: ControllerParts,
    pub listen: Option<SocketAddr>,
}

/// The controller's parts: its keys, and where `[controller] listen` names
/// an address, the registry of machines (built against `shared`'s events)
/// and the session host it follows.
pub fn start_controller(cfg: &Config, shared: &Shared, stop: &Shutdown) -> Result<ControllerStart> {
    // The keys, and a rotation under way (controller/rotation.rs).
    let keys =
        Arc::new(rotation::Keys::load(&paths::data_dir()).context("the controller's identity")?);
    tracing::info!(
        fingerprint = %keys.forward().fingerprint(),
        rotating = keys.info().is_some(),
        "controller identity loaded"
    );
    use daedalus_controller_core::{Roles, Supervisor, Updater};
    let plan = Roles::Controller
        .plan(true, true)
        .context("controller role unsupported")?;
    anyhow::ensure!(
        plan.local_supervisor == Supervisor::Controller
            && plan.updater == Updater::Host
            && !shared.role.self_update
            && !shared.role.link,
        "conflicting controller supervisors"
    );
    let listen = cfg.controller_listen();
    let mut parts = ControllerParts {
        keys,
        listen: listen.map(|a| a.to_string()),
        advertise: cfg
            .controller
            .advertise
            .iter()
            .map(ToString::to_string)
            .collect(),
        nodes: None,
        session_host: None,
    };
    if listen.is_none() {
        tracing::info!("no [controller] listen: no machine can connect to this controller");
        return Ok(ControllerStart { parts, listen });
    }
    let mut registry = link::Registry::new(Arc::clone(&shared.events), link::Limits::default());
    registry = registry.with_enrollment_guard(parts.keys.forward())?;
    #[cfg(target_os = "linux")]
    crate::controller::enrollment::cleanup::start(parts.keys.forward(), stop)?;
    if let Some(host) = &cfg.controller.session_host {
        registry = registry.with_allow_list(host.allow_list.to_path_buf());
    }
    let registry = Arc::new(registry);
    // The session host this box runs, when nix names one: its status
    // followed, its key handed to santree machines (session_host.rs). Never
    // a reason not to start.
    if let Some(host) = cfg.controller.session_host.clone() {
        let status = host.status_file.display().to_string();
        let host = Arc::new(session_host::SessionHost::new(host, Arc::clone(&registry)));
        match host.start(stop) {
            Ok(()) => {
                tracing::info!(status = %status, "following the session host");
                parts.session_host = Some(host);
            }
            Err(e) => tracing::error!(error = %e, "the session host is not followed"),
        }
    }
    parts.nodes = Some(registry);
    Ok(ControllerStart { parts, listen })
}

/// The machines' links on `addr`, where the controller listens for them.
fn listen_for_machines(
    addr: Option<SocketAddr>,
    shared: &Shared,
) -> Result<Option<link::Listener>> {
    let (Some(addr), Some(c)) = (addr, &shared.controller) else {
        return Ok(None);
    };
    let Some(registry) = &c.nodes else {
        return Ok(None);
    };
    link::listen_with(addr, Arc::clone(&c.keys), Arc::clone(registry)).map(Some)
}

/// The controller's doors, open while held, closed in this order: the
/// machines' listener, the API, the metrics page.
pub struct ControllerDoors {
    _listener: Option<link::Listener>,
    _api: Option<crate::os::LocalSocket>,
    _metrics: Option<metrics_page::Page>,
    _edge: Option<crate::os::LocalSocket>,
    // Held open for as long as the controller runs.
    _store: Option<daedalus_store::Store>,
    _deploy: super::deploy::Held,
    _scheduler: Option<super::web::deploy::scheduler::Worker>,
    _webhook: Option<super::webhook::Server>,
    _machines: Option<super::machines_owner::Held>,
    _web: Option<super::web::Server>,
    // Last, so its clean stop is written once every door above has closed.
    _legacy_calls: Option<super::legacy_calls::Guard>,
}

impl ControllerDoors {
    /// The app's door (controller/api/) — opened before the sampler and
    /// the session start, so a second instance that got past the local
    /// socket (another data directory) stops here without having started
    /// either, above all without touching the Claude unit — then the
    /// machines' listener on `listen`, and the metrics page Prometheus
    /// scrapes, which, like the local socket, is tried again in the
    /// background when it cannot be bound.
    pub fn open(
        cfg: &Config,
        shared: &Arc<Shared>,
        listen: Option<SocketAddr>,
        workers: &mut super::Workers,
    ) -> Result<Self> {
        let role = shared.role;
        // What still reaches Node, counted from before the first door opens
        // (wave 6.10.1, legacy_calls.rs).
        let legacy_calls = super::legacy_calls::start();
        let api = if role.api_socket {
            Some(crate::controller::api::serve(cfg, Arc::clone(shared))?)
        } else {
            None
        };
        let edge =
            std::env::var_os("DAEDALUS_EDGE_SOCKET").and_then(|path| {
                match super::edge::open(std::path::Path::new(&path)) {
                    Ok(socket) => Some(socket),
                    Err(error) => {
                        tracing::error!(%error, "edge unavailable");
                        None
                    }
                }
            });
        let listener = listen_for_machines(listen, shared)?;
        let metrics = match cfg.metrics_listen() {
            Some(addr) if role.metrics_page => {
                Some(metrics_page::Page::start(addr, Arc::clone(shared)))
            }
            _ => {
                tracing::info!("no [controller] metrics_listen: no metrics page");
                None
            }
        };
        let store = super::store::open();
        let ready = store.is_some();
        // One worker per controller lifetime, not per API instance.
        // The root unit may need our readiness receipt before it can
        // publish its terminal status. Never wait here for that unit.
        if ready && api.is_some() {
            if let Some(updates) = &cfg.controller.updates {
                let dir = updates.verbs_dir.to_path_buf();
                workers
                    .spawn("update-recovery", move |_, stop| {
                        crate::controller::api::recover_updates(&dir, |delay| stop.wait(delay));
                    })
                    .context("starting update recovery")?;
            }
        }
        // The door to the deploy ledger, under the Rust writer (deploy.rs):
        // in the same store, after its validation.
        let deploy = super::deploy::start(ready);
        // Who owns the machines, converged to the switch (wave 6.3.4).
        let machines = super::machines_owner::start();
        // What the web front's own handlers read (web/machines.rs): the
        // same API methods the app calls, in-process.
        let own = role
            .api_socket
            .then(|| Arc::new(crate::controller::api::Api::new(Arc::clone(shared), cfg)));
        // A registration the last controller did not see end: its store row
        // blocks every later publication until it settles.
        if let Some(api) = own.clone() {
            std::thread::Builder::new()
                .name("registration".into())
                .spawn(move || api.settle_registration_until_done())
                .context("the registration thread")?;
        }
        super::web::machines::provide(own);
        // The machines' newest game frames, off the same bus the app reads
        // (web/frames.rs).
        super::web::frames::start(&shared.events);
        super::web::games::start(&shared.events);
        // A machine's own settings request and its log-out (6.3.6).
        super::machines_owner::tail::start_events(&shared.events);
        // GitHub's runners on the machines, while Rust owns them (6.3.4).
        super::web::runners::live::start();
        let webhook = super::webhook::start(ready)?;
        let scheduler = super::web::deploy::scheduler::Worker::start(ready)?;
        // The gateway sync, run here while Rust owns the machines (6.3.4).
        super::web::nodes::gateway::start();
        // Where nix names a web socket, the private UI is behind it: a
        // controller that cannot serve it is a failed controller, ended here
        // (and started again by systemd), never a green unit behind a 502.
        // A panic on the adapter's thread aborts the process (the release
        // profile's `panic = "abort"`).
        let web_configured = std::env::var_os("DAEDALUS_WEB_SOCKET").is_some();
        let web = match daedalus_controller_core::operations::Catalog::load() {
            Ok(catalog) => {
                tracing::info!(
                    operations = catalog.operation_count(),
                    "legacy dispatch ready"
                );
                super::web::Server::start(catalog).context("the web adapter")?
            }
            Err(error) if web_configured => {
                anyhow::bail!("the web adapter: operation catalog unavailable: {error}")
            }
            Err(error) => {
                tracing::error!(%error, "operation catalog unavailable");
                None
            }
        };
        // A healthy legacy page alone cannot acknowledge a new controller.
        // Invocation identity prevents reusing an earlier process's receipt.
        if ready && web.is_some() && api.is_some() {
            if let Some(path) = std::env::var_os("DAEDALUS_ENGINE_READY") {
                let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id")?;
                let invocation = std::env::var("INVOCATION_ID")?;
                anyhow::ensure!(
                    invocation.len() == 32 && invocation.bytes().all(|b| b.is_ascii_hexdigit()),
                    "invalid service invocation"
                );
                let receipt = format!("{} {} {}\n", boot.trim(), invocation, std::process::id());
                crate::util::write_atomic(
                    std::path::Path::new(&path),
                    receipt.as_bytes(),
                    crate::util::Access::Private,
                )?;
            }
        }
        Ok(Self {
            _listener: listener,
            _api: api,
            _metrics: metrics,
            _edge: edge,
            _store: store,
            _deploy: deploy,
            _scheduler: scheduler,
            _webhook: webhook,
            _machines: machines,
            _web: web,
            _legacy_calls: legacy_calls,
        })
    }
}
