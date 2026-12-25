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
    match PAGES.is_empty() {
        true => Ok(()),
        false => write(home, &at(home), PAGES),
    }
}

fn write(home: &Path, to: &Path, pages: &[u8]) -> Result<()> {
    if !to.is_dir() {
        let half = to.with_extension("new");
        clear(&half)?;
        let mut from = flate2::read::GzDecoder::new(pages);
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
        std::fs::rename(&half, to)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn pack(files: &[(&str, &str)]) -> Vec<u8> {
        let mut to = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        for (name, text) in files {
            for part in [name, text] {
                to.write_all(&(part.len() as u32).to_le_bytes()).unwrap();
                to.write_all(part.as_bytes()).unwrap();
            }
        }
        to.finish().unwrap()
    }

    #[test]
    fn the_pages_are_whole_or_not_there() {
        let home = std::env::temp_dir().join(format!("pages-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("pages")).unwrap();
        let to = home.join("pages/two");
        let files = [("index.html", "shell"), ("assets/a.js", "1")];
        let whole = pack(&files);
        // The other agent's, and one that was cut off while it was written.
        for old in ["one", "two.new"] {
            std::fs::create_dir_all(home.join("pages").join(old)).unwrap();
        }
        let mut raw = Vec::new();
        flate2::read::GzDecoder::new(&whole[..])
            .read_to_end(&mut raw)
            .unwrap();
        let mut cut = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        cut.write_all(&raw[..raw.len() - 1]).unwrap();
        assert!(write(&home, &to, &cut.finish().unwrap()).is_err());
        assert!(!to.exists());
        assert!(write(&home, &to, &pack(&[("../out", "x")])).is_err());
        assert!(!to.exists() && !home.join("out").exists());
        for _ in 0..2 {
            write(&home, &to, &whole).unwrap();
            for (name, text) in files {
                assert_eq!(std::fs::read_to_string(to.join(name)).unwrap(), text);
            }
            assert_eq!(std::fs::read_dir(home.join("pages")).unwrap().count(), 1);
        }
        std::fs::remove_dir_all(&home).unwrap();
    }
}
