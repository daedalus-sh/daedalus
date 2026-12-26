//! `daedalus-agent access first-start <step>`: a new site makes its own
//! enrollment authority the first time its controller starts. Run by the
//! controller unit's `ExecStartPre` (nix/stacks/daedalus/enrollment.nix,
//! host/first-start.sh): root installs files, every step here runs as the
//! operator, whose the store and the witness are.
//!
//! - `check`: one word on stdout. `ready`: the record, the witness and the
//!   store are there and agree. `begin`: nothing of them exists, anywhere.
//!   `resume`: root's marker stands, so a first start was cut off. Anything
//!   else is an error, and nothing is made.
//! - `record`: a new host record on stdout, for root to install. Makes the
//!   controller's own key when it has none.
//! - `found`: the store's first rows and the witness, in one transaction
//!   (daedalus-store, witness/found.rs). Repeatable.
//!
//! A computer that keeps its home without nix does them in its service
//! ([`here`], home.rs).
//!
//! **Why the marker is safe.** `ready` minus one part is what a restored
//! database or a replaced disk looks like, and completing it would bring back
//! rights that were withdrawn. A first start cut off half way looks the same,
//! so root records it from outside: the marker is made only on `begin`, when
//! there is nothing to bring back, and is gone (synced) before the controller
//! runs for the first time. While it stands no one was ever let in. Only root
//! can write its directory. A store or a witness that comes from elsewhere
//! while it stands is still refused by `found`.
use super::authority::{self, Authority};
use anyhow::{bail, ensure, Context, Result};
use daedalus_store::{
    ownership::{enrollment::FAMILY, mcp::witness as revoked, witness::found::witness_present},
    Store,
};
use std::{
    env,
    fs::Metadata,
    io::ErrorKind,
    path::{Path, PathBuf},
};

const REPAIR: &str = "stop the controller and run: sudo daedalus-access-repair";

/// Where everything is, as nix names it.
struct Site {
    store: PathBuf,
    identity: PathBuf,
    authority: PathBuf,
    witness: PathBuf,
    mcp_witness: PathBuf,
}

#[derive(Debug, PartialEq, Eq)]
enum State {
    Ready,
    Begin,
    Resume,
}

pub fn run(step: &str) -> Result<()> {
    let site = Site::configured()?;
    match step {
        "check" => println!(
            "{}",
            match site.state()? {
                State::Ready => "ready",
                State::Begin => "begin",
                State::Resume => "resume",
            }
        ),
        "record" => print!("{}", site.record()?),
        "found" => site.found()?,
        _ => bail!("usage: daedalus-agent access first-start check|record|found"),
    }
    Ok(())
}

/// The same steps by a service that is root itself (home.rs), in the same
/// order: the marker, the record, the store and the witness, the marker gone.
/// Each is on the disk before the next, so one that was cut off is finished.
pub(super) fn here() -> Result<()> {
    finish(&Site::configured()?)
}
fn finish(site: &Site) -> Result<()> {
    let marker = site.marker();
    match site.state()? {
        State::Ready => return Ok(()),
        State::Begin => {
            tracing::info!("home: making it");
            super::home::put(&marker, b"")?;
        }
        State::Resume => tracing::info!("home: finishing the first start that was cut off"),
    }
    let record = site.authority.join("record");
    if present(&record)?.is_none() {
        super::home::put(&record, site.record()?.as_bytes())?;
    }
    site.found()?;
    std::fs::remove_file(&marker)?;
    let parent = marker.parent().context("the marker is nowhere")?;
    std::fs::File::open(parent)?.sync_all()?;
    Ok(())
}

fn present(path: &Path) -> Result<Option<Metadata>> {
    match path.symlink_metadata() {
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| path.display().to_string()),
    }
}

impl Site {
    fn configured() -> Result<Self> {
        let path = |name: &str| {
            env::var_os(name)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .with_context(|| format!("{name} names no path"))
        };
        let (authority, witness) =
            authority::binding()?.context("this host names no enrollment authority")?;
        Ok(Self {
            store: path("DAEDALUS_CONTROLLER_STORE")?,
            identity: crate::core::paths::data_dir().join(crate::identity::FILE),
            authority,
            witness,
            mcp_witness: path("DAEDALUS_MCP_TOKEN_WITNESS")?,
        })
    }

    /// Root's note that a first start is under way.
    fn marker(&self) -> PathBuf {
        self.authority.with_file_name("first-start")
    }

    fn state(&self) -> Result<State> {
        if present(&self.marker())?.is_some() {
            ensure!(
                crate::os::neighbours::is_file_of(&self.marker(), 0)?,
                "the first-start marker is not root's"
            );
            return Ok(State::Resume);
        }
        let store = match present(&self.store)? {
            Some(_) => {
                // The first to open it after an upgrade: a store of the last
                // schema is migrated here, or refused as it is.
                Store::upgrade(&self.store).context("the database")?;
                Some(Store::enrollment_reader(&self.store).context("the database")?)
            }
            None => None,
        };
        let parts = [
            (
                "the host's record",
                present(&self.authority.join("record"))?.is_some(),
            ),
            ("the witness", witness_present(&self.witness)?),
            (
                "the database's enrollment",
                match &store {
                    Some(s) => s.has_family(FAMILY)?,
                    None => false,
                },
            ),
        ];
        let named = |there: bool| {
            parts
                .iter()
                .filter(|p| p.1 == there)
                .map(|p| p.0)
                .collect::<Vec<_>>()
                .join(" and ")
        };
        if parts.iter().all(|p| p.1) {
            self.agree().with_context(|| {
                format!("the host's record, the witness and the database disagree: {REPAIR}")
            })?;
            return Ok(State::Ready);
        }
        ensure!(
            parts.iter().all(|p| !p.1),
            "enrollment is incomplete: {} missing, {} present. A restored database or a \
             replaced disk looks like this, so nothing was made. Restore the database if it \
             is the one missing; then {REPAIR}",
            named(false),
            named(true)
        );
        // Nothing of enrollment, but a past all the same: people it would let
        // in again, or tokens revoked by a store that is gone.
        if let Some(s) = &store {
            ensure!(
                s.is_untouched()?,
                "the database was in use before enrollment existed, so nothing was made: \
                 restore a newer one, or move it away to start a new site"
            );
        }
        ensure!(
            present(&self.mcp_witness)?.is_none(),
            "{} is left from a database that is gone, so nothing was made: restore that \
             database, or move the file away to start a new site",
            self.mcp_witness.display()
        );
        Ok(State::Begin)
    }

    /// The three parts, read as the controller reads them.
    fn agree(&self) -> Result<()> {
        let identity = crate::identity::load_at(&self.identity)?;
        let host = Authority::load(&self.authority, &identity)?;
        Store::enrollment_reader(&self.store)?.with_current_sessions(
            &self.witness,
            host.epoch(),
            |_| Ok(()),
        )
    }

    fn record(&self) -> Result<String> {
        ensure!(
            self.state()? == State::Resume,
            "a new record belongs to a first start only"
        );
        authority::new_record(
            &crate::identity::load_or_create_at(&self.identity)?,
            1,
            None,
        )
    }

    fn found(&self) -> Result<()> {
        ensure!(
            self.state()? == State::Resume,
            "the first rows belong to a first start only"
        );
        let identity = crate::identity::load_at(&self.identity)?;
        let host = Authority::load(&self.authority, &identity).context("the host's record")?;
        Store::open(&self.store)?
            .found_site(&self.witness, host.epoch(), || {
                revoked::seal(&self.mcp_witness, None).map(drop)
            })
            .with_context(|| format!("the first start cannot be finished: {REPAIR}"))
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
