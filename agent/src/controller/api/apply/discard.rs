//! Discard never publishes or deletes an app. The applied manifest, writer
//! generation and draft revision are pinned before the single local commit.
use super::*;
use daedalus_deploy::{apps::ManifestEntry, desired::PublicClientSettings};
use daedalus_store::ownership::{Admission, Observation, Request};
use sha2::{Digest, Sha256};

fn stopped() -> ApiError {
    unavailable("the pending changes could not be discarded")
}
fn refusal(reason: String) -> wire::ApplyDiscarded {
    wire::ApplyDiscarded {
        reason: Some(reason),
        ..Default::default()
    }
}

enum Change<'a> {
    Keep(String),
    Draft(&'static str),
    Restore(&'a ManifestEntry),
}
fn classify<'a>(name: &str, manifest: &'a [ManifestEntry]) -> Result<Change<'a>, ApiError> {
    Ok(match name {
        "site" => Change::Draft("the site"),
        "network" => Change::Draft("the network edits"),
        "nodes" => Change::Keep("the machines".into()),
        _ => match manifest.iter().rev().find(|a| a.name == name) {
            Some(m) if m.managed_in_nix => return Err(stopped()),
            Some(m) if !m.awaiting_image => Change::Restore(m),
            _ => Change::Keep(format!("{name} (new since the last Apply)")),
        },
    })
}
fn answer(changes: &[Change<'_>], dropped: bool) -> wire::ApplyDiscarded {
    let mut out = wire::ApplyDiscarded::default();
    for change in changes {
        match change {
            Change::Keep(s) => out.kept.push(s.clone()),
            Change::Restore(m) => out.discarded.push(m.name.clone()),
            Change::Draft(what) if dropped => out.discarded.push((*what).into()),
            Change::Draft(what) => out
                .kept
                .push(format!("{what} (edited while discarding; look again)")),
        }
    }
    out
}

impl Api {
    pub(crate) fn apply_discard(
        &self,
        actor: &str,
        key: &str,
    ) -> Result<wire::ApplyDiscarded, ApiError> {
        self.has(Capability::ApplyRunner)?;
        self.has(Capability::SiteDraft)?;
        if actor.is_empty() || actor.len() > 200 || actor.chars().any(char::is_control) {
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                "invalid discard actor",
            ));
        }
        let _guard = publication::lock()?;
        let owner = publication::Owner::configured()?.ok_or_else(stopped)?;
        let fence = owner.fence().ok_or_else(stopped)?;
        let mut store = open_store()?;
        let mut ledger = self.deploy_writer()?;
        let _site = crate::service::deploy_site_lock().map_err(|_| stopped())?;
        // Read before the preview, so even a change racing its inputs is kept.
        let prior = store.draft_read().map_err(|_| stopped())?;
        if prior.owner != Owner::Store {
            return Err(stopped());
        }
        let g = self.gather(&store)?;
        if let Some(reason) = self.reconcile(&mut store, &g.fetched.status)? {
            return Ok(refusal(reason));
        }
        if let Some(phase) = g.running.as_ref() {
            return Ok(refusal(format!("an apply is already running ({phase})")));
        }
        if !self.apply_idle() {
            return Ok(refusal(
                "an apply is already running or its status is unavailable".into(),
            ));
        }
        let preview = executor::preview(&g.inputs()).ok_or_else(stopped)?.preview;
        let manifest = crate::service::discard_manifest().map_err(|_| stopped())?;
        let remote: Vec<ManifestEntry> =
            serde_json::from_value(g.fetched.manifest).map_err(|_| stopped())?;
        let changes = preview
            .changed
            .iter()
            .map(|c| {
                if remote.iter().rev().find(|a| a.name == c.name)
                    != manifest.iter().rev().find(|a| a.name == c.name)
                {
                    return Err(stopped());
                }
                classify(&c.name, &manifest)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut entries = vec![];
        let mut revision = None;
        for c in &changes {
            match c {
                Change::Restore(m) => entries.push((
                    *m,
                    crate::service::sealed_keys(&m.name).map_err(|_| stopped())?,
                )),
                Change::Draft(_) => revision = Some(prior.revision),
                Change::Keep(_) => {}
            }
        }
        let policy = export_data("apps.json")
            .map(|v| PublicClientSettings::from_export(&v))
            .ok_or_else(stopped)?;
        let mut intent = Sha256::new();
        intent.update(prior.revision.to_be_bytes());
        intent.update(g.fetched.registry.as_bytes());
        let digest: [u8; 32] = intent.finalize().into();
        let request = || Request {
            principal: actor,
            operation: "apply.discard",
            target: "site/discard",
            key,
            intent: &digest,
        };
        let id = crate::util::mint_id();
        owner.gate(&id, "claim")?;
        let result = (|| {
            let Admission::New(run) = store.admit(fence, request(), true).map_err(|_| stopped())?
            else {
                return Err(stopped());
            };
            store
                .begin_effect(fence, run, request(), true)
                .map_err(|_| stopped())?;
            let result = ledger.discard_owned(
                g.fetched.registry.as_bytes(),
                &entries,
                &policy,
                revision,
                chrono::Utc::now().timestamp_millis(),
            );
            let observation = if result.is_ok() {
                Observation::Applied
            } else {
                Observation::NotApplied
            };
            store
                .observe(fence, run, observation)
                .map_err(|_| stopped())?;
            result
                .map(|dropped| answer(&changes, dropped))
                .map_err(|_| stopped())
        })();
        owner.gate(&id, "finish")?;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discard_keeps_nodes_new_apps_and_concurrent_edits() {
        let mut entry:ManifestEntry=serde_json::from_value(serde_json::json!({
          "name":"app","managedInNix":false,"stage":"live","postgres":false,"litellm":false,"prometheus":false,
          "auth":{"mode":"native","allowedGroups":[]},"presentation":{"description":"sample"}
        })).unwrap();
        let mut new = entry.clone();
        new.name = "waiting".into();
        new.awaiting_image = true;
        let manifest = vec![entry.clone(), new];
        let changes = ["app", "missing", "waiting", "site", "network", "nodes"]
            .map(|n| classify(n, &manifest).unwrap());
        let done = answer(&changes, true);
        assert_eq!(done.discarded, ["app", "the site", "the network edits"]);
        assert_eq!(
            done.kept,
            [
                "missing (new since the last Apply)",
                "waiting (new since the last Apply)",
                "the machines"
            ]
        );
        let conflict = answer(&changes, false);
        assert_eq!(conflict.discarded, ["app"]);
        assert_eq!(
            conflict.kept[2],
            "the site (edited while discarding; look again)"
        );
        assert_eq!(
            conflict.kept[3],
            "the network edits (edited while discarding; look again)"
        );
        entry.managed_in_nix = true;
        assert!(classify("app", &[entry]).is_err());
    }
}
