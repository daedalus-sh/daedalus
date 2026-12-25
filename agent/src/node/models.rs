//! What the home opens on this computer's line: a visit to an app here
//! (front/), a request to the models here (`talk::MODEL`, card 11.8), or an
//! order to run one (`talk::RUN`, node/orders.rs).
//!
//! The models' way leads to this computer's own model server and nowhere
//! else: the home names a kind of provider, never an address. The owner's
//! word is asked here, before the way opens and again while it is open. What
//! passes is not read, kept or logged.

use std::io::{Read, Write};
use std::net::{Shutdown as Half, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use daedalus_core::net::line::Stream;
use serde::{Deserialize, Serialize};

use super::front::{self, one_line};
use super::providers::lemonade_port;
use crate::core::allow::Entry;
use crate::core::shared::Shared;
use crate::line::talk;
use crate::net::Sock;

const FIRST: Duration = Duration::from_secs(5);
const DIAL: Duration = Duration::from_secs(2);
/// How often the owner's word is asked again.
const LOOK: Duration = Duration::from_millis(500);
/// The one kind an agent has (providers/).
pub const LEMONADE: &str = "lemonade";

/// The home's first line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    pub kind: String,
}

/// The answer to it. After `Go` the request follows, as to the server itself.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Said {
    Go,
    /// The owner does not allow it.
    Refused,
    /// No model server answers here.
    Silent,
}

/// Set before the first call home, so that no line is up without it.
/// `ordered` takes the orders.
pub fn answer(shared: &Arc<Shared>, ordered: impl Fn(Stream) + Send + Sync + 'static) {
    let here = Arc::downgrade(shared);
    shared.link.line.answer(Arc::new(move |what, talk| {
        let Some(shared) = here.upgrade() else {
            return;
        };
        match what.as_str() {
            talk::VISIT => front::heard(&shared.front, talk),
            talk::RUN => ordered(talk),
            talk::MODEL => {
                let port = lemonade_port(&shared.settings.policy().providers);
                let at = SocketAddr::from(([127, 0, 0, 1], port));
                heard(talk, at, &|| {
                    shared.settings.allow().permits(Entry::Providers)
                });
            }
            _ => {}
        }
    }));
}

fn heard(talk: Stream, at: SocketAddr, allowed: &dyn Fn() -> bool) {
    let mut home = Sock::Line(talk);
    let ask = front::line(&mut home, 256, FIRST).ok();
    let Some(ask) = ask.and_then(|l| serde_json::from_str::<Ask>(&l).ok()) else {
        return;
    };
    let models = match ask.kind == LEMONADE {
        _ if !allowed() => Err(Said::Refused),
        true => TcpStream::connect_timeout(&at, DIAL).map_err(|_| Said::Silent),
        false => Err(Said::Silent),
    };
    let said = *models.as_ref().err().unwrap_or(&Said::Go);
    let _ = home.set_write_timeout(Some(FIRST));
    let told = home.write_all(&one_line(&said)).is_ok();
    let (Ok(models), true) = (models, told) else {
        return;
    };
    let _ = home.set_write_timeout(None);
    let _ = models.set_nodelay(true);
    let _ = pass(home, Sock::Tcp(models), allowed);
}

/// Both ways until each is done, or the owner says no.
fn pass(home: Sock, models: Sock, allowed: &dyn Fn() -> bool) -> std::io::Result<()> {
    let over = AtomicBool::new(false);
    let (up_from, up_to) = (home.try_clone()?, models.try_clone()?);
    let (down_from, down_to) = (models.try_clone()?, home.try_clone()?);
    std::thread::scope(|s| {
        s.spawn(|| one_way(up_from, up_to));
        s.spawn(|| {
            one_way(down_from, down_to);
            over.store(true, Ordering::Release);
        });
        while !over.load(Ordering::Acquire) {
            if !allowed() {
                let _ = home.shutdown(Half::Both);
                let _ = models.shutdown(Half::Both);
                break;
            }
            std::thread::park_timeout(LOOK);
        }
        // The answer is over: nothing more is asked on this way.
        let _ = models.shutdown(Half::Both);
        let _ = home.shutdown(Half::Read);
    });
    Ok(())
}

/// One direction, until it ends; an error ends the other one too.
fn one_way(mut from: Sock, mut to: Sock) {
    let mut part = vec![0; 16 << 10];
    loop {
        match from.read(&mut part) {
            Ok(0) => {
                let _ = to.shutdown(Half::Write);
                return;
            }
            Ok(n) if to.write_all(&part[..n]).is_ok() => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            _ => break,
        }
    }
    let _ = to.shutdown(Half::Both);
    let _ = from.shutdown(Half::Both);
}
