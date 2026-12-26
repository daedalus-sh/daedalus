//! The newcomer: this computer, told a code that a home shows. The service
//! talks, because the computer's key is its own to use; a person at this
//! computer starts it, sees the home's name and answers, over the local
//! socket (ipc/local/).
//!
//! Nothing here makes this computer trust anybody. What comes out is the
//! home's key and where it is, and an administrator writes them down
//! (`daedalus-agent join`, or the app through `pair`): node/pair.rs.
//!
//! The last message of any talk can be lost. Whoever said "mine" and heard no
//! answer goes on and tries the line: the home decides there.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex};

use anyhow::{bail, ensure, Context, Result};
use daedalus_core::meeting::{
    code::Code,
    room::{self, No},
    talk::{Answer, Me, Met, SaidNo, System, Whose},
};
use serde::{Deserialize, Serialize};

use super::Server;
use crate::core::config::valid_host_port;
use crate::identity::{digest, format_fingerprint, Identity};
use crate::util::LockExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// On the way to the home.
    Looking,
    /// Its name is known: whose is it?
    Met,
    /// Answered here, not yet there.
    Waiting,
    /// This computer may trust `home` now.
    Joined,
    /// Over, and `why`.
    Ended,
}

/// The home that was met: what `pair` takes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Home {
    pub name: String,
    pub key: String,
    pub at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub stage: Stage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<Home>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodeParams {
    pub code: String,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnswerParams {
    pub mine: bool,
}

struct Talk {
    view: View,
    stop: Arc<AtomicBool>,
    person: Option<SyncSender<bool>>,
}

type Find = Box<dyn Fn(&str) -> Server + Send + Sync>;

/// The one talk this computer may be in, and how it came out.
pub struct Joins {
    now: Mutex<Option<Talk>>,
    find: Find,
}
impl Default for Joins {
    fn default() -> Self {
        Self::with(Box::new(Server::named))
    }
}

/// `K7QF-M00N42`, or the whole `meet:` link.
fn read(text: &str) -> Result<(String, Code)> {
    let text = text.trim();
    if text.starts_with("meet:") {
        return Code::read_link(text);
    }
    Ok((daedalus_names::MEETING.into(), Code::read(text)?))
}

/// Whether what a person gave is a code, and not the older line with a key.
pub fn is_code(text: &str) -> bool {
    read(text).is_ok()
}

/// The home's note (`home/1`) says where its computers call it.
fn home(met: &Met) -> Result<Home> {
    let reach = met.address.as_ref().map(|a| &a.reach);
    let all = reach
        .filter(|r| r.kind == "home/1")
        .map_or(&[][..], |r| &r.direct);
    // A home on two networks is called where it answers; nowhere: its first.
    let answers = match all.len() {
        2.. => crate::net::answering(all).into_iter().next(),
        _ => None,
    };
    let at = answers
        .or_else(|| all.first().cloned())
        .filter(|at| valid_host_port(at))
        .context("that is not a home, or it needs an update")?;
    Ok(Home {
        name: met.card.name.clone(),
        key: format_fingerprint(&digest(&met.card.key.0)),
        at,
    })
}

impl Joins {
    /// `find` turns a server's name into where it is: a test's own.
    pub fn with(find: Find) -> Self {
        Self {
            now: Mutex::default(),
            find,
        }
    }

    /// Start, in place of whatever was under way.
    pub fn begin(self: &Arc<Self>, text: &str, id: Identity, name: String) -> Result<()> {
        let (server, code) = read(text)?;
        let server = (self.find)(&server);
        let stop = Arc::new(AtomicBool::new(false));
        self.replace(Some(Talk {
            view: View {
                stage: Stage::Looking,
                home: None,
                why: None,
            },
            stop: stop.clone(),
            person: None,
        }));
        let this = self.clone();
        std::thread::Builder::new()
            .name("join".into())
            .spawn(move || {
                let done = this.talk(&server, code, &id, &name, &stop);
                this.edit(&stop, |t| {
                    t.person = None;
                    match done {
                        Ok(()) => t.view.stage = Stage::Joined,
                        Err(e) => {
                            tracing::info!(error = %format!("{e:#}"), "join: not joined");
                            t.view.stage = Stage::Ended;
                            t.view.why = Some(e.to_string());
                        }
                    }
                });
            })?;
        Ok(())
    }

    fn replace(&self, talk: Option<Talk>) {
        let old = std::mem::replace(&mut *self.now.lock_ok(), talk);
        if let Some(old) = old {
            old.stop.store(true, Ordering::Release);
        }
    }

    /// Edit the talk that `stop` belongs to; false when another took over.
    fn edit(&self, stop: &Arc<AtomicBool>, edit: impl FnOnce(&mut Talk)) -> bool {
        let mut now = self.now.lock_ok();
        let mine = now.as_mut().filter(|t| Arc::ptr_eq(&t.stop, stop));
        mine.map(edit).is_some()
    }

    fn talk(
        &self,
        server: &Server,
        code: Code,
        id: &Identity,
        name: &str,
        stop: &Arc<AtomicBool>,
    ) -> Result<()> {
        let me = Me {
            id,
            name,
            system: System::HERE,
            address: None,
        };
        let meeting = room::join(server.post(stop.clone()), code, me)?;
        let found = home(&meeting.met)?;
        let (tx, person) = sync_channel(1);
        ensure!(
            self.edit(stop, |t| {
                t.view.stage = Stage::Met;
                t.view.home = Some(found);
                t.person = Some(tx);
            }),
            "stopped"
        );
        let mine = person
            .recv_timeout(meeting.met.left())
            .map_err(|_| anyhow::anyhow!("nobody answered here: ask for a new code"))?;
        let whose = if mine { Whose::Mine } else { Whose::Nobodys };
        if !mine {
            stop.store(true, Ordering::Release);
        }
        let answered = meeting.answer(Answer { whose, pass: None });
        ensure!(mine, "you said no");
        match answered {
            Ok(_) => Ok(()),
            // The home's person said no, or left without a word.
            Err(e) if e.is::<SaidNo>() || e.downcast_ref() == Some(&No::Left) => Err(e),
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "join: the last answer was lost; the line decides");
                Ok(())
            }
        }
    }

    pub fn view(&self) -> Option<View> {
        self.now.lock_ok().as_ref().map(|t| t.view.clone())
    }

    pub fn answer(&self, mine: bool) -> Result<()> {
        let mut now = self.now.lock_ok();
        let Some(talk) = now.as_mut() else {
            bail!("nothing to answer");
        };
        let person = talk.person.take().context("nothing to answer")?;
        person.try_send(mine).ok().context("it is over")?;
        talk.view.stage = Stage::Waiting;
        Ok(())
    }

    /// Stop, or put away how it came out.
    pub fn end(&self) {
        self.replace(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_not_a_line_with_a_key() {
        for code in ["k7qf moon42", " K7QF-M00N42 "] {
            assert!(is_code(code), "{code}");
        }
        let link = Code::linked("K7QF").unwrap().show("meet.example.org");
        assert_eq!(read(&link).unwrap().0, "meet.example.org");
        assert_eq!(read("K7QFM00N42").unwrap().0, daedalus_names::MEETING);
        for other in [
            "",
            "sudo daedalus-agent pair --key ab",
            "meet:1/evil",
            &format_fingerprint(&[7; 32]),
        ] {
            assert!(!is_code(other), "{other}");
        }
    }

    #[test]
    fn nothing_is_answered_twice_or_before_the_home_is_known() {
        let joins = Joins::default();
        assert!(joins.answer(true).is_err() && joins.view().is_none());
        let (tx, person) = sync_channel(1);
        joins.replace(Some(Talk {
            view: View {
                stage: Stage::Met,
                home: None,
                why: None,
            },
            stop: Arc::default(),
            person: Some(tx),
        }));
        joins.answer(true).unwrap();
        assert!(person.recv().unwrap());
        assert_eq!(joins.view().unwrap().stage, Stage::Waiting);
        assert!(joins.answer(false).is_err());
        joins.end();
        assert!(joins.view().is_none());
    }
}
