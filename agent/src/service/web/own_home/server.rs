//! The first apps of a server without a domain (card 10.5): the page of
//! `controller/home/apps.rs`, where NixOS makes what a pick asks for.
//!
//! **A pick is a change of the settings**, as the switch on a module's page
//! is, and `keep` applies it: it is in the draft before anything is built. So
//! a window that closes and a controller that starts over end the same way.
//! It never carries another change that waits: those are somebody's to read
//! first, and the page says so.
//!
//! The apps open through the home's own front (nix/platform/front/), under a
//! name that every computer and phone of the home has.

use super::super::operations::{Context, OpError};
use super::super::{deploy, machines, mcp, site};
use crate::api::wire::ApiRequest;
use crate::controller::home::apps::{self, OwnHome, Server, Tries};
use crate::core::config::MovedApp;
use crate::node::front::answers;
use crate::util::{LockExt, Shutdown};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::net::TcpStream;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const LOOK: Duration = Duration::from_secs(2);
const OTHERS: &str = "Other changes of your settings wait as well. Read them and press Apply: this app comes with them.";

static FRONT: OnceLock<Vec<MovedApp>> = OnceLock::new();
/// Why the last try did not get there, and whether to try now.
static TRIED: Mutex<(Option<String>, bool)> = Mutex::new((None, false));

/// Where an app opens on the home's computers and phones, for one the front has.
pub(in crate::service::web) fn opens(id: &str) -> Option<String> {
    let its = FRONT.get()?.iter().any(|a| a.id == id);
    its.then(|| format!("http://{id}.localhost"))
}

pub(super) fn here() -> bool {
    FRONT.get().is_some()
}

/// Of a server without a domain, from here on.
pub(in crate::service) fn keep(front: Vec<MovedApp>, stop: &Shutdown) -> anyhow::Result<()> {
    let _ = FRONT.set(front);
    let stop = stop.clone();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    std::thread::Builder::new()
        .name("first-apps".into())
        .spawn(move || {
            let ctx = Context::configured();
            let mut tries = Tries::due();
            while !stop.wait(LOOK) {
                if std::mem::take(&mut TRIED.lock_ok().1) {
                    tries = Tries::due();
                }
                if !tries.is_due() {
                    continue;
                }
                match runtime.block_on(step(&ctx)) {
                    Ok(None) => {}
                    Ok(Some(problem)) => {
                        TRIED.lock_ok().0 = problem;
                        tries.made();
                    }
                    Err(_) => {
                        tracing::warn!("first apps: the last try did not get there");
                        tries.made();
                    }
                }
            }
        })?;
    Ok(())
}

/// One look: None while there is nothing to apply, else how that went.
async fn step(ctx: &Context) -> Result<Option<Option<String>>, OpError> {
    let stand = site::switches::first_apps(ctx, &apps::ids()).await?;
    if stand.waiting.is_empty() {
        TRIED.lock_ok().0 = None;
        return Ok(None);
    }
    if applying().await.is_some() {
        return Ok(None);
    }
    if stand.others {
        tracing::info!("first apps: another change of the settings waits");
        return Ok(Some(Some(OTHERS.into())));
    }
    #[derive(Deserialize)]
    struct Plan {
        changed: Vec<Change>,
        blocked: Option<String>,
        digest: Option<String>,
    }
    #[derive(Deserialize)]
    struct Change {
        name: String,
    }
    let plan = machines::call(ApiRequest::ApplyPreview).await?;
    let plan = match plan {
        Ok(plan) => plan,
        Err(e) => return Ok(Some(Some(format!("It cannot be planned: {}", e.msg)))),
    };
    let plan: Plan = serde_json::from_str(plan.get()).map_err(|_| OpError::Failed)?;
    // Why nothing can be applied is no other change, though it stands among them.
    if plan.blocked.is_some() {
        return Ok(Some(plan.blocked));
    }
    if let Some(other) = plan.changed.iter().find(|c| c.name != "site") {
        tracing::info!(other = other.name, "first apps: another change waits");
        return Ok(Some(Some(OTHERS.into())));
    }
    // Without a plan this starts nothing, and answers why there is none.
    let digest = plan.digest.unwrap_or_default();
    let ran = mcp::apply_flow("first apps".into(), digest).await?;
    Ok(Some(match ran {
        mcp::Flow::Value(_) => None,
        mcp::Flow::Refused(_, why) | mcp::Flow::Changed(why, _) => Some(why),
        mcp::Flow::Threw(why) => Some(why),
        mcp::Flow::Controller(_, why) => Some(why),
    }))
}

/// What the Apply that runs is at, for a person.
async fn applying() -> Option<String> {
    let status = serde_json::from_str(&deploy::reads::apply_status().await.compact());
    let status: serde_json::Value = status.ok()?;
    (status["state"] == "running").then(|| {
        match status["phase"].as_str() {
            Some("switching" | "testing") => "Downloading and starting it",
            Some("checking" | "pushing") => "Looking if all is well",
            _ => "Getting your server ready for it",
        }
        .into()
    })
}

/// Why the last Apply ended badly, once it is over.
async fn ended() -> Option<String> {
    let status = serde_json::from_str(&deploy::reads::apply_status().await.compact());
    let status: serde_json::Value = status.ok()?;
    let why = status["error"].as_str().filter(|w| !w.is_empty())?;
    (status["state"] == "failed").then(|| format!("It did not work: {why}"))
}

pub(super) async fn add(ctx: &Context, id: &str) -> Result<(), OpError> {
    if !apps::ids().contains(&id) {
        return Err(OpError::Failed);
    }
    let stand = site::switches::first_apps(ctx, &[id]).await?;
    if !stand.runs.contains(id) && !stand.wanted.contains(id) {
        let ask = serde_json::json!({ "id": id, "enabled": true });
        site::switches::set_module_enabled_entry(ctx, ask).await?;
    }
    TRIED.lock_ok().1 = true;
    Ok(())
}

pub(super) async fn own(ctx: &Context) -> Result<OwnHome, OpError> {
    let stand = site::switches::first_apps(ctx, &apps::ids()).await?;
    let doing = applying().await;
    let tried = TRIED.lock_ok().0.clone();
    let problem = match (&doing, tried) {
        (Some(_), _) => None,
        (None, Some(why)) => Some(why),
        (None, None) => ended().await,
    };
    let front = FRONT.get().map(Vec::as_slice).unwrap_or_default();
    let ran = tokio::task::spawn_blocking({
        let front = front.to_vec();
        let on = stand.runs.clone();
        move || {
            let answers = |m: &&MovedApp| {
                let to = TcpStream::connect_timeout(&m.at, Duration::from_secs(1));
                on.contains(&m.id) && to.is_ok_and(|to| answers(crate::net::Sock::Tcp(to), "/"))
            };
            let up = front.iter().filter(answers).map(|m| m.id.clone());
            let runs: BTreeSet<String> = up.collect();
            apps::on_server(Server {
                wanted: stand.wanted.union(&on).cloned().collect(),
                runs,
                doing,
                problem,
            })
        }
    });
    ran.await.map_err(|_| OpError::Failed)
}

pub(super) async fn begins(ctx: &Context) -> bool {
    let stand = site::switches::first_apps(ctx, &apps::ids()).await;
    stand.is_ok_and(|s| s.runs.is_empty())
}
