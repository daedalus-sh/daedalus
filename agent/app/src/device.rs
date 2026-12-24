//! This app as a device of the box: joining it as a phone does
//! (daedalus_core::joining), and the one file that remembers it. The token
//! and the tunnel's key never reach the page.
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use daedalus_agent::core::paths;
use daedalus_agent::net::Dialer;
use daedalus_agent::util::{write_atomic, Access, LockExt};
use daedalus_core::joining::{
    talk::{Next, Talk},
    Ticket,
};
use daedalus_core::wireguard::WireguardConfig;
use serde::{Deserialize, Serialize};
use tauri::Url;
use zeroize::Zeroizing;

use crate::door::{self, Way};
use crate::keep::Keeper;

#[derive(Serialize, Deserialize)]
struct Kept {
    app: Url,
    token: Zeroizing<String>,
    tunnel: Option<WireguardConfig>,
}

/// How a join stands, for the page.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase", tag = "step")]
pub enum Joining {
    Asking,
    /// The six digits the owner compares on the box.
    Waiting {
        digits: String,
    },
    Failed {
        why: String,
    },
}

#[derive(Default)]
struct State {
    way: Option<Way>,
    joining: Option<Joining>,
    /// Bumped by every start and cancel: an older join stops at its next look.
    turn: u64,
    /// Somebody pressed "Let this app in" then, with the tunnel or without.
    asked: Option<(Instant, bool)>,
}

/// How long the browser has to send its link back.
const ASKED: Duration = Duration::from_secs(600);

#[derive(Clone)]
pub struct Device {
    state: Arc<Mutex<State>>,
    pub kept: Arc<Keeper>,
}

fn path() -> PathBuf {
    paths::user_state_dir().join("device")
}

impl Device {
    /// The device this app was last let in as, if any.
    pub fn load() -> Self {
        let this = Self {
            state: Arc::default(),
            kept: Arc::new(Keeper::at(paths::user_state_dir().join("kept"))),
        };
        match read() {
            Ok(kept) => this.state.lock_ok().way = kept.map(way),
            Err(e) => tracing::warn!(error = %format!("{e:#}"), "this app has to join again"),
        }
        this
    }

    pub fn way(&self) -> Option<Way> {
        self.state.lock_ok().way.clone()
    }

    pub fn joining(&self) -> Option<Joining> {
        self.state.lock_ok().joining.clone()
    }

    /// Start joining the box `link` names.
    pub fn join(&self, link: &str, tunnel: bool) -> Result<(), String> {
        let name = daedalus_agent::core::facts::hostname();
        let (talk, app, first) =
            Talk::begin(link, &name, tunnel).map_err(|e| format!("Not joined: {e}."))?;
        let app = Url::parse(&app).map_err(|e| e.to_string())?;
        let turn = self.start(Some(Joining::Asking));
        let this = self.clone();
        std::thread::Builder::new()
            .name("join".into())
            .spawn(move || {
                let said = this.talk(turn, talk, &app, first);
                let mut s = this.state.lock_ok();
                if s.turn == turn {
                    s.joining = said.err().map(|e| Joining::Failed {
                        why: format!("{e:#}"),
                    });
                }
            })
            .map(drop)
            .map_err(|e| e.to_string())
    }

    /// "Let this app in": the box's page opens in the browser, and sends its
    /// link back here.
    pub fn expect(&self, tunnel: bool) {
        self.start(None);
        self.state.lock_ok().asked = Some((Instant::now(), tunnel));
    }

    /// A link the browser opened this app with. Any page can open one, so it
    /// counts once, soon after the press, and only from the box this computer
    /// belongs to.
    pub fn opened(&self, link: &str, home: Option<&str>) {
        let asked = self.state.lock_ok().asked.take();
        let said = match asked {
            Some((at, tunnel)) if at.elapsed() < ASKED && from_home(link, home) => {
                self.join(link, tunnel)
            }
            _ => Err("That link was not asked for here. Press Let this app in, and answer in the browser it opens.".into()),
        };
        if let Err(why) = said {
            self.start(Some(Joining::Failed { why }));
        }
    }

    pub fn cancel(&self) {
        self.start(None);
    }

    fn start(&self, joining: Option<Joining>) -> u64 {
        let mut s = self.state.lock_ok();
        s.turn += 1;
        s.joining = joining;
        s.turn
    }

    fn talk(
        &self,
        turn: u64,
        mut talk: Talk,
        app: &Url,
        mut send: daedalus_core::joining::talk::Send,
    ) -> Result<()> {
        loop {
            let answer =
                Zeroizing::new(door::post(app, send.path, &send.body).map_err(anyhow::Error::msg)?);
            if self.state.lock_ok().turn != turn {
                return Ok(());
            }
            let (next, rest) = talk.next(&answer)?;
            match next {
                Next::Send {
                    send: s,
                    digits,
                    wait,
                } => {
                    if let Some(digits) = digits {
                        self.state.lock_ok().joining = Some(Joining::Waiting { digits });
                    }
                    if wait {
                        std::thread::sleep(Duration::from_secs(2));
                    }
                    send = s;
                    talk = rest.context("the join ended early")?;
                }
                Next::Declined => anyhow::bail!("The box's owner said no."),
                Next::Done(joined) => {
                    let kept = Kept {
                        app: app.clone(),
                        token: joined.token,
                        tunnel: joined.tunnel.map(|(_, t)| t),
                    };
                    save(&kept)?;
                    // What another box or person said here is not this one's.
                    self.kept.drop_all();
                    self.state.lock_ok().way = Some(way(kept));
                    return Ok(());
                }
            }
        }
    }

    /// Forget the box: the file and what is in memory. The grant itself is
    /// revoked at the box, in Devices › Add and manage.
    pub fn forget(&self) -> Result<(), String> {
        self.cancel();
        self.state.lock_ok().way = None;
        self.kept.drop_all();
        match std::fs::remove_file(path()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("Not forgotten: {e}"))
            }
            _ => Ok(()),
        }
    }
}

fn from_home(link: &str, home: Option<&str>) -> bool {
    let origin = |u: &str| Url::parse(u).ok().map(|u| u.origin());
    match (Ticket::parse(link), home) {
        (Ok(ticket), Some(home)) => origin(&ticket.app) == origin(home),
        _ => false,
    }
}

fn read() -> Result<Option<Kept>> {
    let sealed = match std::fs::read(path()) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let plain = Zeroizing::new(daedalus_agent::os::unseal(&sealed)?);
    // Never the text: it holds the token.
    serde_json::from_slice(&plain).map_err(|_| anyhow::anyhow!("the device file does not read"))
}

fn save(kept: &Kept) -> Result<()> {
    let path = path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let plain = Zeroizing::new(serde_json::to_vec(kept)?);
    let sealed = daedalus_agent::os::seal(&plain)?;
    write_atomic(&path, &sealed, ACCESS).context("keeping this device's token")
}

/// The user's alone. On Windows `Private` is the service's (SYSTEM and
/// administrators), so there the user's own profile and DPAPI keep it.
pub const ACCESS: Access = if cfg!(windows) {
    Access::Inherit
} else {
    Access::Private
};

fn way(kept: Kept) -> Way {
    Way {
        origin: kept.app,
        token: kept.token,
        dialer: kept.tunnel.map_or(Dialer::Direct, dial),
    }
}

#[cfg(unix)]
fn dial(config: WireguardConfig) -> Dialer {
    match config
        .checked()
        .and_then(|s| daedalus_core::tunnel::Tunnel::start(s).map_err(|e| e.to_string()))
    {
        Ok(t) => Dialer::Tunnel(t),
        Err(e) => Dialer::Refused(format!("the tunnel did not start: {e}")),
    }
}
#[cfg(not(unix))]
fn dial(_: WireguardConfig) -> Dialer {
    Dialer::Refused("this OS has no tunnel of its own".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_core::identity::Identity;

    #[test]
    fn a_link_counts_only_after_the_press_and_from_home() {
        let link = |app: &str| {
            let box_ = Identity::generate();
            Ticket::new(app, &box_).unwrap().link().unwrap()
        };
        let home = Some("https://box.example.org");
        assert!(from_home(&link("https://box.example.org"), home));
        assert!(!from_home(&link("https://box.example.com"), home));
        assert!(!from_home(&link("https://box.example.org:8443"), home));
        assert!(!from_home(&link("https://box.example.org"), None));
        assert!(!from_home("daedalus://pair?p=e30", home));

        let device = Device {
            state: Arc::default(),
            kept: Arc::new(Keeper::at(std::env::temp_dir().join("daedalus-no-kept"))),
        };
        let refused = |d: &Device| matches!(d.joining(), Some(Joining::Failed { .. }));
        device.opened(&link("https://box.example.org"), home);
        assert!(refused(&device), "nobody pressed");
        device.expect(false);
        assert!(!refused(&device));
        device.opened(&link("https://evil.example.org"), home);
        assert!(refused(&device), "another box");
    }
}
