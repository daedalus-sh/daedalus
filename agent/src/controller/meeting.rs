//! The code this home shows, and the talk with whoever comes by it.
//!
//! One at a time, for the whole home: every owner's page, `daedalus-agent
//! code` and the app of any computer of the home show the same one, to type
//! and as a QR code. Those are two rooms at the meeting server, since a room
//! has one secret; the first computer that knows either is the one that is
//! met, and the other room closes. A wrong guess ends both.
//!
//! Showing a code gives nobody anything. What comes of a meeting is an
//! owner's to say, in the browser with their password (`answer`): the caller
//! brings what a yes does (`Yes`), so nothing here knows of grants.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, ensure, Context, Result};
use daedalus_core::meeting::{
    address::{Address, Reach},
    code::Code,
    pass::{For, Pass},
    room,
    talk::{Answer, Card, Me, SaidNo, System, Whose},
    LIFE,
};
use zeroize::Zeroizing;

use super::rotation::Keys;
use crate::meeting::{number, Server, Shown};
use crate::util::LockExt;

/// A code with less left than this is replaced when somebody asks for one.
const FRESH: Duration = Duration::from_secs(120);
/// How long an answer of the server's health is believed.
const HEALTH: Duration = Duration::from_secs(60);
/// The two rooms are made within this, or the page hears why not.
const OPENING: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The code is shown and nobody came.
    Open,
    /// Somebody came: whose is it?
    Met,
    /// Answered here, not yet there.
    Waiting,
    Joined,
    /// Yes here, and no word from there: in at its first line.
    Expected,
    /// Over, and `why`.
    Ended,
}
impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Met => "met",
            Self::Waiting => "waiting",
            Self::Joined => "joined",
            Self::Expected => "expected",
            Self::Ended => "ended",
        }
    }
}

/// How a yes came out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// Both said the same.
    Same,
    /// The other said no, or something else.
    No,
    /// Its answer was lost, or withheld.
    Nothing,
}

type Before = dyn FnOnce(&Card, Zeroizing<[u8; 32]>) -> Result<()> + Send;
type After = dyn FnOnce(&Card, Heard) -> Result<()> + Send;
/// What an owner's yes does. `before` runs before the other computer can hear
/// it, so that it is ready for one that comes at once; the 32 bytes are known
/// to the two alone (`Met::secret`).
pub struct Yes {
    pub before: Box<Before>,
    pub after: Box<After>,
}

struct Now {
    id: String,
    stage: Stage,
    code: Option<String>,
    link: Option<String>,
    opened: Instant,
    until: i64,
    them: Option<Card>,
    why: Option<String>,
    /// The typed code's room and the QR code's.
    stops: [Arc<AtomicBool>; 2],
    owner: Option<SyncSender<Option<Yes>>>,
}
impl Now {
    fn stop(&self) {
        for stop in &self.stops {
            stop.store(true, Ordering::Release);
        }
    }
}

/// What a page shows.
#[derive(Clone, Debug)]
pub struct View {
    pub id: String,
    pub stage: Stage,
    pub code: Option<String>,
    pub link: Option<String>,
    pub until: i64,
    pub them: Option<Card>,
    pub why: Option<String>,
}

/// The home, as a newcomer must know it.
pub struct Home {
    pub keys: Arc<Keys>,
    pub who: Arc<super::who::Home>,
    pub name: String,
    /// Its pages: `https://host`, or `http://<name>.localhost` on every
    /// computer of a home without a domain.
    pub origin: String,
    /// Where computers call it now: `host:port`, one for each of its networks.
    pub at: Box<dyn Fn() -> Vec<String> + Send + Sync>,
    /// The address note's number (meeting/number.rs).
    pub number: PathBuf,
}

pub struct Meetings {
    home: Home,
    server: Server,
    now: Mutex<Option<Now>>,
    changed: Condvar,
    health: Mutex<Option<(Instant, bool)>>,
}

fn unix() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |t| t.as_secs() as i64)
}

impl Meetings {
    pub fn new(home: Home, server: Server) -> Self {
        // What the server's list of homes takes (nix/modules/meeting).
        tracing::info!(home = %home.keys.forward().public_key_hex(), server = %server.name, "meeting: this home's key");
        Self {
            home,
            server,
            now: Mutex::default(),
            changed: Condvar::new(),
            health: Mutex::default(),
        }
    }

    /// Whether the meeting server answers. While it does not, no page and no
    /// command offers a code.
    pub fn on(&self) -> bool {
        let mut health = self.health.lock_ok();
        if let Some((at, on)) = *health {
            if at.elapsed() < HEALTH {
                return on;
            }
        }
        let on = self.server.on();
        *health = Some((Instant::now(), on));
        on
    }

    pub fn view(&self) -> Option<View> {
        self.now.lock_ok().as_ref().map(|n| View {
            id: n.id.clone(),
            stage: n.stage,
            code: n.code.clone(),
            link: n.link.clone(),
            until: n.until,
            them: n.them.clone(),
            why: n.why.clone(),
        })
    }

    /// The code as another computer of the home shows it.
    pub fn shown(self: &Arc<Self>, show: bool) -> Shown {
        if !self.on() {
            return Shown::default();
        }
        let on = Shown {
            on: true,
            ..Shown::default()
        };
        if !show {
            return on;
        }
        match self.show() {
            Ok(v) if v.stage == Stage::Open => Shown {
                code: v.code,
                link: v.link,
                until: Some(v.until),
                ..on
            },
            Ok(v) => Shown {
                why: Some(v.why.unwrap_or_else(|| {
                    "another computer is joining now: answer it in Daedalus first".into()
                })),
                ..on
            },
            Err(e) => Shown {
                why: Some(e.to_string()),
                ..on
            },
        }
    }

    /// The code there is, or a new one; whoever is being met stays.
    pub fn show(self: &Arc<Self>) -> Result<View> {
        let mut now = self.now.lock_ok();
        let kept = now.as_ref().is_some_and(|n| match n.stage {
            Stage::Open => n.opened.elapsed() + FRESH < LIFE,
            Stage::Met | Stage::Waiting => true,
            Stage::Joined | Stage::Expected | Stage::Ended => false,
        });
        if !kept {
            if let Some(old) = now.take() {
                old.stop();
            }
            let new = Now {
                id: daedalus_core::meeting::code::letters(16),
                stage: Stage::Open,
                code: None,
                link: None,
                opened: Instant::now(),
                until: unix() + LIFE.as_secs() as i64,
                them: None,
                why: None,
                stops: Default::default(),
                owner: None,
            };
            for linked in [false, true] {
                let (this, id) = (self.clone(), new.id.clone());
                let stop = new.stops[usize::from(linked)].clone();
                std::thread::Builder::new()
                    .name("meeting".into())
                    .spawn(move || {
                        if let Err(e) = this.meet(&id, linked, &stop) {
                            this.ended(&id, &stop, &e);
                        }
                    })?;
            }
            *now = Some(new);
        }
        let opening = |n: &mut Option<Now>| {
            let half = |n: &Now| n.code.is_none() || n.link.is_none();
            n.as_ref()
                .is_some_and(|n| n.stage == Stage::Open && half(n))
        };
        let (now, late) = self
            .changed
            .wait_timeout_while(now, OPENING, opening)
            .map_err(|_| anyhow::anyhow!("a code could not be made"))?;
        drop(now);
        ensure!(!late.timed_out(), "the meeting server does not answer");
        self.view().context("a code could not be made")
    }

    /// Edit the meeting `id`, if it is still the one.
    fn edit<T>(&self, id: &str, edit: impl FnOnce(&mut Now) -> T) -> Option<T> {
        let mut now = self.now.lock_ok();
        let done = now.as_mut().filter(|n| n.id == id).map(edit);
        self.changed.notify_all();
        done
    }

    /// One room failed. Told to stop, that is no news.
    fn ended(&self, id: &str, stop: &AtomicBool, why: &anyhow::Error) {
        if stop.load(Ordering::Acquire) {
            return;
        }
        tracing::info!(error = %format!("{why:#}"), "meeting: over");
        self.edit(id, |n| {
            n.stop();
            n.stage = Stage::Ended;
            n.why = Some(why.to_string());
        });
    }

    fn note(&self) -> Result<String> {
        let reach = Reach {
            kind: "home/1".into(),
            address: self.home.origin.clone(),
            relays: vec![],
            direct: (self.home.at)(),
        };
        Address::sign(
            &self.home.keys.forward(),
            number::next(&self.home.number)?,
            reach,
        )
    }

    fn meet(&self, id: &str, linked: bool, stop: &Arc<AtomicBool>) -> Result<()> {
        let ours = self.home.keys.forward();
        let me = Me {
            id: &ours,
            name: &self.home.name,
            system: System::HERE,
            address: Some(self.note()?),
        };
        // The server knows the home by its key: which one it has now.
        if let Some(words) = self.home.who.words() {
            if let Err(e) = self.server.say_who(&words) {
                tracing::info!(error = format!("{e:#}"), "meeting: the home's words");
            }
        }
        let pass = Pass::sign(&ours, &self.server.name, For::Room, unix())?;
        let make = if linked { Code::linked } else { Code::typed };
        let meeting = room::invite(self.server.post(stop.clone()), pass, me, make, |code| {
            let text = code.show(&self.server.name).to_string();
            self.edit(id, |n| {
                let into = if linked { &mut n.link } else { &mut n.code };
                *into = Some(text);
            });
        })?;
        let card = meeting.met.card.clone();
        let (tx, owner) = sync_channel(1);
        let first = self.edit(id, |n| {
            let first = n.stage == Stage::Open;
            if first {
                n.stops[usize::from(!linked)].store(true, Ordering::Release);
                n.stage = Stage::Met;
                n.them = Some(card.clone());
                n.owner = Some(tx);
            }
            first
        });
        // The one that came by the other code was first: this one hears that
        // we left.
        ensure!(first == Some(true), "stopped");
        let answer = |whose| Answer { whose, pass: None };
        let Some(yes) = owner
            .recv_timeout(meeting.met.left())
            .map_err(|_| anyhow::anyhow!("nobody answered here in time"))?
        else {
            // Say it, and wait for nothing.
            stop.store(true, Ordering::Release);
            let _ = meeting.answer(answer(Whose::Nobodys));
            return Ok(());
        };
        (yes.before)(&card, meeting.met.secret())?;
        let heard = match meeting.answer(answer(Whose::Mine)) {
            Ok(_) => Heard::Same,
            Err(e) if e.is::<SaidNo>() => Heard::No,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "meeting: the last answer was lost; the line decides");
                Heard::Nothing
            }
        };
        (yes.after)(&card, heard)?;
        ensure!(
            heard != Heard::No,
            "somebody at the other one said it is not yours"
        );
        self.edit(id, |n| {
            n.stage = match heard {
                Heard::Nothing => Stage::Expected,
                _ => Stage::Joined,
            };
        });
        Ok(())
    }

    /// An owner's answer about the one the page showed: its key, and what a
    /// yes does. None: it is not theirs.
    pub fn answer(&self, id: &str, key: &[u8; 32], yes: Option<Yes>) -> Result<()> {
        let sent = self.edit(id, |n| {
            let shown = n.them.as_ref().is_some_and(|c| c.key.0 == *key);
            ensure!(
                n.stage == Stage::Met && shown,
                "nobody waits for this answer"
            );
            let owner = n.owner.take().context("answered already")?;
            if yes.is_some() {
                n.stage = Stage::Waiting;
            } else {
                n.stage = Stage::Ended;
                n.why = Some("you said it is not yours".into());
            }
            owner.try_send(yes).ok().context("it is over")
        });
        match sent {
            Some(sent) => sent,
            None => bail!("nobody waits for this answer"),
        }
    }

    /// Take the code away, or whoever came by it.
    pub fn end(&self) {
        let old = self.now.lock_ok().take();
        if let Some(old) = old {
            old.stop();
        }
        self.changed.notify_all();
    }
}
