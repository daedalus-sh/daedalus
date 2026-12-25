//! The home's pages, which the agent carries in itself (build.rs `pages`), so
//! an update brings both and a rollback takes both back. They are written out
//! where a page is served from, in a folder that names them.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{ensure, Context, Result};
use sha2::{Digest, Sha256};

/// `name length bytes` for each file, compressed. Empty in a build that was
/// given no pages.
static PAGES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pages.bin"));

/// Whether this agent has pages to show.
pub fn brought() -> bool {
    !PAGES.is_empty() || std::env::var_os("DAEDALUS_WEB_ASSETS").is_some()
}

fn revision() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| hex::encode(&Sha256::digest(PAGES)[..8]))
}

pub fn at(home: &Path) -> PathBuf {
    home.join("pages").join(revision())
}

/// Writes them out, all or nothing, and takes away those of another agent.
pub fn unpack(home: &Path) -> Result<()> {
    if PAGES.is_empty() {
        return Ok(());
    }
    let to = at(home);
    if !to.is_dir() {
        let half = to.with_extension("new");
        clear(&half)?;
        let mut from = flate2::read::GzDecoder::new(PAGES);
        while let Some(name) = part(&mut from)? {
            let bytes = part(&mut from)?.context("a page without its text")?;
            let name = String::from_utf8(name)?;
            ensure!(
                name.split('/')
                    .all(|p| !p.is_empty() && !p.starts_with('.')),
                "{name:?} is no page"
            );
            let file = half.join(&name);
            std::fs::create_dir_all(file.parent().context("no folder")?)?;
            super::put(&file, &bytes)?;
        }
        std::fs::rename(&half, &to)?;
    }
    for e in std::fs::read_dir(home.join("pages"))? {
        let path = e?.path();
        if path != to {
            clear(&path)?;
        }
    }
    Ok(())
}

fn clear(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The next length and that many bytes; None at the end.
fn part(from: &mut impl Read) -> Result<Option<Vec<u8>>> {
    let mut n = [0; 4];
    match from.read_exact(&mut n) {
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        done => done?,
    }
    let n = u64::from(u32::from_le_bytes(n));
    let mut bytes = Vec::new();
    from.take(n).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == n, "the pages are cut short");
    Ok(Some(bytes))
}
