//! What the updater says and is asked (update/): a newer release, the one kept
//! ready for the box to apply, a restart
//! waiting for the service manager, a check asked for now, and a release
//! asked for on this machine.

use std::sync::Mutex;

use crate::util::{LockExt, Shutdown};

pub struct UpdateState {
    flags: Mutex<Flags>,
    /// Nudged by a check request, so the updater wakes at once.
    stop: Shutdown,
}

#[derive(Default)]
struct Flags {
    available: Option<String>,
    /// The newest release, verified and staged, waiting for the box to
    /// apply it (update/ `Kept`).
    ready: Option<String>,
    restart_pending: bool,
    /// Raised by the local socket's `update.check` or by the controller's
    /// command; the updater clears it when it looks.
    check_requested: bool,
    /// The release asked for on this machine (the local socket's
    /// `update.apply`); the updater takes it when it looks.
    asked_here: Option<semver::Version>,
}

impl UpdateState {
    pub fn new(stop: Shutdown) -> Self {
        Self {
            flags: Mutex::default(),
            stop,
        }
    }

    pub fn set_available(&self, v: Option<String>) {
        self.flags.lock_ok().available = v;
    }

    pub fn available(&self) -> Option<String> {
        self.flags.lock_ok().available.clone()
    }

    pub fn set_ready(&self, v: Option<String>) {
        self.flags.lock_ok().ready = v;
    }

    pub fn ready(&self) -> Option<String> {
        self.flags.lock_ok().ready.clone()
    }

    pub fn set_restart_pending(&self) {
        self.flags.lock_ok().restart_pending = true;
    }

    pub fn restart_pending(&self) -> bool {
        self.flags.lock_ok().restart_pending
    }

    pub fn request_check(&self) {
        self.flags.lock_ok().check_requested = true;
        self.stop.nudge();
    }

    pub fn request_apply(&self, v: semver::Version) {
        let mut f = self.flags.lock_ok();
        f.asked_here = Some(v);
        f.check_requested = true;
        drop(f);
        self.stop.nudge();
    }

    /// The release asked for on this machine since the last call; clears it.
    pub fn take_apply(&self) -> Option<semver::Version> {
        self.flags.lock_ok().asked_here.take()
    }

    /// Whether a check was asked for since the last call; clears it.
    pub fn take_check_request(&self) -> bool {
        std::mem::take(&mut self.flags.lock_ok().check_requested)
    }
}
