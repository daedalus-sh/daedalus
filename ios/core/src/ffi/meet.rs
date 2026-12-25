//! Meeting a home by the code in its QR (daedalus_core::meeting): the phone's
//! part, up to where joining goes on as pair.rs has it, with nothing to
//! compare and nobody to approve it again.
//!
//! The talk is the core's own (`room::join`), on a thread that asks for one
//! request at a time; Swift sends each and hands its answer back. A home without
//! a domain is then joined here too, over its link (joining/link.rs).
use super::pair::{done, handle, input, start};
use super::*;
use anyhow::{ensure, Context, Result};
use daedalus_core::joining::{device_name, link, over_the_link, talk::Talk, Ticket};
use daedalus_core::meeting::{
    code::Code,
    room::{self, No, LEAVE},
    talk::{Answer, Me, SaidNo, System, Whose},
};
use daedalus_core::net::Dialer;
use serde::Deserialize;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::time::Duration;

const REFUSED: &str = "no such meeting";
/// The core only computes between two requests, but for the last: it may call
/// the home itself.
const PROMPT: Duration = link::WITHIN.saturating_add(Duration::from_secs(20));

/// What the thread needs next, or how it came out.
enum Step {
    Send(String, Vec<u8>),
    /// The home's name: is it theirs?
    Met(String),
    Joined(Value),
    Ended(String),
}
/// A status and a body; status 0 when nothing came.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    status: u16,
    body: String,
}
struct Meeting {
    handle: String,
    steps: Receiver<Step>,
    answers: SyncSender<Reply>,
    person: SyncSender<bool>,
}
static MEETING: Mutex<Option<Meeting>> = Mutex::new(None);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Begin {
    link: String,
    name: String,
    os: System,
}
impl Drop for Begin {
    fn drop(&mut self) {
        self.link.zeroize();
    }
}

fn talk(
    code: Code,
    name: &str,
    system: System,
    steps: &SyncSender<Step>,
    (answers, person): (Receiver<Reply>, Receiver<bool>),
) -> Result<Value> {
    let post = |path: &str, body: Vec<u8>| {
        steps.send(Step::Send(path.into(), body))?;
        let reply = answers.recv()?;
        ensure!(reply.status != 0, "no answer");
        Ok((reply.status, reply.body.into_bytes()))
    };
    let id = Identity::generate();
    let me = Me {
        id: &id,
        name,
        system,
        address: None,
    };
    let meeting = room::join(post, code, me)?;
    let home = meeting.met.address.as_ref().map(|a| &a.reach);
    let home = home
        .filter(|r| r.kind == "home/1")
        .context("that is not a home, or it needs an update")?;
    let pin: [u8; 32] = daedalus_core::identity::digest(&meeting.met.card.key.0);
    let ticket = Ticket::shared(&home.address, pin, meeting.met.secret())?;
    let near = home.direct.first().cloned();
    let called = meeting.met.card.name.clone();
    steps.send(Step::Met(called.clone()))?;
    let mine = person
        .recv_timeout(meeting.met.left())
        .context("nobody answered here: scan a new code")?;
    let whose = if mine { Whose::Mine } else { Whose::Nobodys };
    let answered = meeting.answer(Answer { whose, pass: None });
    ensure!(mine, "you said no");
    match answered {
        // The home's person said no, or left without a word.
        Err(e) if e.is::<SaidNo>() || e.downcast_ref() == Some(&No::Left) => return Err(e),
        // The last answer can be lost: the home decides at the claim.
        _ => {}
    }
    if over_the_link(&ticket.app) {
        let (app, near) = (
            ticket.app.clone(),
            near.context("that home has no address")?,
        );
        let joined = link::join(&Dialer::Direct, &near, ticket, id, name)?;
        return Ok(
            json!({"handle": handle(), "app": app, "home": called, "done": done(&joined, &near, None)}),
        );
    }
    Ok(start(Talk::with(ticket, id, name, true)?))
}

fn begin(text: &str) -> Option<Value> {
    let data: Begin = serde_json::from_str(text).ok()?;
    let (server, code) = Code::read_link(&data.link).ok()?;
    let (name, system) = (device_name(&data.name), data.os);
    let name = name.unwrap_or_else(|| "Phone".into());
    let (steps, next) = sync_channel(1);
    let (answers, answered) = sync_channel(1);
    let (person, said) = sync_channel(1);
    std::thread::Builder::new()
        .name("meet".into())
        .spawn(move || {
            let done = talk(code, &name, system, &steps, (answered, said));
            let _ = steps.send(match done {
                Ok(joining) => Step::Joined(joining),
                Err(e) => Step::Ended(e.to_string()),
            });
        })
        .ok()?;
    let meeting = Meeting {
        handle: handle(),
        steps: next,
        answers,
        person,
    };
    let mut reply = step(&meeting)?;
    reply["handle"] = meeting.handle.as_str().into();
    reply["app"] = format!("https://{server}").into();
    // One at a time, as a join is; the one before ends with its channels.
    *MEETING.lock_ok() = Some(meeting);
    Some(reply)
}

fn step(meeting: &Meeting) -> Option<Value> {
    Some(match meeting.steps.recv_timeout(PROMPT).ok()? {
        Step::Send(path, body) => send(&path, body)?,
        Step::Met(name) => json!({"met": {"name": name}}),
        Step::Joined(joining) => json!({"joining": joining}),
        Step::Ended(why) => json!({"ended": why}),
    })
}
fn send(path: &str, body: Vec<u8>) -> Option<Value> {
    Some(json!({"send": {"path": path, "body": String::from_utf8(body).ok()?}}))
}

fn with(name: &str, f: impl FnOnce(&Meeting) -> Option<Value>) -> Option<Value> {
    let now = MEETING.lock_ok();
    f(now.as_ref().filter(|m| m.handle == name)?)
}

/// The last thing to send, so that the home need not wait for this phone.
fn cancel(name: &str) -> Option<Value> {
    let mut now = MEETING.lock_ok();
    let meeting = now.take_if(|m| m.handle == name)?;
    drop(now);
    let Meeting {
        steps,
        answers,
        person,
        ..
    } = meeting;
    // Without these the thread runs to its end, and says goodbye.
    drop((answers, person));
    steps.iter().find_map(|s| match s {
        Step::Send(path, body) if path == LEAVE => send(&path, body),
        _ => None,
    })
}

fn meeting(f: impl FnOnce() -> Option<Value>) -> *mut c_char {
    guarded(|| f().map_or_else(|| error(REFUSED), |v| ok(&v)))
}

/// Start meeting the home a scanned `meet:` link names.
///
/// # Safety
/// The argument is null or a valid C string for the call.
#[no_mangle]
pub unsafe extern "C" fn daedalus_meet_begin(data: *const c_char) -> *mut c_char {
    // SAFETY: the caller supplies a valid string or null.
    meeting(|| begin(unsafe { input(data) }?))
}

/// Hand over what the meeting server answered and learn what to do next.
///
/// # Safety
/// Both arguments are null or valid C strings for the call.
#[no_mangle]
pub unsafe extern "C" fn daedalus_meet_next(
    handle: *const c_char,
    reply: *const c_char,
) -> *mut c_char {
    // SAFETY: the caller supplies valid strings or null.
    let (handle, reply) = unsafe { (input(handle), input(reply)) };
    meeting(|| {
        let reply = serde_json::from_str(reply?).ok()?;
        with(handle?, |m| {
            m.answers.try_send(reply).ok()?;
            step(m)
        })
    })
}

/// What the person said to the home's name.
///
/// # Safety
/// The first argument is null or a valid C string for the call.
#[no_mangle]
pub unsafe extern "C" fn daedalus_meet_answer(handle: *const c_char, mine: bool) -> *mut c_char {
    // SAFETY: the caller supplies a valid string or null.
    let handle = unsafe { input(handle) };
    meeting(|| {
        with(handle?, |m| {
            m.person.try_send(mine).ok()?;
            step(m)
        })
    })
}

/// Give a meeting up; the answer may hold one last thing to send.
///
/// # Safety
/// The argument is null or a valid C string for the call.
#[no_mangle]
pub unsafe extern "C" fn daedalus_meet_cancel(handle: *const c_char) -> *mut c_char {
    // SAFETY: the caller supplies a valid string or null.
    let handle = unsafe { input(handle) };
    meeting(|| cancel(handle?))
}

#[cfg(test)]
mod tests;
