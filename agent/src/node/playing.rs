//! What a game reader (league/, aoe/) is looking at now, for the machine's
//! own window: whether the game runs, its phase, and since when. The frames
//! themselves go to the box; this is the one line the window says about
//! them, beside the link's counts of what was sent (shared/traffic.rs).

use std::sync::Mutex;

use serde::Serialize;

use crate::core::state::now_rfc3339;
use crate::util::LockExt;

/// One reader's present.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Playing {
    /// The game (or its client) is running.
    pub running: bool,
    /// The reader's word for where it is: League's gameflow phase
    /// (`ChampSelect`, `InProgress`…), Age of Empires' `playing`, `ended`.
    pub phase: Option<String>,
    /// More about it: the recording being read.
    pub detail: Option<String>,
    /// Since when `running` and `phase` have been what they are.
    pub since: Option<String>,
    /// What went wrong last, while it stands.
    pub error: Option<String>,
}

/// The reader's present, written by its loop each tick.
#[derive(Default)]
pub struct PlayingCell(Mutex<Playing>);

impl PlayingCell {
    pub fn set(
        &self,
        running: bool,
        phase: Option<String>,
        detail: Option<String>,
        error: Option<String>,
    ) {
        let mut p = self.0.lock_ok();
        if p.running != running || p.phase != phase || p.since.is_none() {
            p.since = Some(now_rfc3339());
        }
        p.running = running;
        p.phase = phase;
        p.detail = detail;
        p.error = error;
    }

    pub fn get(&self) -> Playing {
        self.0.lock_ok().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn since_moves_only_when_the_game_or_its_phase_does() {
        let c = PlayingCell::default();
        c.set(true, Some("Lobby".into()), None, None);
        let first = c.get().since;
        c.set(true, Some("Lobby".into()), Some("x".into()), None);
        assert_eq!(c.get().since, first);
        assert_eq!(c.get().detail.as_deref(), Some("x"));
        std::thread::sleep(std::time::Duration::from_millis(1100));
        c.set(true, Some("InProgress".into()), None, None);
        assert_ne!(c.get().since, first);
    }
}
