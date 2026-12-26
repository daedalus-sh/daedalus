//! The rooms. All of it is in memory and none of it is logged: a room is two
//! seats and the few messages said, gone when both leave or after ten
//! minutes. What a message says is not looked at.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{
    atomic::{AtomicU64, Ordering::Relaxed},
    Arc, Mutex, MutexGuard, PoisonError,
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use daedalus_core::meeting::{
    code,
    pass::{For, Pass},
    room::{self, Ask, No, Said},
    talk, LIFE,
};
use tokio::sync::Notify;

use crate::homes::Homes;

/// Rooms at once. With the two below, 64 MB of messages at the very most.
const ROOMS: usize = 1024;
/// Of those, for homes that are on no list, so that they never crowd out one that is.
const OF_OTHERS: usize = ROOMS / 2;
/// Messages one side may say; a talk has three.
const MESSAGES: usize = 4;
/// Rooms of one home at once, and how many it may open in ten minutes.
const OF_A_HOME: usize = 8;
const OPENED: u32 = 30;
/// How often one address may open, join, or name a room that is not there,
/// in ten minutes: a million room names are not walked through at this pace.
const TRIES: u32 = 30;
/// Requests of one seat that wait at once: one, and one that replaced it.
const WAITING: usize = 2;

struct Seat {
    token: String,
    said: Vec<String>,
    waiting: usize,
    left: bool,
}
struct Room {
    home: [u8; 32],
    born: Instant,
    /// The one who opened it, then the one who came.
    seats: Vec<Seat>,
    news: Arc<Notify>,
}

#[derive(PartialEq, Eq, Hash)]
enum Who {
    Address(IpAddr),
    Home([u8; 32]),
}
struct Count {
    since: Instant,
    n: u32,
}

#[derive(Default)]
struct State {
    rooms: HashMap<String, Room>,
    counts: HashMap<Who, Count>,
}
impl State {
    fn count(&mut self, who: Who, most: u32, now: Instant) -> Result<(), No> {
        let count = self.counts.entry(who).or_insert(Count { since: now, n: 0 });
        if now.duration_since(count.since) >= LIFE {
            *count = Count { since: now, n: 0 };
        }
        count.n = count.n.saturating_add(1);
        (count.n <= most).then_some(()).ok_or(No::TooMany)
    }

    /// The room and which seat is asking. A room or a token that is not
    /// there counts as a try, and the answer does not say which it was.
    fn seat(&mut self, ask: &Ask, from: IpAddr, now: Instant) -> Result<(&mut Room, usize), No> {
        let name = ask.room.as_deref().ok_or(No::Unreadable)?;
        let at = self.rooms.get(name).and_then(|r| {
            let live = now.duration_since(r.born) < LIFE;
            let at = r.seats.iter().position(|s| s.token == ask.seat && !s.left);
            at.filter(|_| live)
        });
        match at {
            Some(at) => Ok((self.rooms.get_mut(name).ok_or(No::NoRoom)?, at)),
            None => {
                self.count(Who::Address(from), TRIES, now)?;
                Err(No::NoRoom)
            }
        }
    }
}

pub struct Rooms {
    name: String,
    homes: Arc<Homes>,
    for_all: bool,
    state: Mutex<State>,
    opened: AtomicU64,
    met: AtomicU64,
    refused: AtomicU64,
}

/// An IPv6 home has a whole /64, so that is what is counted.
fn counted(from: IpAddr) -> IpAddr {
    match from.to_canonical() {
        IpAddr::V6(v6) => {
            let mut parts = v6.segments();
            parts[4..].fill(0);
            Ipv6Addr::from(parts).into()
        }
        v4 => v4,
    }
}

impl Rooms {
    pub fn new(name: String, homes: Arc<Homes>, for_all: bool) -> Self {
        Self {
            name,
            homes,
            for_all,
            state: Mutex::default(),
            opened: AtomicU64::new(0),
            met: AtomicU64::new(0),
            refused: AtomicU64::new(0),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub async fn answer(&self, path: &str, ask: Ask, from: IpAddr) -> Result<Said, No> {
        let from = counted(from);
        let done = if !(16..=64).contains(&ask.seat.len()) {
            Err(No::Unreadable)
        } else if path == room::HEAR {
            self.hear(&ask, from, room::WAIT).await
        } else {
            let now = Instant::now();
            match path {
                room::OPEN => self.open(ask, from, now),
                room::JOIN => self.join(ask, from, now),
                room::SAY => self.say(ask, from, now),
                _ => self.leave(&ask, from, now),
            }
        };
        if done.is_err() {
            self.refused.fetch_add(1, Relaxed);
        }
        done
    }

    fn open(&self, ask: Ask, from: IpAddr, now: Instant) -> Result<Said, No> {
        let mut state = self.state();
        state.count(Who::Address(from), TRIES, now)?;
        let unix = SystemTime::now().duration_since(UNIX_EPOCH);
        let unix = unix.map_or(0, |d| d.as_secs() as i64);
        let pass = Pass::open(ask.pass.as_deref().unwrap_or(""), &self.name, unix)
            .ok()
            .filter(|p| p.used_for == For::Room)
            .ok_or(No::NotServed)?;
        let home = pass.home.0;
        let listed = self.homes.serves(&home);
        if !listed && !self.for_all {
            return Err(No::NotServed);
        }
        // Asked twice, because the first answer was lost.
        let same = |r: &Room| r.home == home && r.seats[0].token == ask.seat;
        if let Some((name, _)) = state.rooms.iter().find(|(_, r)| same(r)) {
            let room = Some(name.clone());
            return Ok(Said { room, text: None });
        }
        state.count(Who::Home(home), OPENED, now)?;
        if state.rooms.values().filter(|r| r.home == home).count() >= OF_A_HOME {
            return Err(No::TooMany);
        }
        if state.rooms.len() >= if listed { ROOMS } else { OF_OTHERS } {
            return Err(No::Full);
        }
        // A thousand of a million are taken at the most.
        let name = loop {
            let name = code::letters(code::ROOM);
            if !state.rooms.contains_key(&name) {
                break name;
            }
        };
        let room = Room {
            home,
            born: now,
            seats: vec![Seat::new(ask.seat)],
            news: Arc::default(),
        };
        state.rooms.insert(name.clone(), room);
        self.opened.fetch_add(1, Relaxed);
        Ok(Said {
            room: Some(name),
            text: None,
        })
    }

    fn join(&self, ask: Ask, from: IpAddr, now: Instant) -> Result<Said, No> {
        let mut state = self.state();
        state.count(Who::Address(from), TRIES, now)?;
        let name = ask.room.as_deref().ok_or(No::Unreadable)?;
        let room = state.rooms.get_mut(name).ok_or(No::NoRoom)?;
        if now.duration_since(room.born) >= LIFE || room.seats[0].left {
            return Err(No::NoRoom);
        }
        match room.seats.get(1) {
            Some(seat) if seat.token == ask.seat && !seat.left => {}
            // One guess a code: whoever came first had it.
            Some(_) => return Err(No::Taken),
            None => {
                if room.seats[0].token == ask.seat {
                    return Err(No::Unreadable);
                }
                room.seats.push(Seat::new(ask.seat));
                room.news.notify_waiters();
                self.met.fetch_add(1, Relaxed);
            }
        }
        Ok(Said::default())
    }

    fn say(&self, ask: Ask, from: IpAddr, now: Instant) -> Result<Said, No> {
        let mut state = self.state();
        let (room, at) = state.seat(&ask, from, now)?;
        let (n, text) = ask.n.zip(ask.text).ok_or(No::Unreadable)?;
        let said = &mut room.seats[at].said;
        if text.len() > talk::MAX || n > said.len() || n >= MESSAGES {
            return Err(No::Unreadable);
        }
        match said.get(n) {
            Some(before) if *before == text => {}
            Some(_) => return Err(No::Unreadable),
            None => {
                said.push(text);
                room.news.notify_waiters();
            }
        }
        Ok(Said::default())
    }

    async fn hear(&self, ask: &Ask, from: IpAddr, wait: Duration) -> Result<Said, No> {
        let n = ask.n.filter(|n| *n < MESSAGES).ok_or(No::Unreadable)?;
        let until = tokio::time::Instant::now() + wait;
        let mut waits = None;
        loop {
            let news = {
                let mut state = self.state();
                let (room, at) = state.seat(ask, from, Instant::now())?;
                if let Some(other) = room.seats.get(1 - at) {
                    if let Some(text) = other.said.get(n) {
                        let text = Some(text.clone());
                        return Ok(Said { room: None, text });
                    }
                    if other.left {
                        return Err(No::Left);
                    }
                }
                if waits.is_none() {
                    if room.seats[at].waiting >= WAITING {
                        return Err(No::TooMany);
                    }
                    room.seats[at].waiting += 1;
                    waits = Some(Waits { rooms: self, ask });
                }
                room.news.clone().notified_owned()
            };
            // `notified_owned` counts from here, inside the lock's release:
            // `notify_waiters` wakes every one already made.
            if tokio::time::timeout_at(until, news).await.is_err() {
                return Ok(Said::default());
            }
        }
    }

    fn leave(&self, ask: &Ask, from: IpAddr, now: Instant) -> Result<Said, No> {
        let mut state = self.state();
        let (room, at) = state.seat(ask, from, now)?;
        room.seats[at].left = true;
        room.news.notify_waiters();
        // The other may still have the last message to hear.
        if room.seats.iter().all(|s| s.left) {
            let name = ask.room.as_deref().unwrap_or("");
            state.rooms.remove(name);
        }
        Ok(Said::default())
    }

    pub fn sweep(&self, now: Instant) {
        let mut state = self.state();
        state.rooms.retain(|_, r| {
            let live = now.duration_since(r.born) < LIFE;
            if !live {
                r.news.notify_waiters();
            }
            live
        });
        state
            .counts
            .retain(|_, c| now.duration_since(c.since) < LIFE);
    }

    pub fn figures(&self) -> String {
        let rooms = self.state().rooms.len();
        format!(
            "# TYPE meet_rooms gauge\nmeet_rooms {rooms}\n\
             # TYPE meet_rooms_opened_total counter\nmeet_rooms_opened_total {}\n\
             # TYPE meet_rooms_joined_total counter\nmeet_rooms_joined_total {}\n\
             # TYPE meet_refused_total counter\nmeet_refused_total {}\n",
            self.opened.load(Relaxed),
            self.met.load(Relaxed),
            self.refused.load(Relaxed),
        )
    }
}

impl Seat {
    fn new(token: String) -> Self {
        Self {
            token,
            said: vec![],
            waiting: 0,
            left: false,
        }
    }
}

/// One waiting request, counted until it ends, however it ends.
struct Waits<'a> {
    rooms: &'a Rooms,
    ask: &'a Ask,
}
impl Drop for Waits<'_> {
    fn drop(&mut self) {
        let mut state = self.rooms.state();
        let room = self.ask.room.as_deref().unwrap_or("");
        let seats = state.rooms.get_mut(room).map(|r| r.seats.iter_mut());
        for seat in seats.into_iter().flatten() {
            if seat.token == self.ask.seat {
                seat.waiting = seat.waiting.saturating_sub(1);
            }
        }
    }
}

#[cfg(test)]
#[path = "rooms/tests.rs"]
mod tests;
