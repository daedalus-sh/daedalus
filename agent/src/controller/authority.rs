// Linux host authority. Caller holds the shared lock through each store
// transaction. No database lookup can supply or refresh this authority.
use anyhow::{ensure, Result};
use daedalus_core::identity::Identity;
use daedalus_store::ownership::{enrollment::FAMILY, Executor, Fence};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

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
        File::open("/dev/urandom")?.read_exact(&mut bytes)?;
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
impl Authority {
    pub fn load(root: &Path, identity: &Identity) -> Result<Self> {
        // O_NOFOLLOW and O_NONBLOCK on Linux. Check the protected parent
        // before traversing it. The parent itself lives under /var/lib.
        let parent = root
            .parent()
            .ok_or_else(|| anyhow::anyhow!("missing parent"))?
            .symlink_metadata()?;
        ensure!(
            parent.is_dir() && parent.uid() == 0 && parent.mode() & 0o7777 == 0o755,
            "untrusted parent"
        );
        let open = |p: &Path| {
            OpenOptions::new()
                .read(true)
                .custom_flags(0o400000 | 0o4000)
                .open(p)
        };
        let guard = open(root)?;
        let dir = guard.metadata()?;
        ensure!(
            dir.is_dir() && dir.uid() == 0 && dir.mode() & 0o7777 == 0o755,
            "untrusted directory"
        );
        guard.try_lock_shared()?;
        let input = open(&root.join("record"))?;
        let m = input.metadata()?;
        ensure!(
            m.is_file()
                && m.uid() == 0
                && m.mode() & 0o7777 == 0o644
                && m.nlink() == 1
                && m.len() <= 1024,
            "untrusted record"
        );
        let mut bytes = Vec::new();
        input.take(1025).read_to_end(&mut bytes)?;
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
                && valid(&r.nonce)
                && r.controller == identity.public_key_hex(),
            "authority mismatch"
        );
        Ok(Self {
            _guard: guard,
            site: r.site,
            epoch: format!("enrollment-v1-{}-{checksum}", r.generation),
            generation: r.generation,
        })
    }
    // The database's owner generation is distinct from recovery generation.
    pub fn fence(&self, executor: Executor, generation: i64) -> Fence<'_> {
        Fence {
            family: FAMILY,
            epoch: &self.epoch,
            executor,
            generation,
        }
    }
}

/// Keep a shared host record lock for the lifetime of browser admission.
/// Advancing recovery requires a stopped controller.
struct BrowserAuthority {
    host: Authority,
    witness: PathBuf,
    owner_generation: i64,
}

impl daedalus_people::EnrollmentAuthority for BrowserAuthority {
    fn fence(&self) -> Fence<'_> {
        self.host.fence(Executor::Rust, self.owner_generation)
    }

    fn witness(&self) -> &Path {
        &self.witness
    }
}

/// The host's binding: the record's directory, the witness's and the
/// store's ownership generation. None on a host whose enrollment is not
/// the controller's.
pub(super) fn binding() -> Result<Option<(PathBuf, PathBuf, i64)>> {
    use std::env::var_os;
    let settings = (
        var_os("DAEDALUS_ENROLLMENT_AUTHORITY"),
        var_os("DAEDALUS_ENROLLMENT_WITNESS"),
        var_os("DAEDALUS_ENROLLMENT_GENERATION"),
    );
    let (root, witness, generation) = match settings {
        (None, None, None) => return Ok(None),
        (Some(r), Some(w), Some(g)) => (PathBuf::from(r), PathBuf::from(w), g),
        _ => anyhow::bail!("incomplete enrollment authority"),
    };
    let owner_generation = generation
        .to_str()
        .and_then(|g| g.parse::<i64>().ok())
        .filter(|g| *g > 0)
        .ok_or_else(|| anyhow::anyhow!("invalid ownership generation"))?;
    ensure!(
        root.is_absolute() && witness.is_absolute(),
        "relative authority path"
    );
    Ok(Some((root, witness, owner_generation)))
}

/// The controller's own key.
pub(super) fn identity() -> Result<Identity> {
    crate::identity::load_at(&crate::core::paths::data_dir().join(crate::identity::FILE))
}

pub fn open_people(file: &Path) -> Result<daedalus_people::People> {
    let Some((root, witness, owner_generation)) = binding()? else {
        return daedalus_people::People::open(file);
    };
    let host = Authority::load(&root, &identity()?)?;
    guarded(file, host, witness, owner_generation)
}
pub(super) fn guarded(
    file: &Path,
    host: Authority,
    witness: PathBuf,
    owner_generation: i64,
) -> Result<daedalus_people::People> {
    daedalus_people::People::open_guarded(
        file,
        Box::new(BrowserAuthority {
            host,
            witness,
            owner_generation,
        }),
    )
}
