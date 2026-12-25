// The host's authority. Caller holds the shared lock through each store
// transaction. No database lookup can supply or refresh this authority.
use anyhow::{ensure, Result};
use daedalus_core::identity::Identity;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    path::{Path, PathBuf},
};

#[cfg_attr(not(target_os = "linux"), path = "authority/no_host.rs")]
mod host;

// Alphabetical fields match the writer's canonical encoding.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Record {
    controller: String,
    generation: i64,
    nonce: String,
    site: String,
    version: u8,
}
pub struct Authority {
    _guard: File,
    pub site: String,
    epoch: String,
    pub generation: i64,
    /// The record's: every grant names it, also after the home got a new key.
    pub controller: [u8; 32],
}
fn valid(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && s.bytes().any(|b| b != b'0')
}
/// The bytes of a new record for this controller, for root to install: its
/// fresh nonce makes an epoch no earlier store was bound to.
pub(super) fn new_record(
    identity: &Identity,
    generation: i64,
    site: Option<String>,
) -> Result<String> {
    let random = || -> Result<String> {
        let mut bytes = [0; 16];
        rand_core::RngCore::try_fill_bytes(&mut rand_core::OsRng, &mut bytes)?;
        Ok(hex::encode(bytes))
    };
    let body = serde_json::to_string(&Record {
        controller: identity.public_key_hex(),
        generation,
        nonce: random()?,
        site: site.map_or_else(random, Ok)?,
        version: 1,
    })?;
    Ok(format!("{body}\n{}\n", hex::encode(Sha256::digest(&body))))
}
/// Whether the record of the key `then` is this home's, whose key is `now`:
/// the same one, or the words of who belongs lead there (controller/who.rs).
fn ours(then: &[u8; 32], now: &[u8; 32]) -> bool {
    then == now || {
        let who = crate::who::load(&crate::core::paths::data_dir());
        who.is_ok_and(|who| who.is_some_and(|who| who.leads(then, now)))
    }
}
impl Authority {
    pub fn load(root: &Path, identity: &Identity) -> Result<Self> {
        let (guard, bytes) = host::open(root)?;
        let mut lines = bytes.split(|&b| b == b'\n');
        let body = lines.next().unwrap_or_default();
        let checksum = hex::encode(Sha256::digest(body));
        ensure!(
            lines.next() == Some(checksum.as_bytes())
                && lines.next() == Some(&[][..])
                && lines.next().is_none(),
            "corrupt record"
        );
        let r: Record = serde_json::from_slice(body)?;
        ensure!(
            serde_json::to_vec(&r)? == body
                && r.version == 1
                && r.generation > 0
                && valid(&r.site)
                && valid(&r.nonce),
            "authority mismatch"
        );
        let mut controller = [0; 32];
        hex::decode_to_slice(&r.controller, &mut controller)?;
        ensure!(
            ours(&controller, &identity.public_key().to_bytes()),
            "authority mismatch"
        );
        Ok(Self {
            _guard: guard,
            site: r.site,
            epoch: format!("enrollment-v1-{}-{checksum}", r.generation),
            generation: r.generation,
            controller,
        })
    }
    pub fn epoch(&self) -> &str {
        &self.epoch
    }
}

/// Keep a shared host record lock for the lifetime of browser admission.
/// Advancing recovery requires a stopped controller.
struct BrowserAuthority {
    host: Authority,
    witness: PathBuf,
}

impl daedalus_people::EnrollmentAuthority for BrowserAuthority {
    fn epoch(&self) -> &str {
        self.host.epoch()
    }

    fn witness(&self) -> &Path {
        &self.witness
    }
}

/// The host's binding: the record's directory and the witness's. None on a
/// host that names no enrollment authority.
pub(super) fn binding() -> Result<Option<(PathBuf, PathBuf)>> {
    let read = |name| std::env::var_os(name).map(PathBuf::from);
    match (
        read("DAEDALUS_ENROLLMENT_AUTHORITY"),
        read("DAEDALUS_ENROLLMENT_WITNESS"),
    ) {
        (None, None) => Ok(None),
        (Some(root), Some(witness)) => {
            ensure!(
                root.is_absolute() && witness.is_absolute(),
                "relative authority path"
            );
            Ok(Some((root, witness)))
        }
        _ => anyhow::bail!("incomplete enrollment authority"),
    }
}

/// The controller's own key.
pub(super) fn identity() -> Result<Identity> {
    crate::identity::load_at(&crate::core::paths::data_dir().join(crate::identity::FILE))
}

pub fn open_people(file: &Path) -> Result<daedalus_people::People> {
    let Some((root, witness)) = binding()? else {
        return daedalus_people::People::open(file);
    };
    let host = Authority::load(&root, &identity()?)?;
    guarded(file, host, witness)
}
pub(super) fn guarded(
    file: &Path,
    host: Authority,
    witness: PathBuf,
) -> Result<daedalus_people::People> {
    daedalus_people::People::open_guarded(file, Box::new(BrowserAuthority { host, witness }))
}
