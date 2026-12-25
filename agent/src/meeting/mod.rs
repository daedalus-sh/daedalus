//! Meeting another computer by a code (core/src/meeting/): the way to the
//! meeting server, and the newcomer's side (`join`). The side that shows the
//! code is the home's (controller/meeting.rs).
//!
//! There is one server for everybody who types a code, `meeting` in
//! names.json; a link says which one it is for. While that server does not
//! answer, nothing offers a code and every other way to join stays.

pub mod join;
pub mod number;

use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{ensure, Result};
use daedalus_core::meeting::room::{self, Post};
use serde::{Deserialize, Serialize};

/// The server holds a `hear` for `room::WAIT`, 20 seconds.
const PATIENCE: Duration = Duration::from_secs(35);
/// More than the longest answer (12 KB).
const ANSWER: u64 = 16 * 1024;

/// A home's code, as the home gives it to a computer that asks (the link's
/// `meeting`, the local socket's `code`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    /// The meeting server answers: a code can be shown.
    pub on: bool,
    /// To type: `K7QF-M00N42`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// To put in a QR code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// When both end, in unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
    /// Why there is no code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// `Shown`'s question: whether to make a code, or only say if one could be.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShowParams {
    pub show: bool,
}

/// A meeting server: its name as a link and a pass write it, and where it is.
#[derive(Clone, Debug)]
pub struct Server {
    pub name: String,
    url: String,
}

impl Server {
    pub fn ours() -> Self {
        Self::named(daedalus_names::MEETING)
    }
    pub fn named(name: &str) -> Self {
        Self::at(&format!("https://{name}"))
    }
    /// `https://host[:port]`; a test's own is plain http.
    pub fn at(url: &str) -> Self {
        let name = url.split_once("://").map_or(url, |(_, name)| name);
        Self {
            name: name.into(),
            url: url.into(),
        }
    }
    pub fn url(&self) -> &str {
        &self.url
    }
    /// Whether it answers.
    pub fn on(&self) -> bool {
        crate::http::agent()
            .get(&format!("{}/healthz", self.url))
            .timeout(Duration::from_secs(3))
            .call()
            .is_ok_and(|r| r.status() == 200)
    }
    /// The home's words (`daedalus_core::who::Words`): which key it has now.
    pub fn say_who(&self, words: &str) -> Result<()> {
        crate::http::agent()
            .post(&format!("{}{}", self.url, daedalus_core::who::PATH))
            .set("content-type", "application/json")
            .timeout(Duration::from_secs(10))
            .send_string(words)?;
        Ok(())
    }
    pub fn post(&self, stop: Arc<AtomicBool>) -> Http {
        Http {
            url: self.url.clone(),
            stop,
        }
    }
}

/// `room::Post` over HTTPS. Once `stop` is set it only says what is left to
/// say: what the other side says is not heard any more.
pub struct Http {
    url: String,
    stop: Arc<AtomicBool>,
}

impl Post for Http {
    fn post(&mut self, path: &str, body: Vec<u8>) -> Result<(u16, Vec<u8>)> {
        let stop = self.stop.clone();
        let stopped = || path == room::HEAR && stop.load(Ordering::Acquire);
        ensure!(!stopped(), "stopped");
        let sent = crate::http::agent()
            .post(&format!("{}{path}", self.url))
            .set("content-type", "application/json")
            .timeout(PATIENCE)
            .send_bytes(&body);
        let answer = match sent {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(e) => return Err(e.into()),
        };
        let status = answer.status();
        let mut body = vec![];
        answer.into_reader().take(ANSWER).read_to_end(&mut body)?;
        ensure!(!stopped(), "stopped");
        Ok((status, body))
    }
}
