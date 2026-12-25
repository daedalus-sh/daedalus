//! The server's rooms: what is asked and answered, and both sides' way
//! through a talk. How a request reaches the server is the host's (`Post`):
//! the agent and a phone each have an HTTPS client already.

use anyhow::{bail, ensure, Context, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::time::{Duration, Instant};

use super::{
    code::{self, Code},
    talk::{self, Answer, Joined, Me, Met},
    LIFE,
};

/// The version is in the path; a server of another answers 404.
pub const OPEN: &str = "/meet/v1/open";
pub const JOIN: &str = "/meet/v1/join";
pub const SAY: &str = "/meet/v1/say";
pub const HEAR: &str = "/meet/v1/hear";
pub const LEAVE: &str = "/meet/v1/leave";
/// The longest the server holds a `hear` before it answers "nothing yet".
/// Proxies cut a quiet request at 30 seconds and more.
pub const WAIT: Duration = Duration::from_secs(20);

/// Every request. `seat` is made by the computer, so that asking again after
/// a lost answer changes nothing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub seat: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass: Option<String>,
    /// Which message of its speaker, from 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// Every answer with status 200.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// Every other answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum No {
    /// Not a request this server reads.
    Unreadable,
    /// The home is not one this server serves, or its pass is not good.
    NotServed,
    /// This home or this address asked too much; later it may again.
    TooMany,
    /// The server has no room left.
    Full,
    /// No such room, or its ten minutes are over.
    NoRoom,
    /// Somebody already came by this code.
    Taken,
    /// The other computer left.
    Left,
}
impl No {
    pub fn status(self) -> u16 {
        match self {
            Self::Unreadable => 400,
            Self::NotServed => 403,
            Self::NoRoom => 404,
            Self::Taken => 409,
            Self::Left => 410,
            Self::TooMany => 429,
            Self::Full => 503,
        }
    }
}
impl std::error::Error for No {}
impl std::fmt::Display for No {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unreadable => "the meeting server needs an update, or this computer does",
            Self::NotServed => "the meeting server does not serve this home",
            Self::TooMany => "too many tries: wait a few minutes",
            Self::Full => "the meeting server is full: try again in a few minutes",
            Self::NoRoom => "no computer is waiting under this code",
            Self::Taken => "somebody already used this code: ask for a new one",
            Self::Left => "the other computer stopped: ask for a new code",
        })
    }
}
#[derive(Serialize, Deserialize)]
pub struct Refusal {
    pub no: No,
}

/// Sends `body` to `path` of the meeting server and gives the status and the
/// answer. It must wait at least `WAIT` and some seconds.
pub trait Post {
    fn post(&mut self, path: &str, body: Vec<u8>) -> Result<(u16, Vec<u8>)>;
}
impl<F: FnMut(&str, Vec<u8>) -> Result<(u16, Vec<u8>)>> Post for F {
    fn post(&mut self, path: &str, body: Vec<u8>) -> Result<(u16, Vec<u8>)> {
        self(path, body)
    }
}

/// One side of a room. Leaving it, by any way out, tells the other side.
pub struct Room<P: Post> {
    post: P,
    seat: String,
    room: String,
    said: usize,
    heard: usize,
    until: Instant,
}

impl<P: Post> Room<P> {
    fn new(post: P) -> Self {
        Self {
            post,
            // 130 bits: whoever holds it speaks for this side of the room.
            seat: code::letters(26),
            room: String::new(),
            said: 0,
            heard: 0,
            until: Instant::now() + LIFE,
        }
    }

    fn ask(&mut self, path: &str, ask: Ask) -> Result<Said> {
        let ask = Ask {
            seat: self.seat.clone(),
            room: (!self.room.is_empty()).then(|| self.room.clone()),
            ..ask
        };
        let body = serde_json::to_vec(&ask)?;
        // Once more after a lost request: `seat` and `n` make it harmless.
        let answer = self
            .post
            .post(path, body.clone())
            .or_else(|_| self.post.post(path, body));
        let (status, body) = answer.context("the meeting server does not answer")?;
        if status == 200 {
            return parse(&body);
        }
        match parse::<Refusal>(&body) {
            Ok(r) => bail!(r.no),
            Err(_) => bail!("the meeting server answered {status}"),
        }
    }

    pub fn open(post: P, pass: String) -> Result<Self> {
        let mut new = Self::new(post);
        let pass = Some(pass);
        let said = new.ask(
            OPEN,
            Ask {
                pass,
                ..Ask::default()
            },
        )?;
        new.room = said.room.context("the meeting server gave no room")?;
        ensure!(code::is_room(&new.room), "the meeting server gave no room");
        Ok(new)
    }

    pub fn join(post: P, room: &str) -> Result<Self> {
        let mut new = Self::new(post);
        new.room = room.into();
        new.ask(JOIN, Ask::default())?;
        Ok(new)
    }

    pub fn name(&self) -> &str {
        &self.room
    }

    pub fn say(&mut self, text: String) -> Result<()> {
        let ask = Ask {
            n: Some(self.said),
            text: Some(text),
            ..Ask::default()
        };
        self.ask(SAY, ask)?;
        self.said += 1;
        Ok(())
    }

    /// The other side's next message, however long it takes.
    pub fn hear(&mut self) -> Result<String> {
        while Instant::now() < self.until {
            let n = Some(self.heard);
            if let Some(text) = self
                .ask(
                    HEAR,
                    Ask {
                        n,
                        ..Ask::default()
                    },
                )?
                .text
            {
                self.heard += 1;
                return Ok(text);
            }
        }
        bail!("the code has expired")
    }
}

impl<P: Post> Drop for Room<P> {
    fn drop(&mut self) {
        if !self.room.is_empty() {
            let _ = self.ask(LEAVE, Ask::default());
        }
    }
}

fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
    serde_json::from_slice(body)
        .ok()
        .context("not a meeting server")
}

/// The two in a room, their cards exchanged.
pub struct Meeting<P: Post> {
    room: Room<P>,
    pub met: Met,
}

/// The inviting computer, up to the question. `make` is `Code::typed` or
/// `Code::linked`; `show` puts the code before the person.
pub fn invite<P: Post>(
    post: P,
    pass: String,
    me: Me,
    make: impl Fn(&str) -> Result<Code>,
    show: impl FnOnce(&Code),
) -> Result<Meeting<P>> {
    let mut room = Room::open(post, pass)?;
    let code = make(room.name())?;
    let (hello, inviting) = talk::invite(&code)?;
    room.say(hello)?;
    show(&code);
    let id = me.id;
    let (shown, shows) = inviting.hear(&room.hear()?, me)?;
    room.say(shown)?;
    let met = shows.hear(&room.hear()?, id)?;
    Ok(Meeting { room, met })
}

/// The joining computer, up to the question.
pub fn join<P: Post>(post: P, code: Code, me: Me) -> Result<Meeting<P>> {
    let mut room = Room::join(post, code.room())?;
    let (reply, joining) = talk::join_by(code, &room.hear()?)?;
    room.say(reply)?;
    let (card, met) = joining.hear(&room.hear()?, me)?;
    room.say(card)?;
    Ok(Meeting { room, met })
}

impl<P: Post> Meeting<P> {
    /// What the person here said; then the wait for the person there.
    pub fn answer(mut self, answer: Answer) -> Result<Joined> {
        let (said, waits) = self.met.answer(answer)?;
        self.room.say(said)?;
        waits.hear(&self.room.hear()?)
    }
}
