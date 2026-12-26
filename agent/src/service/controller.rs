//! The controller's parts and doors (the `controller` feature): its keys,
//! the registry of machines and the session host, built before the shared
//! state; then the machines' listener, the metrics page and the web UI.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};

use crate::controller::{line, link, metrics_page, placed, rotation, session_host, who};
use crate::core::config::Config;
use crate::core::paths;
use crate::core::shared::{ControllerParts, Shared};
use crate::util::Shutdown;

/// `start_controller`'s outcome: the parts the shared state holds, and the
/// address the machines' listener takes.
pub struct ControllerStart {
    pub parts: ControllerParts,
    pub listen: Option<SocketAddr>,
}

/// The controller's parts: its keys, and where `[controller] listen` names
/// an address, the registry of machines (built against `shared`'s events)
/// and the session host it follows.
pub fn start_controller(cfg: &Config, shared: &Shared, stop: &Shutdown) -> Result<ControllerStart> {
    // The keys, and a rotation under way (controller/rotation.rs).
    let keys = Arc::new(rotation::Keys::load(&paths::data_dir()).context("your home's identity")?);
    tracing::info!(
        fingerprint = %keys.forward().fingerprint(),
        rotating = keys.info().is_some(),
        "controller identity loaded"
    );
    anyhow::ensure!(
        !shared.role.link,
        "the computer that keeps the settings joins nobody"
    );
    let listen = cfg.controller_listen();
    // Before anything asks for the enrollment authority: after a rotation the
    // words are what makes the new key this home's (controller/authority.rs).
    let who = who::Home::open(&paths::data_dir(), Arc::clone(&keys));
    let mut parts = ControllerParts {
        keys,
        who: Arc::new(who),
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
    crate::controller::enrollment::cleanup::start(parts.keys.forward(), stop)?;
    registry = registry.with_jobs(cfg.holds.clone());
    registry = registry.with_who(Arc::clone(&parts.who));
    if cfg.keeps_own_home() {
        registry = registry.with_models_by_line();
    }
    registry = registry.with_placed(placed::Places::open(&paths::data_dir()));
    // Joining by a code needs to say where the home is.
    let host = std::env::var("DAEDALUS_WEB_HOST").ok();
    let at: Option<Box<dyn Fn() -> Vec<String> + Send + Sync>> =
        match parts.advertise.first().cloned() {
            Some(at) => Some(Box::new(move || vec![at.clone()])),
            // A computer that moves between networks: where it is now.
            None if shared.role.works => {
                let port = listen.map_or(0, |a| a.port());
                Some(Box::new(move || {
                    let near = crate::net::near().into_iter();
                    near.map(|ip| format!("{ip}:{port}")).collect()
                }))
            }
            None => None,
        };
    if let (Some(host), Some(at)) = (host, at) {
        let home = crate::controller::meeting::Home {
            keys: Arc::clone(&parts.keys),
            who: Arc::clone(&parts.who),
            name: crate::core::facts::hostname(),
            origin: match crate::controller::home::no_domain() {
                true => format!("http://{}", crate::controller::home::host()),
                false => format!(
                    "{}://{host}",
                    std::env::var("DAEDALUS_WEB_SCHEME").unwrap_or_else(|_| "https".into())
                ),
            },
            at,
            number: paths::data_dir().join(crate::meeting::number::FILE),
        };
        let server = crate::meeting::Server::ours();
        registry = registry.with_meetings(crate::controller::meeting::Meetings::new(home, server));
    }
    if let Some(host) = &cfg.controller.session_host {
        registry = registry.with_allow_list(host.allow_list.to_path_buf());
    }
    let registry = Arc::new(registry);
    keep_the_list(&registry, stop)?;
    if let Some(placed) = registry.placed() {
        placed.start(
            Arc::downgrade(&registry),
            Arc::clone(&parts.keys),
            stop.clone(),
        );
    }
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

/// Signs who belongs again within a second of any change (link/registry.rs).
fn keep_the_list(registry: &Arc<link::Registry>, stop: &Shutdown) -> Result<()> {
    let (registry, stop) = (Arc::clone(registry), stop.clone());
    std::thread::Builder::new()
        .name("who".into())
        .spawn(move || {
            let mut failing = false;
            loop {
                match registry.refresh_who() {
                    Err(e) if !failing => {
                        failing = true;
                        tracing::error!(error = format!("{e:#}"), "who belongs: not signed");
                    }
                    Err(_) => {}
                    Ok(_) => failing = false,
                }
                if stop.wait(std::time::Duration::from_secs(1)) {
                    return;
                }
            }
        })?;
    Ok(())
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

/// The home's direct lines (controller/line.rs), on the same port as the
/// machines' listener. None where the config keeps them off; never a reason
/// not to start.
fn lines(cfg: &Config, shared: &Shared, listener: Option<&link::Listener>) -> Option<line::Open> {
    if cfg.controller.line == Some(false) {
        tracing::info!("[controller] line = false: no direct lines");
        return None;
    }
    let (listener, controller) = (listener?, shared.controller.as_ref()?);
    let opened = line::HomeLine::open(line::Place {
        keys: Arc::clone(&controller.keys),
        registry: Arc::downgrade(controller.nodes.as_ref()?),
        server: crate::meeting::Server::ours(),
        dir: paths::data_dir(),
        port: Some(listener.local_addr.port()),
        visits: Arc::new(crate::controller::visits::Visits::new(
            &paths::data_dir(),
            match shared.role.works {
                true => Arc::clone(&shared.front),
                false => {
                    let front = crate::controller::visits::moved(cfg.controller.front.clone());
                    let pages = std::env::var_os("DAEDALUS_WEB_SOCKET");
                    if let (true, Some(socket)) = (crate::controller::home::no_domain(), pages) {
                        let (id, name) = (daedalus_names::HOME, daedalus_names::PRODUCT);
                        front.home(id, name, Path::new(&socket));
                    }
                    front
                }
            },
        )),
    });
    opened
        .map_err(|e| tracing::error!(error = format!("{e:#}"), "no direct lines"))
        .ok()
}

/// The controller's doors, open while held, closed in this order: the
/// direct lines, the machines' listener, the metrics page, the edge's
/// socket, the web UI.
pub struct ControllerDoors {
    _lines: Option<line::Open>,
    _listener: Option<link::Listener>,
    _metrics: Option<metrics_page::Page>,
    _edge: Option<crate::os::LocalSocket>,
    // Held open for as long as the controller runs.
    _store: Option<daedalus_store::Store>,
    _deploy: super::deploy::Held,
    _scheduler: Option<super::web::deploy::scheduler::Worker>,
    _webhook: Option<super::webhook::Server>,
    _machines: Option<super::machines_owner::Held>,
    _web: Option<super::web::Server>,
}

impl ControllerDoors {
    /// The machines' listener on `listen` first, before the sampler and the
    /// session start: a second instance that got past the local socket
    /// (another data directory) cannot bind it and stops here without having
    /// started either, above all without touching the Claude unit. Then the
    /// metrics page Prometheus scrapes, which, like the local socket, is
    /// tried again in the background when it cannot be bound, and the rest.
    pub fn open(
        cfg: &Config,
        shared: &Arc<Shared>,
        listen: Option<SocketAddr>,
        workers: &mut super::Workers,
    ) -> Result<Self> {
        let role = shared.role;
        let listener = listen_for_machines(listen, shared)?;
        let lines = lines(cfg, shared, listener.as_ref());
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
        if ready {
            if let Some(updates) = &cfg.controller.updates {
                let dir = updates.verbs_dir.to_path_buf();
                workers
                    .spawn("update-recovery", move |_, stop| {
                        crate::controller::api::recover_updates(&dir, |delay| stop.wait(delay));
                    })
                    .context("starting update recovery")?;
            }
        }
        // The home's list of tools, handed to the computers it names.
        if let Some(file) = crate::controller::tools::file() {
            let verbs = (cfg.controller.updates.as_ref()).map(|u| u.verbs_dir.to_path_buf());
            workers
                .spawn("tools-list", move |shared, stop| {
                    crate::controller::tools::follow(&file, verbs.as_deref(), &shared, &stop);
                })
                .context("starting the tools' list")?;
        }
        // The door to the deploy ledger (deploy.rs):
        // in the same store, after its validation.
        let deploy = super::deploy::start(ready);
        // The machines' registry (machines_owner.rs).
        let machines = super::machines_owner::start();
        // What the web front's own handlers read (web/machines.rs).
        let own = Arc::new(crate::controller::api::Api::new(Arc::clone(shared), cfg));
        // A registration the last controller did not see end: its store row
        // blocks every later publication until it settles.
        let api = Arc::clone(&own);
        std::thread::Builder::new()
            .name("registration".into())
            .spawn(move || api.settle_registration_until_done())
            .context("the registration thread")?;
        super::web::machines::provide(own);
        // The machines' newest game frames (web/frames.rs).
        super::web::frames::start(&shared.events);
        super::web::games::start(&shared.events);
        // A machine's own settings request and its log-out (6.3.6).
        super::machines_owner::tail::start_events(&shared.events);
        // GitHub's runners on the machines.
        super::web::runners::live::start();
        let webhook = super::webhook::start(ready)?;
        let scheduler = super::web::deploy::scheduler::Worker::start(ready)?;
        // The names given to computers, before the sync writes where they are.
        super::web::nodes::answers::start(
            shared.controller.as_ref().and_then(|c| c.nodes.as_ref()),
            &paths::data_dir(),
        );
        // The gateway sync, run here.
        super::web::nodes::gateway::start();
        // Where nix names a web socket, the private UI is behind it: a
        // controller that cannot serve it is a failed controller, ended here
        // (and started again by systemd), never a green unit behind a 502.
        // A panic on the adapter's thread aborts the process (the release
        // profile's `panic = "abort"`).
        tracing::info!(
            operations = daedalus_controller_core::operations::all().count(),
            "operation catalog ready"
        );
        let web = super::web::Server::start().context("the web adapter")?;
        if crate::controller::home::here(cfg) {
            let socket = crate::controller::home::socket();
            shared
                .front
                .home(daedalus_names::HOME, daedalus_names::PRODUCT, &socket);
            super::web::own_home::provide(shared);
            if let Some(nodes) = shared.controller.as_ref().and_then(|c| c.nodes.as_ref()) {
                crate::controller::home::models::start(shared, nodes);
            }
            crate::controller::home::apps::keep(shared, &shared.stop)?;
        } else if crate::controller::home::no_domain() {
            super::web::own_home::server::keep(cfg.controller.front.clone(), &shared.stop)?;
        }
        // A healthy page alone cannot acknowledge a new controller.
        // Invocation identity prevents reusing an earlier process's receipt.
        if ready && web.is_some() {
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
            _lines: lines,
            _listener: listener,
            _metrics: metrics,
            _edge: edge,
            _store: store,
            _deploy: deploy,
            _scheduler: scheduler,
            _webhook: webhook,
            _machines: machines,
            _web: web,
        })
    }
}
