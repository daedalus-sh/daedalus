//! The number inside a computer's address note
//! (`daedalus_core::meeting::address`): whoever holds an older note takes a
//! newer one only when its number is higher, so it is kept on disk and only
//! rises. It is at least the time in seconds, so a computer that lost the
//! file, or got an old one back, is still believed.

use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

use crate::util::{write_atomic, Access, LockExt};

pub const FILE: &str = "address-number";

/// The next number, written down before anybody hears it.
pub fn next(file: &Path) -> Result<u64> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock_ok();
    let kept: u64 = match std::fs::read_to_string(file) {
        Ok(text) => text.trim().parse().unwrap_or(0),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
        Err(e) => return Err(e).context("reading the address number"),
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |t| t.as_secs());
    let next = now.max(kept.checked_add(1).context("no number is left")?);
    write_atomic(file, format!("{next}\n").as_bytes(), Access::Private)
        .context("keeping the address number")?;
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_only_rises() {
        let dir = std::env::temp_dir().join(format!("daedalus-number-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(FILE);
        let first = next(&file).unwrap();
        assert!(first > 1_700_000_000);
        // Faster than the clock, and by a clock set back.
        assert!(next(&file).unwrap() > first);
        let ahead = first + 1_000_000;
        std::fs::write(&file, ahead.to_string()).unwrap();
        assert_eq!(next(&file).unwrap(), ahead + 1);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            format!("{}\n", ahead + 1)
        );
        // Damaged: the time is above what was said before.
        std::fs::write(&file, "?").unwrap();
        assert!(next(&file).unwrap() >= first);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
