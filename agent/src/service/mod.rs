//! The service: `run` under the service manager, `serve` in a terminal.
//! `agent_main` brings up what this machine's role runs (core/role.rs) —
//! the controller's parts and doors (controller.rs, the `controller`
//! feature) or a node's link and santree door (node.rs), the local socket,
//! the workers — then keeps the
//! awake hold (`HoldKeeper`), an update's probation (`Probation`) and, on
//! Windows, the tray (`TrayWatchdog`) until `stop` is raised, and takes it
//! all down in order.

#[cfg(feature = "controller")]
mod controller;
#[cfg(feature = "controller")]
mod deploy;
#[cfg(feature = "controller")]
mod edge;
#[cfg(feature = "controller")]
pub mod faults;
mod hold;
#[cfg(feature = "controller")]
mod machines_owner;
mod node;
mod probation;
#[cfg(feature = "controller")]
mod store;
mod watchdog;
#[cfg(feature = "controller")]
pub(crate) mod web;
#[cfg(feature = "controller")]
pub mod webhook;
#[cfg(feature = "controller")]
pub(crate) use web::deploy::writes::registry_live::{
    discard_manifest, sealed_keys, site_lock as deploy_site_lock,
};
#[cfg(feature = "controller")]
pub(crate) use web::deploy::{apply_inputs, register_status};
mod workers;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};

use crate::core::{config, facts, logging, paths, state};
use crate::ipc::local;
use crate::node::update;
use crate::os;
use crate::util::Shutdown;

#[cfg(feature = "controller")]
pub use controller::{start_controller, ControllerDoors, ControllerStart};
pub use hold::HoldKeeper;
pub use node::{start_node, NodeDoor};
pub use probation::Probation;
pub use watchdog::TrayWatchdog;
pub use workers::Workers;

/// How often the service's own loop looks at the hold, the probation and
/// the tray.
const TICK: Duration = Duration::from_millis(500);

/// The instance lock: one service per data directory, held for as long as
/// it runs.
pub fn instance_lock_path() -> PathBuf {
    paths::data_dir().join("agent.lock")
}

/// Take the instance lock: Ok(None) while an agent holds it, an error when
/// it cannot be opened. `private`: the lock is made so no other user can
/// open it when it is first made (audit D6) — the service's, and a verb's
/// that stands in for it (`update --apply`); a `serve` in a terminal is
/// its user's, and keeps its files.
pub fn take_instance_lock(private: bool) -> std::io::Result<Option<std::fs::File>> {
    let path = instance_lock_path();
    let _ = std::fs::create_dir_all(paths::data_dir());
    if private && !path.exists() {
        let _ = os::create_private(&path);
    }
    os::try_lock_exclusive(&path)
}

/// The agent's work, shared by `run` (as a service) and `serve` (in a
/// terminal): hold the machine awake, answer the local socket, keep the
/// link to the controller, sample telemetry and check for updates until
/// `stop` is raised — each part as far as this machine's role runs it
/// (role.rs).
pub fn agent_main(stop: Shutdown, foreground: bool) -> Result<()> {
    // Before anything that could fail: an update on probation counts this
    // start, and one that started too often is rolled back here (update/)
    // — the service's starts only: a `serve` in a terminal is not one.
    let start = if foreground {
        update::Start::Normal
    } else {
        update::on_start()
    };
    let cfg = config::load_or_default().context("reading config")?;
    #[cfg(feature = "controller")]
    let own_home = crate::controller::home::here(&cfg);
    #[cfg(feature = "controller")]
    if own_home {
        crate::controller::home::settle();
    }
    let log = logging::init_logging(&cfg, foreground)?;
    let role = cfg.role();
    tracing::info!(
        version = crate::VERSION,
        socket = %paths::local_socket().display(),
        holds = ?cfg.holds,
        "daedalus-agent starting"
    );
    if role.settings && !cfg!(feature = "controller") {
        anyhow::bail!(
            "config.toml says this computer keeps the settings, and this build cannot: nix builds \
             its own with the `controller` feature"
        );
    }

    // One service per data directory (a port another process holds is
    // waited out, metrics_page.rs `Page`).
    let lock_path = instance_lock_path();
    let _instance = match take_instance_lock(!foreground) {
        Ok(Some(lock)) => lock,
        Ok(None) => anyhow::bail!(
            "another agent already runs on {} ({} is held)",
            paths::data_dir().display(),
            lock_path.display()
        ),
        Err(e) => return Err(e).with_context(|| format!("opening {}", lock_path.display())),
    };

    let state = state::State::load();
    let facts = facts::read();
    tracing::info!(os = %facts.os_name, version = %facts.os_version, cpu = %facts.cpu, "this machine");
    let on_probation = state.probation.is_some();
    let base = crate::core::shared::Shared::new(
        role,
        facts.clone(),
        state,
        cfg.initial_policy(),
        stop.clone(),
    );
    // What this machine lets the server have (core/allow.rs): the policy is
    // taken under it from the first read. A file from before the list is
    // written out here (node/permit.rs).
    let allow = crate::node::permit::settle(
        &cfg,
        &paths::config_path(),
        cfg.settings_key.is_some() && paths::last_policy().is_some(),
        crate::node::containers::switched_on(),
    );
    if role.works {
        crate::node::permit::apps_follow(&allow);
    }
    base.settings.set_allow(allow.clone());
    if let Some(entries) = allow.entries() {
        tracing::info!(?entries, unknown = ?allow.unknown(), "allow: config.toml bounds what the box may ask of this machine");
    }
    // The controller's own key — what every machine pins — and, where
    // `[controller] listen` names an address, the registry of machines and
    // the session host: built before the shared state is, so every reader
    // sees them from the first request.
    #[cfg(feature = "controller")]
    let mut later = None;
    #[cfg(feature = "controller")]
    let (base, listen) = if role.node_listener {
        let ready = match own_home {
            true => crate::controller::home::prepare(),
            false => Ok(()),
        };
        match ready.and_then(|()| start_controller(&cfg, &base, &stop)) {
            Ok(c) => (base.with_controller(c.parts), c.listen),
            Err(why) if own_home => {
                later = Some(why);
                (base, None)
            }
            Err(why) => return Err(why),
        }
    } else {
        (base, None)
    };
    // The machine's key, made on the first start: without it there is no
    // link, but the hold and the local socket do not depend on it.
    let identity = role.link.then(load_identity).flatten();
    let shared = Arc::new(match &identity {
        Some(id) => base.with_node(crate::core::shared::NodeKey {
            id: id.node_id(),
            fingerprint: id.fingerprint(),
        }),
        None => base,
    });

    match &start {
        update::Start::Probation(n) => tracing::info!(
            starts = n,
            max = update::MAX_STARTS,
            "this version is on probation; the previous binaries stay until it has run {} s",
            update::PROBATION.as_secs()
        ),
        // Only when the binaries could not be put back (update/).
        update::Start::RollBack(r) => tracing::error!(
            version = r.version,
            "this version did not last, and could not be rolled back"
        ),
        // No update waits for its proof (a `serve` does not count one).
        _ if role.self_update && !on_probation => update::retire_old_binaries(),
        _ => {}
    }

    let mut workers = Workers::new(&shared, &stop);
    // The OS's power requests for the status document, read here every
    // minute rather than inside a request (shared/machine.rs).
    let _ = workers.spawn("power-requests", |shared, stop| loop {
        shared.power.refresh_requests();
        if stop.wait(Duration::from_secs(60)) {
            return;
        }
    });
    // The local socket for the tray, the session and the verbs (ipc/local/):
    // one that cannot be made does not stop the service — it is tried again
    // in the background while the rest runs.
    let local_door = local::Door::start(Arc::clone(&shared));
    // After an update, the tray or the session started again on the new
    // binary so it matches the service (os `restart_desktop_side`).
    if matches!(start, update::Start::Probation(1)) && role.session && !role.session_in_service {
        let _ = std::thread::Builder::new()
            .name("desktop-restart".into())
            .spawn(|| {
                std::thread::sleep(Duration::from_secs(3));
                os::svc::restart_desktop_side();
            });
    }

    // A home of this computer's own that cannot run yet leaves the rest up.
    #[cfg(feature = "controller")]
    let controller = match later {
        None => ControllerDoors::open(&cfg, &shared, listen, &mut workers),
        Some(why) => Err(why),
    };
    #[cfg(feature = "controller")]
    let controller = match controller {
        Ok(doors) => Some(doors),
        Err(why) if own_home => {
            crate::controller::home::later(&shared, &stop, &why)?;
            None
        }
        Err(why) => return Err(why),
    };
    let doors = Doors {
        #[cfg(feature = "controller")]
        _controller: controller,
        // A node's way to the box: the link and santree's door.
        _node: start_node(&cfg, &shared, identity, &facts, &mut workers)?,
        local: local_door,
    };

    if cfg.telemetry == config::TelemetryLevel::Off {
        tracing::info!("telemetry = off: nothing is sampled");
    } else {
        let level = cfg.telemetry;
        workers
            .spawn("telemetry", move |shared, stop| {
                crate::telemetry::run_loop(shared, stop, level)
            })
            .context("spawning the sampler")?;
    }
    // The providers' reader (providers/), on every computer of a home but
    // a server nix built, whatever the telemetry level.
    // It reads nothing while `allow` refuses model hosting (core/allow.rs).
    if role.works {
        workers
            .spawn("providers", crate::node::providers::run_loop)
            .context("spawning the providers' reader")?;
    }
    // GitHub's runners (runners/), on a node whose OS the agent runs them
    // on.
    if role.works && crate::os::runner::SUPPORTED {
        workers
            .spawn("runners", crate::node::runners::run_loop)
            .context("spawning the runners' loop")?;
    }
    // The apps in containers (node/containers/), where the agent can; its own
    // switch says whether anything is done.
    if role.works && crate::os::containers::SUPPORTED {
        workers
            .spawn("containers", crate::node::containers::run_loop)
            .context("spawning the containers' loop")?;
        workers
            .spawn("asks", crate::node::asks::run_loop)
            .context("spawning the apps' way to the models")?;
    }
    // The apps' own front (node/front/): it opens nothing while there is no app.
    if role.works {
        workers
            .spawn("front", crate::node::front::run_loop)
            .context("spawning the front")?;
    }
    // The integrations (integrations/), on a node with a link, unless the
    // machine reports nothing at all; each reads once `allow` names it and the
    // policy asks.
    if role.works && cfg.telemetry != config::TelemetryLevel::Off {
        for i in crate::integrations::machine::startable() {
            workers
                .spawn(i.id, move |shared, stop| {
                    crate::integrations::machine::run_loop(i, shared, stop)
                })
                .with_context(|| format!("spawning the reader of {}", i.id))?;
        }
    }
    // The controller's session runs here, in this process (role.rs).
    if role.session_in_service {
        let cfg = cfg.clone();
        workers
            .spawn("session", move |shared, stop| {
                if let Err(e) = crate::session::run_in_service(&cfg, shared, stop) {
                    tracing::error!(error = format!("{e:#}"), "the session did not start");
                }
            })
            .context("spawning the session")?;
    }
    if role.self_update {
        let cfg = cfg.clone();
        workers
            .spawn("updater", move |shared, stop| {
                update::run_loop(cfg, shared, stop)
            })
            .context("spawning the updater")?;
    }

    let mut probation = Probation::new(&start, shared.started);
    let mut hold = HoldKeeper::default();
    let mut tray = TrayWatchdog::new(shared.started);
    let mut failed_probation = false;
    while !stop.is_stopped() {
        if probation.tick(doors.local.up_for(), &shared) {
            failed_probation = true;
            stop.stop();
            break;
        }
        // A controller key rotation whose grace period is over retires the
        // old key (controller/rotation.rs).
        #[cfg(feature = "controller")]
        if let Some(c) = &shared.controller {
            c.keys.tick();
        }
        if role.keep_awake {
            hold.follow(shared.settings.policy().awake_hold, &shared);
        }
        tray.tick(&shared);
        stop.wait(TICK);
    }
    tracing::info!("stopping");
    drop(doors);
    drop(workers);
    drop(hold);
    // A failed probation run leaves as a failure, once the log is flushed.
    if failed_probation {
        drop(log);
        std::process::exit(3);
    }
    Ok(())
}

/// What the service answers on, closed in this order when dropped: the
/// controller's doors, santree's, the local socket.
struct Doors {
    #[cfg(feature = "controller")]
    _controller: Option<ControllerDoors>,
    _node: NodeDoor,
    local: local::Door,
}

/// This machine's key, made on the first start; None, logged, when it
/// cannot be had: the box will not hear from this machine.
fn load_identity() -> Option<crate::identity::Identity> {
    match crate::identity::load_or_create() {
        Ok(id) => {
            tracing::info!(node = id.node_id(), fingerprint = %id.fingerprint(), "identity loaded");
            Some(id)
        }
        Err(e) => {
            tracing::error!(
                error = format!("{e:#}"),
                "no identity; the box will not hear from this machine"
            );
            None
        }
    }
}
