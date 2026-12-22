//! The first start of an empty store, repeated, cut off at each step, and
//! refused over anything that is not new.
use super::*;
use crate::people::Timing;
use std::{os::unix::fs::DirBuilderExt, path::PathBuf};

const F: Fence = Fence {
    family: enrollment::FAMILY,
    epoch: "one",
    executor: Executor::Rust,
    generation: 2,
};
const T: Timing = Timing {
    max: 28800,
    idle: 1800,
    touch: 60,
};

struct Site {
    dir: PathBuf,
    witness: PathBuf,
    file: PathBuf,
}
impl Drop for Site {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
fn new(name: &str) -> Site {
    let dir = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("found-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let b = Site {
        witness: dir.join("witness"),
        file: dir.join("core.sqlite"),
        dir,
    };
    for d in [&b.dir, &b.witness] {
        fs::DirBuilder::new().mode(0o700).create(d).unwrap();
    }
    b
}
fn found(b: &Site, f: Fence) -> Result<()> {
    Store::open(&b.file)?.found_site(&b.witness, f, "machines-1", "initial", || Ok(()))
}

#[test]
fn a_first_start_owns_every_family_and_a_second_changes_nothing() -> Result<()> {
    let b = new("fresh");
    assert!(!witness_present(&b.witness)?);
    assert!(Store::open(&b.file)?.is_untouched()?);
    found(&b, F)?;
    let stamp = fs::read(b.witness.join("current"))?;
    found(&b, F)?;
    assert_eq!(fs::read(b.witness.join("current"))?, stamp);
    assert!(witness_present(&b.witness)?);

    let mut s = Store::open(&b.file)?;
    assert!(!s.is_untouched()?);
    let m = s.machines_owner()?.unwrap();
    assert!(m.executor == Executor::Rust && !m.paused && s.machines()?.is_empty());
    assert_eq!(s.mcp_authority("initial")?, mcp::Authority::Rust(1));
    // The registry's triggers are in place: revoking a machine ends its link.
    let triggers: i64 = s.0.query_row(
        "SELECT count(*) FROM sqlite_schema WHERE type='trigger' AND name LIKE 'withdraw%'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(triggers, 4);
    // Nobody is in, and the first owner's code works.
    s.witnessed_enrollment(&b.witness, F, |s| {
        assert!(!s.people_owner_exists()?);
        assert!(s.setup_code_mint(&[2; 32], 1, 600)?);
        s.setup_first_owner(&[2; 32], "ana", "$argon2id$x", &[4; 32], 2, T)
            .map(drop)
    })?;
    // From here the start only confirms: it never empties the store.
    found(&b, F)?;
    assert!(Store::open(&b.file)?.people_owner_exists()?);
    Ok(())
}

#[test]
fn a_start_cut_off_at_any_step_is_finished() -> Result<()> {
    // Before the commit: `pending` on disk, the store untouched.
    let b = new("early");
    let cut = Store::open(&b.file)?.found_site(&b.witness, F, "machines-1", "initial", || {
        anyhow::bail!("power")
    });
    assert!(cut.is_err());
    assert!(b.witness.join("pending").exists() && !b.witness.join("current").exists());
    assert!(Store::open(&b.file)?.is_untouched()?);
    found(&b, F)?;
    assert!(!b.witness.join("pending").exists());
    // After the commit, before the rename.
    fs::rename(b.witness.join("current"), b.witness.join("pending"))?;
    let mut s = Store::open(&b.file)?;
    assert!(s.with_current_sessions(&b.witness, F, |_| Ok(())).is_err());
    drop(s);
    found(&b, F)?;
    // A `pending` cut short is no store's stamp.
    fs::rename(b.witness.join("current"), b.witness.join("pending"))?;
    fs::write(b.witness.join("pending"), [1; 7])?;
    assert!(found(&b, F).is_err());
    Ok(())
}

#[test]
fn a_store_or_a_witness_with_a_history_is_never_started_over() -> Result<()> {
    // The witness of a store that is gone.
    let b = new("lost-store");
    found(&b, F)?;
    for f in ["core.sqlite", "core.sqlite-wal", "core.sqlite-shm"] {
        let _ = fs::remove_file(b.dir.join(f));
    }
    assert!(found(&b, F).is_err());
    assert!(Store::open(&b.file)?.is_untouched()?);
    // A store whose witness is gone.
    let b = new("lost-witness");
    found(&b, F)?;
    fs::remove_file(b.witness.join("current"))?;
    assert!(found(&b, F).is_err());
    assert!(!witness_present(&b.witness)?);
    // Another host record.
    let b = new("other-record");
    found(&b, F)?;
    assert!(found(&b, Fence { epoch: "two", ..F }).is_err());
    // A store older than enrollment that knows people, or owns anything.
    let b = new("people");
    let mut s = Store::open(&b.file)?;
    s.people_enable()?;
    s.setup_code_mint(&[2; 32], 1, 600)?;
    assert!(s.is_untouched()?);
    s.setup_first_owner(&[2; 32], "ana", "$argon2id$x", &[4; 32], 2, T)?;
    drop(s);
    assert!(found(&b, F).is_err());
    let b = new("machines");
    Store::open(&b.file)?.begin_machines("machines-1")?;
    assert!(found(&b, F).is_err());
    assert!(!b.witness.join("current").exists());
    Ok(())
}

#[test]
fn machines_missing_from_an_enrolled_store_are_not_made_again() -> Result<()> {
    let b = new("no-machines");
    found(&b, F)?;
    let mut s = Store::open(&b.file)?;
    s.0.execute("DELETE FROM owners WHERE family='machines'", [])?;
    assert!(s.begin_machines("machines-1").is_err());
    Ok(())
}
