//! Live deploy inputs only. The committed site and the sealed reader are
//! the two sources of GitHub identity. No token or raw request reaches core.
use super::{github::committed_site, reader::Reader};
use crate::{
    api::wire::{ApiRequest, RootRun},
    service::{
        web::{machines, runners},
        webhook,
    },
};
use anyhow::{ensure, Context, Result};
use daedalus_deploy::{
    create::InstallationRepo,
    github_app::SiteGithub,
    offbox::OffboxHost,
    webhook::{accept::RunnerJob, owned::Host},
};
use daedalus_store::history::Table;
use serde_json::Value;
use std::time::{Duration, Instant};

pub(in crate::service) struct Inputs {
    reader: Reader,
}
impl Inputs {
    pub(in crate::service) fn new() -> Self {
        Self {
            reader: Reader::new(),
        }
    }
}

pub(super) fn listed(
    mut fetch: impl FnMut(&str) -> Result<Value>,
) -> Result<Vec<InstallationRepo>> {
    let mut repos = vec![];
    let mut total = 0;
    for page in 1..=10 {
        let data = fetch(&format!(
            "/installation/repositories?per_page=100&page={page}"
        ))?;
        total = data["total_count"].as_u64().unwrap_or(total);
        let Some(items) = data["repositories"].as_array() else {
            break;
        };
        for r in items {
            if !r["html_url"].is_string() {
                continue;
            }
            if let (Some(id), Some(name), Some(full), Some(branch)) = (
                r["id"].as_i64(),
                r["name"].as_str(),
                r["full_name"].as_str(),
                r["default_branch"].as_str(),
            ) {
                if (1..=9_007_199_254_740_991).contains(&id) {
                    repos.push(InstallationRepo {
                        id,
                        name: name.into(),
                        full_name: full.into(),
                        default_branch: branch.into(),
                    })
                }
            }
        }
        if items.len() < 100 || repos.len() as u64 >= total {
            break;
        }
    }
    repos.sort_by_cached_key(|r| r.name.to_lowercase());
    Ok(repos)
}

impl Host for Inputs {
    fn site(&self) -> Option<SiteGithub> {
        committed_site()
    }
    fn installation(&mut self) -> Result<Option<i64>> {
        self.reader
            .webhook_installation()
            .context("deploy reader unavailable")
    }
    fn listing(&mut self) -> Result<Vec<InstallationRepo>> {
        listed(|path| {
            let response = self.reader.gh(path, None);
            ensure!(response.status == 200, "installation listing unavailable");
            response.body.context("missing installation listing")
        })
    }
    fn job_rows(
        &self,
        job: &RunnerJob,
        jobs: Vec<String>,
        runners: Vec<String>,
    ) -> Result<Vec<(Table, String)>> {
        runners::webhook_job(&serde_json::to_value(job)?, jobs, runners)
    }
    fn wake_runners(&mut self) {
        runners::live::wake()
    }
    fn wake_scheduler(&mut self) {
        webhook::wake_scheduler()
    }
    fn refresh(&mut self) -> Result<()> {
        static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
        {
            let mut last = LAST.lock().unwrap_or_else(|p| p.into_inner());
            if last.is_some_and(|v| v.elapsed() < Duration::from_secs(60)) {
                return Ok(());
            }
            *last = Some(Instant::now());
        }
        // Only the fixed token minter, with no selectors or caller payload.
        // Detach once started. Its unit and outcome remain in root history.
        let result = tokio::runtime::Handle::current().block_on(machines::call(
            ApiRequest::RootRun(RootRun {
                verb: "github-token".into(),
                selectors: Default::default(),
                payload: None,
                detach: Some(true),
            }),
        ));
        let Ok(Ok(raw)) = result else {
            anyhow::bail!("token refresh refused")
        };
        let reply: Value = serde_json::from_str(raw.get())?;
        ensure!(
            reply["run"].is_string() && (reply["outcome"].is_null() || reply["outcome"] == "done"),
            "token refresh not started"
        );
        Ok(())
    }
    fn warn(&self, id: &str, note: &str) {
        tracing::warn!(delivery = id, "{}", note)
    }
    fn failed(&self, id: &str) {
        tracing::warn!(delivery = id, "webhook after-commit error")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn listing_requires_real_rows_and_the_last_page() {
        let mut count = 0;
        let page = json!({"id":72,"name":"widget","full_name":"acme/widget","default_branch":"main","html_url":"https://github.com/acme/widget"});
        let mut fetch = |path: &str| {
            count += 1;
            assert_eq!(
                path,
                format!("/installation/repositories?per_page=100&page={count}")
            );
            if count == 1 {
                Ok(json!({"total_count":101,"repositories":vec![page.clone();100]}))
            } else {
                Ok(json!({"total_count":101,"repositories":[{"id":73,"name":"bad"},page]}))
            }
        };
        assert_eq!(listed(&mut fetch).unwrap().len(), 101);
        assert_eq!(count, 2);
        assert!(listed(|_| anyhow::bail!("offline")).is_err());
    }
}
