//! A home that this computer keeps itself, without NixOS (card 10.5): what nix
//! does for a server's home, done by the service.
//!
//! It is the same controller over the same store, with the same first start
//! (first_start.rs). Everything is in `<data>/home`:
//!
//! | what         | whose                | in it                                   |
//! |--------------|----------------------|-----------------------------------------|
//! | `authority/` | root's, all may read | the record of who may let others in     |
//! | `witness/`   | root's alone         | its stamp, outside the store            |
//! | `private/`   | root's alone         | the store, the pages' socket            |
//! | `site/`      | root's alone         | what the home was told to be            |
//! | `pages/`     | root's, all may read | the pages this agent brought            |
//!
//! On a server the witness is on another disk than the store, so a copy of the
//! store brought back is noticed. Here there may be one disk: it notices a store
//! that was brought back alone, and not a whole disk.
//!
//! The pages listen nowhere: they are one more app of this computer's front
//! (node/front/), so they open for the person who installed Daedalus, in a
//! browser on this computer, and for a phone that was let in.
//!
//! What cannot be done now, on a full disk say, ends nothing. The service runs
//! on without its home, says why in this computer's window, and tries again.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{ensure, Context, Result};

use crate::core::config::{self, Config, UpdateMode};
use crate::core::home::{HomeDoor, HomeReport};
use crate::core::shared::Shared;
use crate::util::{write_atomic, Access, Shutdown};

pub mod apps;
pub mod models;
mod pages;

/// Who may load what in the pages. As the server's (nix controller.nix), but
/// for the origins only a server has.
const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
    img-src 'self' data: blob: https:; font-src 'self' data:; connect-src 'self'; \
    frame-src 'self'; frame-ancestors 'none'; form-action 'self'; base-uri 'self'; \
    object-src 'none'";
/// Where the other computers and the phones connect.
const LISTEN: &str = "0.0.0.0:7788";
const AGAIN: Duration = Duration::from_secs(10);

/// Whether this computer keeps a home that nix does not.
pub fn here(cfg: &Config) -> bool {
    cfg.keeps_settings() && cfg.updates != UpdateMode::Nix
}

fn dir() -> PathBuf {
    crate::core::paths::data_dir().join("home")
}

/// Where the pages answer: the front's way to them.
pub fn socket() -> PathBuf {
    dir().join("private/web.sock")
}

/// The name of the pages in a browser, without a port.
pub fn host() -> String {
    format!("{}.localhost", daedalus_names::HOME)
}

/// Whether this is a server whose site has no domain yet, as nix says
/// (controller.nix). Its pages have the name that every home without one has on
/// each of its computers and phones, beside the one behind its proxy.
pub fn no_domain() -> bool {
    std::env::var_os("DAEDALUS_NO_DOMAIN").is_some()
}

/// Tells the controller where its things are, as nix tells it on a server.
/// Called before the process has a second thread.
pub fn settle() {
    let at = dir();
    let said = |name: &str, value: &std::ffi::OsStr| {
        // A development run may name its own.
        if std::env::var_os(name).is_none() {
            std::env::set_var(name, value);
        }
    };
    for (name, path) in [
        ("DAEDALUS_CONTROLLER_STORE", "private/core.sqlite"),
        ("DAEDALUS_ENROLLMENT_AUTHORITY", "authority"),
        ("DAEDALUS_ENROLLMENT_WITNESS", "witness"),
        ("DAEDALUS_MCP_TOKEN_WITNESS", "witness/tokens"),
        ("DAEDALUS_CONTROLLER_SITE", "site"),
    ] {
        said(name, at.join(path).as_os_str());
    }
    said("DAEDALUS_WEB_SOCKET", socket().as_os_str());
    said("DAEDALUS_WEB_ASSETS", pages::at(&at).as_os_str());
    said("DAEDALUS_WEB_HOST", host().as_ref());
    said("DAEDALUS_WEB_SCHEME", "http".as_ref());
    said("DAEDALUS_WEB_CSP", CSP.as_ref());
}

/// Makes what is missing: the folders, the pages, and on the first start the
/// authority. Each time from where the last one got to.
pub fn prepare() -> Result<()> {
    ensure!(
        crate::os::own_uid() == Some(0),
        "a home is kept by the system's own service, and this agent runs without administrator \
         rights"
    );
    let at = dir();
    folder(&at, 0o755)?;
    for (name, mode) in [
        ("authority", 0o755),
        ("witness", 0o700),
        ("private", 0o700),
        ("site", 0o700),
        ("pages", 0o755),
    ] {
        folder(&at.join(name), mode)?;
    }
    pages::unpack(&at).context("the pages could not be written")?;
    super::first_start::here().context("the home could not be made")
}

#[cfg(unix)]
fn folder(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    match std::fs::DirBuilder::new().mode(mode).create(path) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
            return Err(e).with_context(|| path.display().to_string())
        }
        _ => {}
    }
    let m = path.symlink_metadata()?;
    ensure!(
        m.is_dir() && m.uid() == 0,
        "{} is not a folder of the system's",
        path.display()
    );
    if m.mode() & 0o7777 != mode {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    }
    Ok(())
}
#[cfg(not(unix))]
fn folder(_: &Path, _: u32) -> Result<()> {
    anyhow::bail!("a home is kept on a Mac or on Linux")
}

/// The home does not run and `why`: said in the window, and tried again until
/// it could, when the service starts over with it.
pub fn later(shared: &Arc<Shared>, stop: &Shutdown, why: &anyhow::Error) -> Result<()> {
    let say = |why: &anyhow::Error| {
        tracing::error!(error = format!("{why:#}"), "home");
        shared.home.stands(Some(sentence(why)));
    };
    say(why);
    let (shared, stop) = (Arc::clone(shared), stop.clone());
    std::thread::Builder::new()
        .name("home".into())
        .spawn(move || {
            while !stop.wait(AGAIN) {
                match prepare() {
                    Ok(()) => return stop.stop(),
                    Err(why) => shared.home.stands(Some(sentence(&why))),
                }
            }
        })
        .context("trying the home again")?;
    Ok(())
}

fn full(why: &anyhow::Error) -> bool {
    why.chain().any(|e| {
        e.downcast_ref::<std::io::Error>()
            .is_some_and(|e| e.kind() == std::io::ErrorKind::StorageFull)
            || e.to_string().contains("disk is full")
    })
}

/// Why, for a person.
fn sentence(why: &anyhow::Error) -> String {
    match full(why) {
        true => "The disk of this computer is full. Free some space: your home goes on by itself."
            .into(),
        false => format!("Your home does not start yet: {why:#}. It is tried again."),
    }
}

/// Why no home can start here, in a sentence.
fn stops(cfg: &Config) -> Option<&'static str> {
    if cfg.updates == UpdateMode::Nix {
        Some("NixOS makes this computer: your home is made with its configuration")
    } else if cfg.settings_key.is_some() {
        Some("this computer belongs to a home already: log out of it first")
    } else if !pages::brought() || cfg!(not(unix)) {
        Some("this agent cannot keep a home")
    } else {
        None
    }
}

/// "Start here", in the config.toml at `path`: this computer does every job of
/// a home. The service then starts over as one. Asked again, or by a second
/// window, it is the same home.
pub fn start(shared: &Shared, path: &Path) -> Result<()> {
    let cfg = config::load_at(path)?;
    if here(&cfg) {
        return Ok(());
    }
    if let Some(why) = stops(&cfg) {
        anyhow::bail!("{why}");
    }
    ensure!(
        !shared.link.linked() && shared.joins.view().is_none(),
        "this computer is joining a home: end that first"
    );
    config::keep_home_at(path, LISTEN).map_err(|e| match full(&e) {
        true => {
            anyhow::anyhow!("The disk of this computer is full. Free some space, then start again.")
        }
        false => e,
    })?;
    tracing::info!("home: started here");
    shared.stop.stop();
    Ok(())
}

/// What the window shows of it.
pub fn report(shared: &Shared, cfg: &Config) -> HomeReport {
    let on = here(cfg);
    // Read from the file, which may be ahead of this run (`start`).
    let runs = on && shared.controller.is_some();
    HomeReport {
        can: !on && stops(cfg).is_none(),
        on,
        problem: shared.home.problem(),
        address: runs.then(|| shared.front.report().home).flatten(),
        owned: runs
            && shared
                .home
                .owned(|| people().and_then(|p| p.owner_exists()).unwrap_or(false)),
    }
}

/// The page to open: the home, and before it has an owner the one where the
/// person at this computer becomes it, with a code that works once.
pub fn door(shared: &Shared) -> Result<HomeDoor> {
    if let Some(why) = shared.home.problem() {
        anyhow::bail!("{why}");
    }
    let address = shared.front.report().home;
    let address = address.context("your home is still starting; try again in a moment")?;
    Ok(HomeDoor {
        url: match people()?.mint_setup_code(now())? {
            // After the `#`: a browser sends that part to nobody.
            Some(code) => format!("{address}/access/setup#{code}"),
            None => address,
        },
    })
}

fn people() -> Result<daedalus_people::People> {
    let store =
        std::env::var_os("DAEDALUS_CONTROLLER_STORE").context("this computer keeps no home")?;
    super::authority::open_people(Path::new(&store))
}

/// Root's file, all may read, on the disk when this is over.
pub(super) fn put(path: &Path, bytes: &[u8]) -> Result<()> {
    write_atomic(path, bytes, Access::Mode(0o644)).with_context(|| path.display().to_string())
}

fn now() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |d| d.as_secs() as i64)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::core::{facts::Facts, role::Role, state::State};
    use crate::link::wire::Policy;

    fn shared() -> Shared {
        let stop = Shutdown::new();
        Shared::new(
            Role::plain(),
            Facts::default(),
            State::default(),
            Policy::default(),
            stop,
        )
    }

    #[test]
    fn a_computer_starts_one_home_and_never_beside_another() {
        // This build brings no pages of its own.
        std::env::set_var("DAEDALUS_WEB_ASSETS", "/nowhere");
        let path = std::env::temp_dir().join(format!("start-here-{}.toml", std::process::id()));
        let read = || std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, "# mine\ntelemetry = \"minimal\"\n").unwrap();
        let first = shared();
        start(&first, &path).unwrap();
        let made = read();
        assert!(first.stop.is_stopped() && made.contains("# mine") && made.contains(LISTEN));
        let cfg = config::load_at(&path).unwrap();
        assert!(here(&cfg) && report(&first, &cfg).on && !report(&first, &cfg).can);
        // A second window, or a second press.
        let second = shared();
        start(&second, &path).unwrap();
        assert!(!second.stop.is_stopped());
        assert_eq!(read(), made);

        let pin = crate::identity::fingerprint(&[7; 32]);
        for (theirs, why) in [
            (
                format!("settings_key = \"{pin}\"\n"),
                "belongs to a home already",
            ),
            ("updates = \"nix\"\n".into(), "NixOS makes this computer"),
        ] {
            std::fs::write(&path, &theirs).unwrap();
            let no = start(&shared(), &path).unwrap_err().to_string();
            assert!(no.contains(why), "{no}");
            assert_eq!(read(), theirs);
            assert!(!report(&shared(), &config::load_at(&path).unwrap()).can);
        }
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_full_disk_is_said_as_that() {
        let full = std::io::Error::from(std::io::ErrorKind::StorageFull);
        let why = anyhow::Error::from(full).context("the pages could not be written");
        assert!(sentence(&why).starts_with("The disk of this computer is full."));
        assert!(sentence(&anyhow::anyhow!("no key")).contains("no key"));
    }
}
