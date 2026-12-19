//! The live entry point has no unowned fallback. Stage repository links
//! from the reader, recheck the routing fields in the writer transaction,
//! then commit the link, job journal, delivery and answer together.
use super::{
    accept::{self, Envelope, Notifications, Reads, RunnerJob},
    Answer, Ledger, PushReads, VerifiedDelivery,
};
use crate::{
    apps::App,
    create::InstallationRepo,
    github_app::SiteGithub,
    push::{PinnedApp, PushApp},
};
use anyhow::{ensure, Result};
use daedalus_store::{history::Table, ownership::Fence, Store};
use rusqlite::{Connection, Error};
use std::path::Path;

pub trait Host {
    fn site(&self) -> Option<SiteGithub>;
    /// None is the minter reporting no known installation. Transport
    /// failure must not relax an otherwise-known installation check.
    fn installation(&mut self) -> Result<Option<i64>>;
    fn listing(&mut self) -> Result<Vec<InstallationRepo>>;
    fn job_rows(
        &self,
        job: &RunnerJob,
        jobs: Vec<String>,
        runners: Vec<String>,
    ) -> Result<Vec<(Table, String)>>;
    fn wake_runners(&mut self);
    fn wake_scheduler(&mut self);
    fn refresh(&mut self) -> Result<()>;
    fn warn(&self, id: &str, note: &str);
    fn failed(&self, id: &str);
}

type Routes = Vec<(String, PushApp)>;
fn routes(apps: Vec<App>) -> Routes {
    apps.into_iter()
        .map(|a| {
            (
                a.name,
                PushApp {
                    id: a.id,
                    github_repo_id: a.github_repo_id,
                    build_on_box: a.build_on_box,
                    managed_in_nix: a.managed_in_nix,
                    source_mode: a.source_mode,
                    build_strategy: a.build_strategy,
                    build_publish: a.build_publish,
                },
            )
        })
        .collect()
}
fn lookup(apps: &Routes, id: i64, name: &str) -> Option<(String, PushApp)> {
    // projection::registry returns apps in name order.
    apps.iter()
        .find(|(_, a)| a.github_repo_id == Some(id))
        .or_else(|| apps.iter().find(|(n, _)| n == &name.to_lowercase()))
        .cloned()
}

struct Request<'a, H> {
    host: &'a mut H,
    fence: Fence<'a>,
    site: Option<SiteGithub>,
    apps: Routes,
    pin: Option<(String, i64)>,
    job: Option<RunnerJob>,
    failed: bool,
    recorded: bool,
}
impl<H: Host> PushReads for Request<'_, H> {
    fn owner_id(&mut self) -> Option<i64> {
        Some(self.site.as_ref()?.app.as_ref()?.owner_id)
    }
    fn installation_id(&mut self) -> Option<i64> {
        self.host.installation().unwrap_or_else(|_| {
            self.failed = true;
            None
        })
    }
    fn app_for_repository(&mut self, id: i64, name: &str) -> Option<(String, PushApp)> {
        lookup(&self.apps, id, name)
    }
    fn link_app_repo(&mut self, name: &str) -> Option<i64> {
        if self.failed {
            return None;
        }
        let (_, app) = self.apps.iter().find(|(n, _)| n == name)?;
        if app.github_repo_id.is_some() {
            return app.github_repo_id;
        }
        let listed = self.host.listing().ok()?;
        let named = listed.iter().find(|r| r.name.eq_ignore_ascii_case(name))?;
        self.pin = Some((app.id.clone(), named.id));
        Some(named.id)
    }
}

impl<H: Host> Reads for Request<'_, H> {
    fn runner_account(&mut self, id: i64) -> Option<String> {
        let site = self.site.as_ref()?;
        let app = site.app.as_ref()?;
        if app.owner_id == id {
            return Some(app.owner.clone());
        }
        site.trusted_accounts
            .iter()
            .rev()
            .find(|a| a.id == id)
            .map(|a| a.login.clone())
    }
    fn record_runner_job(&mut self, job: &RunnerJob) -> rusqlite::Result<()> {
        self.job = Some(job.clone());
        Ok(())
    }
    fn finalize(&mut self, db: &Connection, d: &VerifiedDelivery) -> rusqlite::Result<()> {
        if self.failed {
            return Err(Error::InvalidQuery);
        }
        if let Some(p) = &d.push {
            let current = routes(Ledger::owned_apps_in(db).map_err(|_| Error::InvalidQuery)?);
            let r = &p.repository;
            if lookup(&current, r.id, &r.name) != lookup(&self.apps, r.id, &r.name) {
                return Err(Error::InvalidQuery);
            }
        }
        if let Some((id, pin)) = &self.pin {
            if !Ledger::pin_repository_in(db, id, *pin).map_err(|_| Error::InvalidQuery)? {
                return Err(Error::InvalidQuery);
            }
        }
        if let Some(job) = &self.job {
            Store::webhook_runner_in(db, self.fence, |jobs, runners| {
                self.host.job_rows(job, jobs, runners)
            })
            .map_err(|_| Error::InvalidQuery)?;
            self.recorded = true;
        }
        Ok(())
    }
}
impl<H: Host> Notifications for Request<'_, H> {
    fn wake_scheduler(&mut self) {
        self.host.wake_scheduler()
    }
    fn request_token_refresh(&mut self) -> rusqlite::Result<()> {
        self.host.refresh().map_err(|_| Error::InvalidQuery)
    }
    fn pinned_apps(&mut self) -> rusqlite::Result<Vec<PinnedApp>> {
        Ok(self
            .apps
            .iter()
            .map(|(name, a)| PinnedApp {
                name: name.clone(),
                github_repo_id: a.github_repo_id,
            })
            .collect())
    }
    fn warn_repository_move(&mut self, id: &str, note: &str) {
        self.host.warn(id, note)
    }
    fn after_commit_error(&mut self, id: &str) {
        self.host.failed(id)
    }
}

/// Open for exactly the configured writer. Never adopt a later generation
/// from the database on a stale process's behalf.
pub fn deliver(
    path: &Path,
    fence: Fence,
    e: &Envelope,
    host: &mut impl Host,
    mint: &mut dyn FnMut() -> String,
    now: i64,
) -> Result<Answer> {
    ensure!(e.valid(), "invalid delivery");
    let mut ledger = Ledger::open_owned(path, fence)?;
    let apps = if matches!(e.delivery.event.as_str(), "push" | "repository") {
        routes(ledger.owned_apps()?)
    } else {
        vec![]
    };
    let site = if matches!(e.delivery.event.as_str(), "push" | "workflow_job") {
        host.site()
    } else {
        None
    };
    let mut request = Request {
        host,
        fence,
        site,
        apps,
        pin: None,
        job: None,
        failed: false,
        recorded: false,
    };
    let answer = accept::accept_and_notify(e, &mut request, &mut ledger, mint, now)?;
    if request.recorded && answer.status == 200 {
        request.host.wake_runners()
    }
    Ok(answer)
}
