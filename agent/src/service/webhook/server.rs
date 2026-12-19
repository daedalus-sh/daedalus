//! Absence of the socket setting disables just the hook, independently
//! of the scheduler, passive copy and ownership transfer.
use super::serve;
use anyhow::{ensure, Context, Result};
use daedalus_deploy::{exporter::FAMILY, ledger::Ledger, webhook::owned};
use daedalus_store::ownership::{Executor, Fence};
use std::{
    env,
    os::unix::{
        fs::{FileTypeExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{Condvar, Mutex},
    time::Duration,
};
use tokio::sync::oneshot;

struct Signal(Mutex<bool>, Condvar);
impl Signal {
    const fn new() -> Self {
        Self(Mutex::new(false), Condvar::new())
    }
    fn set(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.1.notify_one();
    }
    fn wait(&self, limit: Duration) -> bool {
        let lock = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let (mut flag, _) = self
            .1
            .wait_timeout_while(lock, limit, |f| !*f)
            .unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *flag)
    }
}
static WAKE: Signal = Signal::new();
pub(in crate::service) fn wake_scheduler() {
    WAKE.set()
}
/// Coalesce duplicate wakes without losing a wake during a work pass.
/// The scheduler also ticks on timeout, including after a restart.
pub fn wait_scheduler(limit: Duration) -> bool {
    WAKE.wait(limit.min(Duration::from_secs(30)))
}

#[derive(Clone)]
struct Writer {
    store: PathBuf,
    epoch: String,
    generation: i64,
}
impl Writer {
    fn enabled(&self, generation: Option<&str>) -> Result<()> {
        ensure!(
            generation == Some("rust")
                && self.store.is_absolute()
                && !self.epoch.is_empty()
                && self.generation > 0,
            "invalid webhook owner"
        );
        Ok(())
    }

    fn ready(&self) -> Result<()> {
        self.enabled(env::var("DAEDALUS_DEPLOY_GENERATION").ok().as_deref())?;
        Ledger::open_owned(&self.store, self.fence()).context("webhook owner not ready")?;
        Ok(())
    }

    fn deliver(&self, e: super::Envelope) -> Result<super::Answer> {
        self.enabled(env::var("DAEDALUS_DEPLOY_GENERATION").ok().as_deref())?;
        let result = owned::deliver(
            &self.store,
            self.fence(),
            &e,
            &mut crate::service::web::WebhookInputs::new(),
            &mut build_id,
            chrono::Utc::now().timestamp_millis(),
        );
        let id = &e.delivery.id;
        match &result {
            Ok(a) => {
                tracing::info!(delivery=id,event=%e.delivery.event,status=a.status,"deploy webhook")
            }
            Err(_) => tracing::error!(delivery=id,event=%e.delivery.event,"deploy webhook failed"),
        }
        result
    }

    fn fence(&self) -> Fence<'_> {
        Fence {
            family: FAMILY,
            executor: Executor::Rust,
            epoch: &self.epoch,
            generation: self.generation,
        }
    }
}

pub(in crate::service) fn build_id() -> String {
    use rand_core::{OsRng, RngCore};
    let mut bytes = [0; 16];
    OsRng.fill_bytes(&mut bytes);
    bytes[6] = (bytes[6] & 15) | 64;
    bytes[8] = (bytes[8] & 63) | 128;
    let v = format!("{:032x}", u128::from_be_bytes(bytes));
    format!(
        "{}-{}-{}-{}-{}",
        &v[..8],
        &v[8..12],
        &v[12..16],
        &v[16..20],
        &v[20..]
    )
}

fn bind(path: &Path, uid: u32) -> Result<UnixListener> {
    ensure!(path.is_absolute(), "absolute webhook path required");
    let dir = std::fs::symlink_metadata(path.parent().context("webhook directory")?)?;
    ensure!(
        dir.is_dir() && dir.uid() == uid && dir.mode() & 0o067 == 0,
        "unsafe webhook socket directory"
    );
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        ensure!(
            meta.file_type().is_socket() && meta.uid() == uid,
            "unsafe webhook socket"
        );
        match UnixStream::connect(path) {
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                std::fs::remove_file(path)?
            }
            _ => anyhow::bail!("webhook socket occupied"),
        }
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o666))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

pub(in crate::service) struct Server {
    stop: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Server {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub(in crate::service) fn start(ready: bool) -> Result<Option<Server>> {
    let Some(path) = env::var_os("DAEDALUS_WEBHOOK_SOCKET") else {
        return Ok(None);
    };
    ensure!(ready, "webhook needs a validated controller store");
    let uid = crate::os::own_uid().context("webhook socket owner")?;
    let peer: u32 = env::var("DAEDALUS_WEBHOOK_UID")?.parse()?;
    ensure!(
        peer != 0 && peer != uid,
        "dedicated webhook adapter required"
    );
    let writer = Writer {
        store: env::var_os("DAEDALUS_CONTROLLER_STORE")
            .context("controller store")?
            .into(),
        epoch: env::var("DAEDALUS_DEPLOY_EPOCH")?,
        generation: env::var("DAEDALUS_DEPLOY_WRITER_GENERATION")?.parse()?,
    };
    writer.ready()?;
    let listener = bind(Path::new(&path), uid)?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(4)
        .build()?;
    let (stop, mut done) = oneshot::channel();
    let thread = std::thread::Builder::new()
        .name("deploy-webhook".into())
        .spawn(move || {
            let result: Result<()> = rt.block_on(async move {
                let listener = tokio::net::UnixListener::from_std(listener)?;
                let probe=writer.clone();
                let delivery = move |e| writer.deliver(e);
                tokio::select! {_=&mut done=>Ok(()),r=serve(listener,peer,delivery,move||probe.ready())=>r}
            });
            if result.is_err() {
                tracing::error!("webhook listener stopped")
            }
        })?;
    Ok(Some(Server {
        stop: Some(stop),
        thread: Some(thread),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn require_explicit_rust_and_fixed_writer() {
        let mut w = Writer {
            store: "/fixture".into(),
            epoch: "fixture".into(),
            generation: 2,
        };
        for mode in [None, Some("1"), Some("paused"), Some("Rust"), Some("node")] {
            assert!(w.enabled(mode).is_err())
        }
        assert!(w.enabled(Some("rust")).is_ok());
        w.generation = 0;
        assert!(w.enabled(Some("rust")).is_err());
        w.generation = 2;
        w.epoch.clear();
        assert!(w.enabled(Some("rust")).is_err());
    }

    #[test]
    fn a_wake_before_wait_is_coalesced_and_consumed() {
        let signal = Signal::new();
        signal.set();
        signal.set();
        assert!(signal.wait(Duration::ZERO));
        assert!(!signal.wait(Duration::ZERO));
        assert!(daedalus_deploy::push::is_delivery_id(&build_id()));
    }
}
