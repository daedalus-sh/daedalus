//! Machine enrollment and device pairing behind the controller's private HTTPS boundary.
//! No legacy fallback, cookies, browser authority or trust in the peer's
//! network address. The original /api/agent/enroll belongs to the legacy
//! writer until transfer. These are distinct, opt-in endpoints.
use super::{super::refuse, *};
use crate::{
    controller::{authority::Authority, enrollment::host::Host, vpn::Provider},
    node::enroll::invited::Remote,
};
use anyhow::ensure;
use daedalus_core::{
    identity::Identity,
    invitation::{Hello, Proof, Purpose},
};
use daedalus_store::{ownership::Executor, Store};
use std::path::PathBuf;

const CHALLENGE: &str = "/api/agent/enroll/challenge";
const REDEEM: &str = "/api/agent/enroll/redeem";

const PAIR_CHALLENGE: &str = "/api/device/pair/challenge";
const PAIR_REDEEM: &str = "/api/device/pair/redeem";

pub(super) fn owns(path: &str) -> bool {
    matches!(path, CHALLENGE | REDEEM | PAIR_CHALLENGE | PAIR_REDEEM)
}

type Provision = dyn Fn(Purpose, &[u8; 32], &str) -> Result<Remote> + Send + Sync;

pub(super) struct Enrollment {
    authority: PathBuf,
    witness: PathBuf,
    file: PathBuf,
    identity: Identity,
    generation: i64,
    provider: Option<Box<Provision>>,
    slot: Semaphore,
}

enum Request {
    Probe,
    Challenge(Purpose, Hello),
    Redeem(Purpose, Proof),
}

fn parse(parts: &Parts, input: &[u8]) -> Result<Request> {
    let headers = &parts.headers;
    ensure!(
        parts.uri.query().is_none()
            && ![
                "origin",
                "sec-fetch-site",
                "cookie",
                "authorization",
                "x-reader-token",
                "content-encoding"
            ]
            .iter()
            .any(|name| headers.contains_key(*name)),
        "unexpected enrollment metadata"
    );
    let path = parts.uri.path();
    if parts.method == Method::HEAD
        && matches!(path, CHALLENGE | PAIR_CHALLENGE)
        && input.is_empty()
    {
        return Ok(Request::Probe);
    }
    ensure!(
        parts.method == Method::POST
            && headers.get_all(header::CONTENT_TYPE).iter().count() == 1
            && headers
                .get(header::CONTENT_TYPE)
                .is_some_and(|v| v == "application/json"),
        "expected JSON POST"
    );
    let purpose = match path {
        PAIR_CHALLENGE | PAIR_REDEEM => Purpose::Device,
        CHALLENGE | REDEEM => Purpose::Machine,
        _ => anyhow::bail!("unknown enrollment route"),
    };
    match path {
        CHALLENGE | PAIR_CHALLENGE => Ok(Request::Challenge(
            purpose,
            serde_json::from_slice(input).map_err(|_| anyhow::anyhow!("invalid hello"))?,
        )),
        REDEEM | PAIR_REDEEM => Ok(Request::Redeem(
            purpose,
            serde_json::from_slice(input).map_err(|_| anyhow::anyhow!("invalid proof"))?,
        )),
        _ => anyhow::bail!("unknown enrollment route"),
    }
}

fn answer<T: serde::Serialize>(body: &T) -> Result<Response<Body>> {
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff")
        .body(full(serde_json::to_vec(body)?))?)
}

impl Enrollment {
    pub(super) fn configured() -> Result<Option<Arc<Self>>> {
        use std::env::{var, var_os};
        if var_os("DAEDALUS_ENROLLMENT_AUTHORITY").is_none() {
            return Ok(None);
        }
        let path = |name: &str| -> Result<PathBuf> {
            var_os(name)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .ok_or_else(|| anyhow::anyhow!("missing enrollment path"))
        };
        let generation = var("DAEDALUS_ENROLLMENT_GENERATION")?.parse::<i64>()?;
        ensure!(generation > 0, "invalid enrollment generation");
        let identity =
            crate::identity::load_at(&crate::core::paths::data_dir().join(crate::identity::FILE))?;
        let provider = Provider::configured()?.map(|p| {
            Box::new(move |purpose, exchange: &[u8; 32], peer: &str| {
                p.provision(purpose, exchange, peer)
            }) as Box<Provision>
        });
        Ok(Some(Arc::new(Self {
            authority: path("DAEDALUS_ENROLLMENT_AUTHORITY")?,
            witness: path("DAEDALUS_ENROLLMENT_WITNESS")?,
            file: path("DAEDALUS_CONTROLLER_STORE")?,
            identity,
            generation,
            provider,
            slot: Semaphore::new(1),
        })))
    }

    fn execute(&self, req: Request, started: std::time::Instant) -> Result<Response<Body>> {
        // Store::open can create a new DB. A missing transferred store must
        // fail closed before any attempt to open it.
        ensure!(
            self.file.symlink_metadata()?.is_file(),
            "missing enrollment store"
        );
        let mut store = Store::open(&self.file)?;
        let mut host = Host {
            authority: &self.authority,
            witness: &self.witness,
            identity: &self.identity,
            generation: self.generation,
            store: &mut store,
        };
        match req {
            Request::Probe => {
                ensure!(self.provider.is_some(), "no tunnel provider");
                let a = Authority::load(&self.authority, &self.identity)?;
                store.with_current_sessions(
                    &self.witness,
                    a.fence(Executor::Rust, self.generation),
                    |_| Ok(()),
                )?;
                Ok(refuse(StatusCode::NO_CONTENT))
            }
            Request::Challenge(purpose, hello) => {
                ensure!(
                    !hello.scope.remote || self.provider.is_some(),
                    "no tunnel provider"
                );
                answer(&host.challenge(hello, purpose)?)
            }
            Request::Redeem(purpose, proof) if proof.challenge.hello.scope.remote => {
                let provider = self
                    .provider
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("no tunnel provider"))?;
                answer(&host.redeem_remote(proof, purpose, |exchange, peer| {
                    // The route fixed the purpose. Host checked it against the
                    // signed proof and the current invitation before this call.
                    let result = provider(purpose, exchange, peer)?;
                    ensure!(
                        started.elapsed() < Duration::from_secs(8),
                        "late VPN readback"
                    );
                    Ok(result)
                })?)
            }
            Request::Redeem(purpose, proof) => answer(&host.redeem_local(proof, purpose)?),
        }
    }

    pub(super) async fn handle(self: &Arc<Self>, parts: Parts, body: Incoming) -> Response<Body> {
        let started = std::time::Instant::now();
        let Ok(Ok(data)) = tokio::time::timeout(
            Duration::from_secs(3),
            Limited::new(body, BODY_LIMIT).collect(),
        )
        .await
        else {
            return refuse(StatusCode::BAD_REQUEST);
        };
        let Ok(request) = parse(&parts, &data.to_bytes()) else {
            return refuse(StatusCode::BAD_REQUEST);
        };
        let current = self.clone();
        blocking(move || {
            // Keep the permit until the blocking worker really exits, even
            // after a client disconnect. No external call is replayed.
            let Ok(_slot) = current.slot.try_acquire() else {
                return Ok(refuse(StatusCode::SERVICE_UNAVAILABLE));
            };
            current.execute(request, started)
        })
        .await
        .unwrap_or_else(|_| refuse(StatusCode::FORBIDDEN))
    }
}

#[cfg(test)]
mod tests;
