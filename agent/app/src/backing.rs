//! What runs behind the menu, on a thread of its own, because everything it
//! does can block and the menu never may: the session where this process is
//! the one in the user's desktop (macOS, Windows), or a look at it through
//! the service (Linux, a Controller). Claude's server and sessions are jobs of
//! the OS: they outlive this app, and the next one takes them over.
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use daedalus_agent::core::config::Config;
use daedalus_agent::ipc::local::{call, ApplyParams, LocalRequest, SetAnswer, SetParams};
use daedalus_agent::node::settings::Key;
use daedalus_agent::session::{Backing, Places, Poll, Session, Tick, Watcher};

/// What a click asks.
pub enum Ask {
    CheckUpdates,
    /// Install this release, which the menu showed as ready.
    Update(String),
    RestartClaude,
    UpdateClaude,
    /// A switch, and the value asked for.
    Set(Key, bool),
}

pub enum Told {
    /// A read, and whether the box wants Claude's server running.
    Polled(Box<Poll>, bool),
    /// An update replaced this executable: leave for the new one.
    Replaced,
}

const TICK: Duration = Duration::from_millis(250);

/// A stop of Claude's job waits up to five seconds.
const LEAVE_WAIT: Duration = Duration::from_secs(10);

pub struct Worker(Mutex<Option<(Sender<Ask>, JoinHandle<()>)>>);

impl Worker {
    pub fn start(cfg: &Config, tell: impl FnMut(Told) + Send + 'static) -> Result<Self> {
        let backing: Box<dyn Backing> = if owns_session(cfg) {
            Box::new(Session::new(Places::of_user(cfg))?)
        } else {
            Box::new(Watcher::new())
        };
        Self::over(backing, tell)
    }

    fn over(backing: Box<dyn Backing>, tell: impl FnMut(Told) + Send + 'static) -> Result<Self> {
        let (asks, asked) = channel();
        let thread = std::thread::Builder::new()
            .name("session".into())
            .spawn(move || run(backing, &asked, tell))
            .context("no thread for the session")?;
        Ok(Self(Mutex::new(Some((asks, thread)))))
    }

    pub fn ask(&self, a: Ask) {
        if let Some((asks, _)) = &*self.0.lock().unwrap_or_else(PoisonError::into_inner) {
            let _ = asks.send(a);
        }
    }

    /// End the thread, giving it a moment, so the session's lock is free
    /// before the next app needs it.
    pub fn leave(&self) {
        let held = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        let Some((asks, thread)) = held else { return };
        drop(asks);
        let until = Instant::now() + LEAVE_WAIT;
        while !thread.is_finished() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Whether this app runs the user's session; a Controller's belongs to its service.
pub fn owns_session(cfg: &Config) -> bool {
    daedalus_agent::os::TRAY_OWNS_SESSION && cfg.role().tray
}

fn run(mut backing: Box<dyn Backing>, asked: &Receiver<Ask>, mut tell: impl FnMut(Told)) {
    loop {
        match asked.recv_timeout(TICK) {
            Ok(a) => answer(backing.as_mut(), a),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        match backing.tick() {
            Tick::Idle => {}
            Tick::Polled(poll) => tell(Told::Polled(poll, backing.claude_wanted())),
            Tick::VersionChanged => {
                // The session's lock goes before the new app looks for it.
                drop(backing);
                return tell(Told::Replaced);
            }
        }
    }
}

fn answer(backing: &mut dyn Backing, a: Ask) {
    match a {
        Ask::CheckUpdates => backing.check_updates_now(),
        Ask::Update(version) => {
            let _ = call::<String>(&LocalRequest::UpdateApply(ApplyParams { version }));
            backing.poll_now();
        }
        Ask::RestartClaude => backing.restart_claude(),
        Ask::UpdateClaude => {
            let _ = call::<String>(&LocalRequest::ClaudeUpdate);
            backing.poll_now();
        }
        Ask::Set(key, value) => {
            let said = call::<SetAnswer>(&LocalRequest::SettingsSet(SetParams { key, value }));
            // santree ON is confirmed by an admin on a page of the box.
            if let Some(url) = said.ok().and_then(|a| a.confirm_url) {
                crate::os::open_web(&url);
            }
            backing.poll_now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_agent::claude::Report;

    /// Never the machine's own service: a test runs beside a live one.
    struct Slow(bool);
    impl Backing for Slow {
        fn claude_wanted(&self) -> bool {
            true
        }
        fn check_updates_now(&mut self) {
            std::thread::sleep(Duration::from_millis(300));
            self.0 = true;
        }
        fn restart_claude(&mut self) {}
        fn poll_now(&mut self) {}
        fn tick(&mut self) -> Tick {
            if self.0 {
                return Tick::VersionChanged;
            }
            Tick::Polled(Box::new(Poll {
                page: None,
                report: Report::default(),
            }))
        }
    }

    #[test]
    fn a_click_never_waits_and_an_update_ends_the_thread() {
        let (tell, told) = channel();
        let w = Worker::over(Box::new(Slow(false)), move |t| {
            let _ = tell.send(t);
        })
        .unwrap();
        let wait = Duration::from_secs(10);
        assert!(matches!(told.recv_timeout(wait), Ok(Told::Polled(p, true)) if p.page.is_none()));
        let t = Instant::now();
        w.ask(Ask::CheckUpdates);
        assert!(t.elapsed() < Duration::from_millis(50));
        while let Told::Polled(..) = told.recv_timeout(wait).unwrap() {}
        w.leave();
        w.ask(Ask::RestartClaude);
    }
}
