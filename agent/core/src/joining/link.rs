//! The whole join over the link, for a home without a domain: its pages have no
//! address a phone could post to, but the home itself has one on its network,
//! and proves its key there (link/tls.rs). Only a device met by a code comes this
//! way: the home knows its key, and lets it ask for this and nothing else until
//! it is in (the agent's controller/link/accept.rs `visit`).
use super::talk::{Joined, Next, Send, Talk};
use super::{over_the_link, Ticket};
use crate::identity::Identity;
use crate::link::{client, stream::Stream, tls};
use crate::net::{answering, Dialer};
use anyhow::{bail, ensure, Context, Result};
use std::io::{Read, Write};
use std::time::{Duration, Instant};

/// All of it. The first call may wait for the person: iOS asks whether the
/// app may use the local network.
pub const WITHIN: Duration = Duration::from_secs(50);
const AGAIN: Duration = Duration::from_secs(1);
const EACH: Duration = Duration::from_secs(15);
const LIMIT: u64 = 64 * 1024;

/// Joins the home that listens at one of `addresses` (`host:port`) with
/// `ticket`, and says at which.
pub fn join(
    dialer: &Dialer,
    addresses: &[String],
    ticket: Ticket,
    id: Identity,
    name: &str,
) -> Result<(Joined, String)> {
    ensure!(over_the_link(&ticket.app), "that home has an address");
    let host = ticket.app.trim_start_matches("http://").to_owned();
    let (pin, client) = (ticket.pin, tls::Client::new(&id)?);
    let until = Instant::now() + WITHIN;
    let (mut talk, _, mut send) = Talk::with(ticket, id, name, false)?;
    loop {
        let (answer, at) = loop {
            ensure!(Instant::now() < until, "your home does not answer");
            // Nothing was said on a connection that did not open, so the same
            // may go again; so may what a busy home did not take.
            let open = answering(addresses).into_iter().find_map(|at| {
                let visit = client::visit(dialer, &client, &at, pin).ok()?;
                Some((visit, at))
            });
            let Some((visit, at)) = open else {
                std::thread::sleep(AGAIN);
                continue;
            };
            match post(visit, &host, &send)? {
                (200, answer) => break (answer, at),
                (429 | 503, _) => std::thread::sleep(AGAIN),
                (status, _) => bail!("your home did not let it in ({status})"),
            }
        };
        let (next, rest) = talk.next(&answer)?;
        (send, talk) = match next {
            Next::Send { send, wait, .. } => {
                if wait {
                    std::thread::sleep(AGAIN);
                }
                (send, rest.context("the join ended early")?)
            }
            Next::Declined => bail!("your home said no"),
            Next::Done(joined) => return Ok((*joined, at)),
        };
    }
}

fn post(mut to: Stream, host: &str, send: &Send) -> Result<(u16, String)> {
    to.set_read_timeout(Some(EACH))?;
    to.set_write_timeout(Some(EACH))?;
    let head = format!(
        "POST {} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{}",
        send.path,
        send.body.len(),
        send.body
    );
    to.write_all(head.as_bytes())?;
    to.flush()?;
    read(to)
}

/// A status and a body whose length is said: every answer here has one.
fn read(from: impl Read) -> Result<(u16, String)> {
    let mut from = from.take(LIMIT);
    let mut got = Vec::new();
    let mut part = [0; 4096];
    let (head, body) = loop {
        if let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            break (std::str::from_utf8(&got[..at])?.to_owned(), at + 4);
        }
        match from.read(&mut part)? {
            0 => bail!("your home hung up"),
            n => got.extend_from_slice(&part[..n]),
        }
    };
    let mut lines = head.split("\r\n");
    let status = lines.next().and_then(|l| l.split(' ').nth(1));
    let status = status.and_then(|s| s.parse().ok());
    let status = status.context("not an answer")?;
    let length = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .map_or(Ok(0), |(_, n)| n.trim().parse::<usize>())?;
    let whole = body.checked_add(length).context("not an answer")?;
    while got.len() < whole {
        match from.read(&mut part)? {
            0 => bail!("half an answer"),
            n => got.extend_from_slice(&part[..n]),
        }
    }
    Ok((status, String::from_utf8(got[body..whole].to_vec())?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_read_to_the_length_it_says() {
        let ok = "HTTP/1.1 200 OK\r\ncontent-type: a\r\nContent-Length: 2\r\n\r\n{}more";
        assert_eq!(read(ok.as_bytes()).unwrap(), (200, "{}".into()));
        let no = "HTTP/1.1 503 x\r\n\r\n";
        assert_eq!(read(no.as_bytes()).unwrap(), (503, String::new()));
        for bad in [
            "",
            "HTTP/1.1 200 OK\r\n",
            "HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\n{}",
            "HTTP/1.1 200 OK\r\nContent-Length: -1\r\n\r\n{}",
            "HTTP/1.1 200 OK\r\nContent-Length: 18446744073709551615\r\n\r\n{}",
            "what\r\n\r\n",
        ] {
            assert!(read(bad.as_bytes()).is_err(), "{bad}");
        }
        assert!(read(&vec![b'a'; 100_000][..]).is_err());
    }

    #[test]
    fn only_a_home_without_a_domain_is_joined_so() {
        for (app, so) in [
            ("http://daedalus.localhost", true),
            ("http://daedalus.localhost:8480", true),
            ("http://.localhost", false),
            ("http://evil.example", false),
            ("http://a.b.localhost", false),
            ("https://daedalus.localhost", false),
        ] {
            assert_eq!(over_the_link(app), so, "{app}");
        }
    }
}
