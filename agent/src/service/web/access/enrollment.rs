//! Machine enrollment and device pairing behind the controller's private HTTPS boundary.
//! No legacy fallback, cookies, browser authority or trust in the peer's
//! network address. The original /api/agent/enroll belongs to the legacy
//! writer until transfer. These are distinct, opt-in endpoints.
//!
//! A phone comes with a ticket first (daedalus_core::joining): `ask` proves the
//! box's key to it, `claim` takes the ticket for good, `pickup` brings the
//! invitation once the owner approved in the browser (phones.rs). Then the
//! exchange a machine makes, and only for the approved key and tunnel key. A
//! device that asks for no tunnel reaches the box on its own network alone.
//! Until the approval nothing here opens the store or calls the VPN.
use super::{super::refuse, *};
use crate::controller::{
    authority::Authority,
    enrollment::{host::Host, tickets::Tickets},
    rotation::Keys,
    vpn::Provider,
};
use anyhow::ensure;
use daedalus_core::{
    identity::Identity,
    invitation::{Hello, Proof, Purpose},
    joining::{
        Ask, Claim, PickUp, ASK, CHALLENGE as PAIR_CHALLENGE, CLAIM, PICK_UP, REDEEM as PAIR_REDEEM,
    },
    wireguard::Remote,
};
use daedalus_store::Store;
use std::path::PathBuf;

const CHALLENGE: &str = "/api/agent/enroll/challenge";
const REDEEM: &str = "/api/agent/enroll/redeem";

pub(super) fn owns(path: &str) -> bool {
    matches!(path, CHALLENGE | REDEEM) || pairs(path)
}
/// The phone's own: counted per address.
fn pairs(path: &str) -> bool {
    matches!(path, ASK | CLAIM | PICK_UP | PAIR_CHALLENGE | PAIR_REDEEM)
}

type Provision = dyn Fn(Purpose, &[u8; 32], &str) -> Result<Remote> + Send + Sync;
type Remove = dyn Fn(&[u8; 32], &str) -> Result<()> + Send + Sync;
struct Vpn {
    provision: Box<Provision>,
    remove: Box<Remove>,
}

pub(super) struct Enrollment {
    authority: PathBuf,
    witness: PathBuf,
    file: PathBuf,
    keys: Arc<Keys>,
    provider: Option<Vpn>,
    slot: Semaphore,
    tickets: Mutex<Tickets>,
}

enum Request {
    Probe,
    Ask(Ask),
    Claim(Claim),
    PickUp(PickUp),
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
    match path {
        ASK => return read(input).map(Request::Ask),
        CLAIM => return read(input).map(Request::Claim),
        PICK_UP => return read(input).map(Request::PickUp),
        _ => {}
    }
    let purpose = match path {
        PAIR_CHALLENGE | PAIR_REDEEM => Purpose::Device,
        CHALLENGE | REDEEM => Purpose::Machine,
        _ => anyhow::bail!("unknown enrollment route"),
    };
    match path {
        CHALLENGE | PAIR_CHALLENGE => Ok(Request::Challenge(purpose, read(input)?)),
        REDEEM | PAIR_REDEEM => Ok(Request::Redeem(purpose, read(input)?)),
        _ => anyhow::bail!("unknown enrollment route"),
    }
}

fn read<T: serde::de::DeserializeOwned>(input: &[u8]) -> Result<T> {
    serde_json::from_slice(input).map_err(|_| anyhow::anyhow!("invalid request"))
}

/// The address Traefik took the connection from: the last one it wrote, an
/// IPv6 one by its /64 as the links count it. It only counts requests; no
/// address is ever a credential.
fn address(parts: &Parts) -> String {
    let last = parts.headers.get_all("x-forwarded-for").iter().next_back();
    last.and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit(',').next())
        .map(|v| match v.trim().parse::<std::net::IpAddr>() {
            Ok(ip) => crate::controller::link::ip_bucket(ip).to_string(),
            Err(_) => v.trim().chars().take(64).collect(),
        })
        .unwrap_or_default()
}

/// Another writer held the witness: nothing was read, spent or changed, so
/// the same request may come again.
fn busy(e: &anyhow::Error) -> bool {
    e.chain()
        .any(|c| matches!(c.downcast_ref(), Some(std::fs::TryLockError::WouldBlock)))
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
        use std::env::var_os;
        if var_os("DAEDALUS_ENROLLMENT_AUTHORITY").is_none() {
            return Ok(None);
        }
        let path = |name: &str| -> Result<PathBuf> {
            var_os(name)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .ok_or_else(|| anyhow::anyhow!("missing enrollment path"))
        };
        let keys = super::super::machines::api().and_then(|api| api.keys());
        let keys = keys.ok_or_else(|| anyhow::anyhow!("no key of this home"))?;
        let provider = Provider::configured()?.map(|p| {
            let p = Arc::new(p);
            let vpn = p.clone();
            Vpn {
                provision: Box::new(move |purpose, exchange, peer| {
                    p.provision(purpose, exchange, peer)
                }),
                remove: Box::new(move |exchange, peer| vpn.remove(exchange, peer)),
            }
        });
        Ok(Some(Arc::new(Self {
            authority: path("DAEDALUS_ENROLLMENT_AUTHORITY")?,
            witness: path("DAEDALUS_ENROLLMENT_WITNESS")?,
            file: path("DAEDALUS_CONTROLLER_STORE")?,
            keys,
            provider,
            slot: Semaphore::new(1),
            tickets: Mutex::default(),
        })))
    }

    pub(super) fn tickets(&self) -> std::sync::MutexGuard<'_, Tickets> {
        self.tickets.lock().unwrap()
    }
    /// The home's key of today.
    pub(super) fn identity(&self) -> Identity {
        self.keys.forward()
    }
    pub(super) fn has_tunnels(&self) -> bool {
        self.provider.is_some()
    }
    /// An owner's act: it waits a moment for a machine's report to let go of
    /// the witness, where a device is told to ask again.
    pub(super) fn patient<T>(&self, action: impl Fn(&mut Host<'_>) -> Result<T>) -> Result<T> {
        let started = std::time::Instant::now();
        loop {
            match self.with_host(&action) {
                Err(e) if busy(&e) && started.elapsed() < Duration::from_secs(3) => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                done => return done,
            }
        }
    }
    /// Every withdrawn peer, removed and confirmed absent by the provider.
    pub(super) fn remove_peers(&self) -> Result<()> {
        self.patient(|host| {
            host.reconcile(|exchange, peer| match &self.provider {
                Some(vpn) => (vpn.remove)(exchange, peer),
                None => anyhow::bail!("no tunnel provider"),
            })
        })?;
        Ok(())
    }

    /// What a ticket's requests need: this process and no store.
    /// For a phone met by a code, its approval too, which opens the store.
    fn ticket(&self, req: &Request) -> Result<Response<Body>> {
        let mut tickets = self.tickets();
        match req {
            Request::Ask(a) => {
                ensure!(tickets.unclaimed(&a.ticket, now()), "no such ticket");
                answer(&a.answer(&self.identity())?)
            }
            Request::Claim(c) => {
                ensure!(c.peer.is_none() || self.has_tunnels(), "no tunnel provider");
                let claimed = tickets.claim(c, &self.identity(), now())?;
                let met = tickets.met(&c.ticket());
                drop(tickets);
                if let Some((session, id)) = met {
                    self.approve_met(&session, &id, &c.key)?;
                }
                answer(&claimed)
            }
            Request::PickUp(p) => answer(&tickets.pick_up(p, &self.identity(), now())?),
            _ => anyhow::bail!("not a ticket"),
        }
    }

    fn with_host<T>(&self, action: impl FnOnce(&mut Host<'_>) -> Result<T>) -> Result<T> {
        // Store::open can create a new DB. A missing store must
        // fail closed before any attempt to open it.
        ensure!(
            self.file.symlink_metadata()?.is_file(),
            "missing enrollment store"
        );
        let mut store = Store::open(&self.file)?;
        action(&mut Host {
            authority: &self.authority,
            witness: &self.witness,
            identity: &self.identity(),
            store: &mut store,
        })
    }

    fn execute(&self, req: Request, started: std::time::Instant) -> Result<Response<Body>> {
        self.with_host(|host| self.exchange(host, req, started))
    }

    fn exchange(
        &self,
        host: &mut Host<'_>,
        req: Request,
        started: std::time::Instant,
    ) -> Result<Response<Body>> {
        match req {
            Request::Probe => {
                ensure!(self.provider.is_some(), "no tunnel provider");
                let a = Authority::load(&self.authority, &self.identity())?;
                host.store
                    .with_current_sessions(&self.witness, a.epoch(), |_| Ok(()))?;
                Ok(refuse(StatusCode::NO_CONTENT))
            }
            Request::Challenge(purpose, hello) => {
                ensure!(
                    !hello.scope.remote || self.provider.is_some(),
                    "no tunnel provider"
                );
                // The owner approved this key with this tunnel key, just now.
                ensure!(
                    purpose == Purpose::Machine
                        || self
                            .tickets()
                            .approved(&hello.scope.key, hello.peer.as_deref(), now()),
                    "not approved"
                );
                answer(&host.challenge(hello, purpose)?)
            }
            // The approval once more, now that the phone comes in with it:
            // the owner may have taken it back since the challenge.
            Request::Redeem(Purpose::Device, proof) => {
                let hello = &proof.challenge.hello;
                let (key, peer) = (hello.scope.key, hello.peer.clone());
                ensure!(
                    self.tickets().enter(&key, peer.as_deref(), now()),
                    "not approved"
                );
                let answered = self.redeem(host, Purpose::Device, proof, started);
                match answered {
                    Ok(_) => self.tickets().joined(&key),
                    Err(_) => self.tickets().left_out(&key),
                }
                answered
            }
            Request::Redeem(purpose, proof) => self.redeem(host, purpose, proof, started),
            _ => anyhow::bail!("not an exchange"),
        }
    }

    fn redeem(
        &self,
        host: &mut Host<'_>,
        purpose: Purpose,
        proof: Proof,
        started: std::time::Instant,
    ) -> Result<Response<Body>> {
        match proof.challenge.hello.scope.remote {
            true => {
                let provider = self
                    .provider
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("no tunnel provider"))?;
                let receipt = host.redeem_remote(proof, purpose, |exchange, peer| {
                    // The route fixed the purpose. Host checked it against the
                    // signed proof and the current invitation before this call.
                    let result = (provider.provision)(purpose, exchange, peer)?;
                    ensure!(
                        started.elapsed() < Duration::from_secs(8),
                        "late VPN readback"
                    );
                    Ok(result)
                })?;
                answer(&receipt)
            }
            false => answer(&host.redeem_local(proof, purpose)?),
        }
    }

    pub(super) async fn handle(self: &Arc<Self>, parts: Parts, body: Incoming) -> Response<Body> {
        let started = std::time::Instant::now();
        if pairs(parts.uri.path()) {
            let (current, from) = (self.clone(), address(&parts));
            let admitted = blocking(move || Ok(current.tickets().admit(&from, now()))).await;
            if !admitted.unwrap_or(false) {
                return refuse(StatusCode::TOO_MANY_REQUESTS);
            }
        }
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
        if matches!(
            request,
            Request::Ask(_) | Request::Claim(_) | Request::PickUp(_)
        ) {
            let current = self.clone();
            return blocking(move || {
                Ok(current
                    .ticket(&request)
                    .unwrap_or_else(|_| refuse(StatusCode::FORBIDDEN)))
            })
            .await
            .unwrap_or_else(|_| refuse(StatusCode::SERVICE_UNAVAILABLE));
        }
        let current = self.clone();
        blocking(move || {
            // Keep the permit until the blocking worker really exits, even
            // after a client disconnect. No external call is replayed.
            let Ok(_slot) = current.slot.try_acquire() else {
                return Ok(refuse(StatusCode::SERVICE_UNAVAILABLE));
            };
            match current.execute(request, started) {
                Err(e) if busy(&e) => Ok(refuse(StatusCode::SERVICE_UNAVAILABLE)),
                done => done,
            }
        })
        .await
        .unwrap_or_else(|_| refuse(StatusCode::FORBIDDEN))
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(super) mod tests;

#[cfg(test)]
mod requests {
    use super::*;
    use hyper::Request as Http;

    #[test]
    fn no_browser_credentials_or_query_or_legacy_callback() {
        assert!(!owns("/api/agent/enroll"));
        assert!(!owns("/api/agent/enroll/redeem/"));
        for header in [
            "origin",
            "sec-fetch-site",
            "authorization",
            "cookie",
            "content-encoding",
            "x-reader-token",
        ] {
            let req = Http::head(CHALLENGE)
                .header(header, "present")
                .body(())
                .unwrap();
            assert!(parse(&req.into_parts().0, &[]).is_err());
        }
        for req in [
            Http::get(CHALLENGE),
            Http::head(REDEEM),
            Http::head(format!("{CHALLENGE}?other")),
            Http::post(REDEEM),
        ] {
            assert!(parse(&req.body(()).unwrap().into_parts().0, &[]).is_err());
        }
    }
}
