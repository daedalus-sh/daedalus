//! Only live Rust dispatch enters this path. A replay cannot start another
//! external effect. A missing effect response remains for reconciliation.
use super::*;
use anyhow::{ensure, Context as _, Result};
use daedalus_deploy::{exporter::FAMILY, ledger::Ledger};
use daedalus_store::{
    ownership::{Admission, Executor, Fence, Observation, Request},
    Store,
};
use sha2::{Digest, Sha256};

pub(super) async fn execute<F>(
    operation: &'static str,
    target: String,
    input: Value,
    work: F,
) -> Reply
where
    F: FnOnce(&mut Ledger, &str) -> Result<Result<OJson, String>> + Send + 'static,
{
    dispatch(operation, target, input, Envelope::Result, work).await
}

/// Registry save and delete throw on refusal and create returns the
/// name/link pair directly. Never add a second Result envelope.
pub(super) async fn execute_raw<F>(
    operation: &'static str,
    target: String,
    input: Value,
    work: F,
) -> Reply
where
    F: FnOnce(&mut Ledger, &str) -> Result<Result<OJson, String>> + Send + 'static,
{
    dispatch(operation, target, input, Envelope::Raw, work).await
}

pub(super) async fn outcome<F>(
    operation: &'static str,
    target: String,
    input: Value,
    work: F,
) -> Reply
where
    F: FnOnce(&mut Ledger, &str) -> Result<Result<OJson, String>> + Send + 'static,
{
    dispatch(operation, target, input, Envelope::Outcome, work).await
}

#[derive(Clone, Copy)]
enum Envelope {
    Outcome,
    Result,
    Raw,
}

impl Envelope {
    fn finish(self, answer: Result<OJson, String>) -> (Observation, Option<OJson>) {
        match (self, answer) {
            (Self::Result, Ok(value)) => (Observation::Applied, Some(ok(value))),
            (Self::Raw, Ok(value)) => (Observation::Applied, Some(value)),
            (Self::Outcome, Ok(_)) => (
                Observation::Applied,
                Some(OJson::obj(vec![("ok", OJson::Bool(true))])),
            ),
            (Self::Result | Self::Outcome, Err(reason)) => {
                (Observation::NotApplied, Some(refused(reason)))
            }
            (Self::Raw, Err(_)) => (Observation::NotApplied, None),
        }
    }
}

async fn dispatch<F>(
    operation: &'static str,
    target: String,
    input: Value,
    envelope: Envelope,
    work: F,
) -> Reply
where
    F: FnOnce(&mut Ledger, &str) -> Result<Result<OJson, String>> + Send + 'static,
{
    if super::super::comparing() {
        return Err(OpError::Failed);
    }
    let grant = crate::service::web::machine_writes::GRANT
        .try_with(Clone::clone)
        .map_err(|_| OpError::Failed)?;
    let actor = grant.actor.ok_or(OpError::Failed)?;
    let value = tokio::task::spawn_blocking(move || -> Result<OJson> {
        ensure!(
            std::env::var("DAEDALUS_DEPLOY_GENERATION").as_deref() == Ok("rust"),
            "inactive writer"
        );
        let epoch = std::env::var("DAEDALUS_DEPLOY_EPOCH")?;
        let path = std::path::PathBuf::from(
            std::env::var_os("DAEDALUS_CONTROLLER_STORE").context("controller store")?,
        );
        let fence = Fence {
            family: FAMILY,
            executor: Executor::Rust,
            epoch: &epoch,
            generation: std::env::var("DAEDALUS_DEPLOY_WRITER_GENERATION")?.parse()?,
        };
        let mut ledger = Ledger::open_owned(&path, fence)?;
        let mut store = Store::open(&path)?;
        let intent: [u8; 32] = Sha256::digest(serde_json::to_vec(&input)?).into();
        let request = || Request {
            principal: &actor,
            operation,
            target: &target,
            key: &grant.request,
            intent: &intent,
        };
        let Admission::New(id) = store.admit(fence, request(), true)? else {
            anyhow::bail!("already admitted")
        };
        store.begin_effect(fence, id, request(), true)?;
        let (observed, reply) = envelope.finish(work(&mut ledger, &actor)?);
        store.observe(fence, id, observed)?;
        tracing::info!(operation, run = id, "deploy request settled");
        reply.context("registry request refused")
    })
    .await
    .map_err(|_| OpError::Failed)?
    .map_err(|_| OpError::Failed)?;
    super::super::raw(&value)
}

/// Resolve the caller from the authorized request, run checks on owned
/// state and ask for one typed verb. Return a RootAnswer without wrapping it
/// in a Result. This path never accepts raw input for request hashing.
pub(super) async fn execute_root<F>(prepare: F) -> Reply
where
    F: FnOnce(&Ledger, &str) -> Result<Result<verbs::RootCall, verbs::RootAnswer>, OpError>
        + Send
        + 'static,
{
    let answer = run_root(prepare).await?.unwrap_or_else(|refusal| refusal);
    super::super::raw(&root_answer(&answer.outcome, &answer.detail))
}

/// The browser throws on a deploy policy refusal. MCP reports the exact
/// reason. Keep it separate from the host's own RootAnswer for both callers.
pub(super) async fn run_root<F, E>(prepare: F) -> Result<Result<verbs::RootAnswer, E>, OpError>
where
    F: FnOnce(&Ledger, &str) -> Result<Result<verbs::RootCall, E>, OpError> + Send + 'static,
    E: Send + 'static,
{
    if super::super::comparing() {
        return Err(OpError::Failed);
    }
    let grant = crate::service::web::machine_writes::GRANT
        .try_with(Clone::clone)
        .map_err(|_| OpError::Failed)?;
    let actor = grant.actor.ok_or(OpError::Failed)?;
    let api = crate::service::web::machines::api().ok_or(OpError::Failed)?;
    let (prepared, actor, api) = tokio::task::spawn_blocking(move || {
        let ledger = api.deploy_writer().map_err(|_| OpError::Failed)?;
        prepare(&ledger, &actor).map(|prepared| (prepared, actor, api))
    })
    .await
    .map_err(|_| OpError::Failed)??;
    let answer = match prepared {
        Err(reason) => return Ok(Err(reason)),
        Ok(call) => {
            let wait = Duration::from_millis(call.wait_ms);
            let run = tokio::task::spawn_blocking(move || {
                api.run_deploy_effect(call, &actor, &grant.request)
            });
            match tokio::time::timeout(wait, run).await {
                Ok(Ok(Ok(answer))) => answer,
                _ => {
                    verbs::root_answer(Err("the deployment request has no confirmed result".into()))
                }
            }
        }
    };
    Ok(Ok(answer))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registry_and_result_doors_keep_their_envelopes() {
        for body in [
            r#"{"ok":true}"#,
            r#"{"name":"demo","link":{"ok":false,"reason":"offline"}}"#,
        ] {
            let (state, answer) = Envelope::Raw.finish(Ok(serde_json::from_str(body).unwrap()));
            assert!(matches!(state, Observation::Applied));
            assert_eq!(answer.unwrap().compact(), body);
        }
        let (state, answer) = Envelope::Raw.finish(Err("invalid".into()));
        assert!(matches!(state, Observation::NotApplied));
        assert!(answer.is_none());
        assert_eq!(
            Envelope::Result
                .finish(Ok(OJson::Null))
                .1
                .unwrap()
                .compact(),
            r#"{"ok":true,"value":null}"#
        );
        assert_eq!(
            Envelope::Result
                .finish(Err("blocked".into()))
                .1
                .unwrap()
                .compact(),
            r#"{"ok":false,"reason":"blocked"}"#
        );
    }
}
