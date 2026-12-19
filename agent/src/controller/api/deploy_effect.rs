//! Fixed foreground verbs for approved deploy writes. Never hash, log or
//! persist the payload. An interrupted call retains its exclusive target
//! until reconciliation, including across a change of caller or process.
use super::{
    apply::publication::Owner,
    wire::{self, Outcome},
    Api, Capability,
};
use anyhow::{bail, ensure, Context, Result};
use daedalus_deploy::{
    builds::is_app_name,
    verbs::{self, RootAnswer, RootCall},
};
use daedalus_store::{
    ownership::{Admission, Observation, Request},
    Store,
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, path::Path};

impl Api {
    pub(crate) fn deploy_recipients() -> Result<BTreeSet<String>> {
        let list: Vec<String> =
            serde_json::from_str(&std::env::var("DAEDALUS_DEPLOY_AGE_RECIPIENTS")?)?;
        let n = list.len();
        let pins: BTreeSet<_> = list.into_iter().collect();
        ensure!(
            n > 0
                && pins.len() == n
                && pins.iter().all(|p| p.starts_with("age1")
                    && p.bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())),
            "invalid encryption policy"
        );
        Ok(pins)
    }

    /// Call only after operation-specific policy and grant validation.
    /// Neither selector names nor the requested verb come from wire data.
    pub(crate) fn run_deploy_effect(
        &self,
        call: RootCall,
        actor: &str,
        request_id: &str,
    ) -> Result<RootAnswer> {
        self.has(Capability::Root)
            .ok()
            .context("root unavailable")?;
        let resource = match (
            call.verb,
            call.selectors.as_slice(),
            call.payload.as_deref(),
        ) {
            (
                "secret-set",
                [("app", app), ("action", action), ("key", key), ("actor", who)],
                payload,
            ) if is_app_name(app) && who == &verbs::root_actor(actor) => {
                ensure!(
                    daedalus_deploy::registry::secret_key_error(Some(&serde_json::Value::String(
                        key.clone()
                    )))
                    .is_none(),
                    "invalid key"
                );
                match (action.as_str(), payload) {
                    ("set", Some(text)) => ensure!(
                        text.len() <= verbs::SECRET_PAYLOAD_MAX
                            && daedalus_controller_core::vault::app_envelope(
                                text.as_bytes(),
                                &Self::deploy_recipients()?
                            ),
                        "invalid sealed value"
                    ),
                    ("remove", None) => {}
                    _ => bail!("invalid secret operation"),
                }
                format!("secret/{app}/{key}")
            }
            ("task-run", [("task", task)], None) => format!("task/{task}"),
            ("deploy", [("app", app)], None) if is_app_name(app) => format!("deploy/{app}"),
            ("workspace-clone", [("repo", repo), ("actor", who)], None)
                if who == &verbs::root_actor(actor) =>
            {
                format!("workspace/{}", repo.to_lowercase())
            }
            ("github-token", [], None) => "github-token".into(),
            _ => bail!("unsupported deploy operation"),
        };
        let target = format!("deploy/root/{resource}");
        let owner = Owner::configured().ok().flatten().context("inactive")?;
        let fence = owner.fence().context("inactive")?;
        let path = std::env::var_os("DAEDALUS_CONTROLLER_STORE").context("missing store")?;
        let mut store = Store::open(Path::new(&path))?;
        let intent: [u8; 32] = Sha256::digest(serde_json::to_vec(&call.selectors)?).into();
        let request = Request {
            principal: actor,
            operation: call.verb,
            target: &target,
            key: request_id,
            intent: &intent,
        };
        let p = wire::RootRun {
            verb: call.verb.into(),
            selectors: call
                .selectors
                .into_iter()
                .map(|(k, v)| (k.into(), v))
                .collect(),
            payload: call.payload,
            detach: None,
        };
        let Admission::New(id) = store.admit(fence, request, true)? else {
            bail!("already admitted")
        };
        store.begin_effect(fence, id, request, true)?;
        let reply = self
            .root_run_as(p, None, None)
            .ok()
            .context("no helper result")?;
        ensure!(
            reply.verb == call.verb && !reply.run.is_empty(),
            "wrong helper response"
        );
        let outcome = match reply.outcome {
            Some(Outcome::Done) => {
                store.observe(fence, id, Observation::Applied)?;
                "done"
            }
            Some(Outcome::Refused) => {
                store.observe(fence, id, Observation::NotApplied)?;
                "refused"
            }
            // The unit may have changed the host before it failed.
            Some(Outcome::Failed) => "failed",
            None => bail!("no result"),
        };
        Ok(RootAnswer {
            outcome: outcome.into(),
            detail: reply.detail,
        })
    }
}
