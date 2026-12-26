//! The first start over real files: a new box, a second start, each part
//! missing, a restored store, and a cut at each step. Root's half
//! (host/first-start.sh) is played by `install`; the record and the marker
//! must be root's, so everything past `begin` needs the tests to run as root,
//! as CI's container does.
use super::*;
use std::fs;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// A box as nix leaves it before anything ever ran.
fn new(name: &str) -> (Dir, Site) {
    let dir = env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("first-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    for d in ["enrollment/authority", "store", "mcp"] {
        fs::create_dir_all(dir.join(d)).unwrap();
    }
    for d in ["", "enrollment", "enrollment/authority"] {
        mode(&dir.join(d), 0o755);
    }
    fs::DirBuilder::new()
        .mode(0o700)
        .create(dir.join("witness"))
        .unwrap();
    let site = Site {
        store: dir.join("store/core.sqlite"),
        identity: dir.join("data/identity.key"),
        authority: dir.join("enrollment/authority"),
        witness: dir.join("witness"),
        mcp_witness: dir.join("mcp/revoked"),
    };
    (Dir(dir), site)
}
fn root() -> bool {
    fs::metadata("/proc/self").unwrap().uid() == 0
}
fn install(s: &Site) -> Result<()> {
    let record = s.authority.join("record");
    fs::write(&record, s.record()?)?;
    mode(&record, 0o644);
    Ok(())
}
/// host/first-start.sh, up to and including step `until`.
fn start(s: &Site, until: usize) -> Result<()> {
    let state = s.state()?;
    if state == State::Ready {
        return Ok(());
    }
    if state == State::Begin && until >= 1 {
        fs::write(s.marker(), "")?;
    }
    if until >= 2 && !s.authority.join("record").exists() {
        install(s)?;
    }
    if until >= 3 {
        s.found()?;
    }
    if until >= 4 {
        fs::remove_file(s.marker())?;
    }
    Ok(())
}
fn refusal(s: &Site) -> String {
    format!("{:#}", s.state().unwrap_err())
}
fn copy(from: &Path, to: &Path) {
    // The writers are closed: SQLite has folded the log into the file.
    fs::copy(from, to).unwrap();
    for log in ["-wal", "-shm"] {
        let _ = fs::remove_file(format!("{}{log}", to.display()));
    }
}

#[test]
fn a_new_box_starts_once_and_then_only_checks() -> Result<()> {
    let (_d, s) = new("fresh");
    assert_eq!(s.state()?, State::Begin);
    // Looking makes nothing, and without root's marker nothing can be made.
    assert!(!s.store.exists() && !s.identity.exists());
    assert!(s.record().is_err() && s.found().is_err());
    assert!(!s.store.exists() && !s.identity.exists());
    if !root() {
        return Ok(());
    }
    start(&s, 4)?;
    assert_eq!(s.state()?, State::Ready);
    let (record, stamp) = (
        fs::read(s.authority.join("record"))?,
        fs::read(s.witness.join("current"))?,
    );
    start(&s, 4)?;
    assert_eq!(fs::read(s.authority.join("record"))?, record);
    assert_eq!(fs::read(s.witness.join("current"))?, stamp);
    assert!(revoked::read(&s.mcp_witness)?.is_empty());
    assert!(s.record().is_err() && s.found().is_err());
    // The first owner's ceremony works under the new authority.
    let id = crate::identity::load_at(&s.identity)?;
    let host = Authority::load(&s.authority, &id)?;
    let people = authority::guarded(&s.store, host, s.witness.clone())?;
    assert!(!people.owner_exists()?);
    let code = people.mint_setup_code(1)?.unwrap();
    assert!(people.setup(&code, "ana", "a long enough one", 2)?.is_ok());
    drop(people);
    assert_eq!(s.state()?, State::Ready);
    Ok(())
}

#[test]
fn a_first_start_cut_off_after_any_step_is_finished() -> Result<()> {
    if !root() {
        return Ok(());
    }
    for step in 1..=3 {
        let (_d, s) = new(&format!("cut-{step}"));
        start(&s, step)?;
        assert_eq!(s.state()?, State::Resume, "step {step}");
        start(&s, 4)?;
        assert_eq!(s.state()?, State::Ready, "step {step}");
    }
    Ok(())
}

/// A computer's own home takes the same steps in its service, and goes on from
/// wherever the last run was cut off.
#[test]
fn a_computer_s_own_home_goes_on_from_any_step() -> Result<()> {
    if !root() {
        return Ok(());
    }
    for step in 0..=4 {
        let (_d, s) = new(&format!("own-{step}"));
        start(&s, step)?;
        finish(&s)?;
        assert_eq!(s.state()?, State::Ready, "step {step}");
        assert!(!s.marker().exists());
        let record = fs::read(s.authority.join("record"))?;
        finish(&s)?;
        assert_eq!(fs::read(s.authority.join("record"))?, record);
    }
    // A store without its record is somebody's old one: no new home over it.
    let (_d, s) = new("own-old");
    finish(&s)?;
    fs::remove_file(s.authority.join("record"))?;
    assert!(finish(&s).is_err());
    assert!(!s.authority.join("record").exists());
    Ok(())
}

#[test]
fn a_missing_part_is_named_and_never_made() -> Result<()> {
    if !root() {
        return Ok(());
    }
    type Lose = fn(&Site);
    let cases: [(&str, Lose, &str, &str); 3] = [
        (
            "record",
            |s| fs::remove_file(s.authority.join("record")).unwrap(),
            "the host's record missing",
            "the witness and the database's enrollment present",
        ),
        (
            "witness",
            |s| fs::remove_file(s.witness.join("current")).unwrap(),
            "the witness missing",
            "the host's record and the database's enrollment present",
        ),
        (
            "store",
            |s| {
                for log in ["", "-wal", "-shm"] {
                    let _ = fs::remove_file(format!("{}{log}", s.store.display()));
                }
            },
            "the database's enrollment missing",
            "the host's record and the witness present",
        ),
    ];
    for (name, lose, missing, present) in cases {
        let (_d, s) = new(&format!("no-{name}"));
        start(&s, 4)?;
        lose(&s);
        let said = refusal(&s);
        assert!(said.contains(missing) && said.contains(present), "{said}");
        assert!(said.contains("daedalus-access-repair"), "{said}");
        assert!(start(&s, 4).is_err() && s.found().is_err());
        assert!(!s.marker().exists());
    }
    Ok(())
}

#[test]
fn a_restored_database_is_refused() -> Result<()> {
    if !root() {
        return Ok(());
    }
    // An older copy of the same store, on the same disk.
    let (_d, s) = new("older");
    start(&s, 4)?;
    let old = s.store.with_extension("old");
    copy(&s.store, &old);
    let id = crate::identity::load_at(&s.identity)?;
    let host = Authority::load(&s.authority, &id)?;
    let people = authority::guarded(&s.store, host, s.witness.clone())?;
    people.mint_setup_code(1)?;
    drop(people);
    copy(&old, &s.store);
    let said = refusal(&s);
    assert!(said.contains("disagree") && said.contains("daedalus-access-repair"));

    // A store with a past and no enrollment, on a new disk.
    let (_d, s) = new("before-enrollment");
    let mut db = Store::open(&s.store)?;
    db.begin_machines()?;
    drop(db);
    assert!(refusal(&s).contains("before enrollment existed"));
    // The same, put in place while a first start is under way.
    let (_d, s) = new("mid-start");
    start(&s, 2)?;
    copy(&old_store()?, &s.store);
    assert!(start(&s, 4).is_err());
    assert!(!s.witness.join("current").exists());

    // Revocations left behind by a store that is gone.
    let (_d, s) = new("revocations");
    revoked::seal(&s.mcp_witness, None)?;
    assert!(refusal(&s).contains("a database that is gone"));
    Ok(())
}
/// Some other site's store, enrolled.
fn old_store() -> Result<PathBuf> {
    let (d, s) = new("other-site");
    start(&s, 4)?;
    let kept = env::temp_dir().join(format!("first-kept-{}.sqlite", std::process::id()));
    copy(&s.store, &kept);
    drop(d);
    Ok(kept)
}

#[test]
fn a_marker_that_is_not_roots_file_is_refused() -> Result<()> {
    let (_d, s) = new("marker");
    std::os::unix::fs::symlink("/etc/hostname", s.marker())?;
    assert!(refusal(&s).contains("not root's"));
    Ok(())
}
