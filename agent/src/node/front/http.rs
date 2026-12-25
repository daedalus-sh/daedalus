//! HTTP/1.1 as the front reads it: a head whole and strict, a body part by
//! part and never held. Anything two readers could understand in two ways is
//! refused, so the app never sees another request than the one that was
//! checked.

use std::io::{self, ErrorKind, Read, Write};
use std::time::Duration;

use super::carry::Beat;
use crate::ipc::deadline::Deadline;
use crate::net::Sock;

/// The longest head either side may send.
pub const HEAD: usize = 64 << 10;
const HEADERS: usize = 200;
const PART: usize = 32 << 10;

/// A connection, with what was read of it and not yet used.
pub struct Reader {
    pub sock: Sock,
    part: Vec<u8>,
    at: usize,
    beat: Option<Beat>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Body {
    None,
    Sized(u64),
    Chunked,
    /// Until the connection ends: an answer's alone.
    ToTheEnd,
}

/// The first line's three words, and the headers as they came.
#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    pub first: [String; 3],
    pub headers: Vec<(String, Vec<u8>)>,
}

fn bad(why: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, why.to_string())
}

impl Reader {
    pub fn new(sock: Sock) -> Self {
        Self {
            sock,
            part: Vec::new(),
            at: 0,
            beat: None,
        }
    }

    /// From here on a wait ends only when nothing passed either way for long.
    pub fn beat(&mut self, beat: &Beat) {
        self.beat = Some(beat.clone());
    }

    fn held(&self) -> &[u8] {
        &self.part[self.at..]
    }

    /// The next bytes, at least one; none at the connection's end.
    fn next(&mut self) -> io::Result<&[u8]> {
        if self.at == self.part.len() {
            self.part.resize(PART, 0);
            self.at = 0;
            let read = loop {
                match self.sock.read(&mut self.part) {
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(e) if waits(&e) && self.beat.as_ref().is_some_and(Beat::still) => {}
                    read => break read,
                }
            };
            self.part.truncate(*read.as_ref().unwrap_or(&0));
            if let Some(beat) = &self.beat {
                beat.now();
            }
            read?;
        }
        Ok(self.held())
    }

    fn line(&mut self, longest: usize) -> io::Result<Vec<u8>> {
        let mut line = Vec::new();
        loop {
            let part = self.next()?;
            if part.is_empty() {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            let end = part.iter().position(|b| *b == b'\n');
            let took = end.map_or(part.len(), |i| i + 1);
            line.extend_from_slice(&part[..took]);
            self.at += took;
            if line.len() > longest {
                return Err(bad("a line is too long"));
            }
            if end.is_some() {
                if !line.ends_with(b"\r\n") {
                    return Err(bad("a line does not end as it should"));
                }
                line.truncate(line.len() - 2);
                return Ok(line);
            }
        }
    }

    /// Reads what comes and forgets it, until the other side is gone or the
    /// visit is over. `whole`: all of the request was read before.
    pub fn drain(&mut self, whole: bool) {
        let over = |s: &Self| s.beat.as_ref().is_some_and(Beat::over);
        while !over(self) && self.next().is_ok_and(|part| !part.is_empty()) {
            self.at = self.part.len();
        }
        if !whole && over(self) {
            self.sock.hang_up();
        }
    }

    /// The next head, all of it `within`; None when the connection ended
    /// before its first byte.
    pub fn head(&mut self, within: Option<Duration>) -> io::Result<Option<Head>> {
        let until = within.map(|d| (Deadline::after(d), d));
        // A time of its own: no patience beside it.
        let beat = self.beat.take_if(|_| within.is_some());
        let head = self.whole_head(until);
        self.beat = self.beat.take().or(beat);
        head
    }

    fn whole_head(&mut self, until: Option<(Deadline, Duration)>) -> io::Result<Option<Head>> {
        let mut text = Vec::new();
        loop {
            // One byte at a time does not make the time longer.
            if let Some((until, within)) = &until {
                if until.passed() {
                    return Err(ErrorKind::TimedOut.into());
                }
                self.sock.set_read_timeout(Some(until.timeout(*within)))?;
            }
            let before = text.len();
            let part = match self.next() {
                Ok([]) if before == 0 => return Ok(None),
                Ok([]) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(part) => part,
                Err(e) if waits(&e) => return Err(ErrorKind::TimedOut.into()),
                Err(e) => return Err(e),
            };
            text.extend_from_slice(part);
            let from = before.saturating_sub(3);
            let end = text[from..].windows(4).position(|w| w == b"\r\n\r\n");
            let end = end.map(|i| from + i + 4);
            let took = end.unwrap_or(text.len()) - before;
            self.at += took;
            if end.unwrap_or(text.len()) > HEAD {
                return Err(bad("the head is too long"));
            }
            if let Some(end) = end {
                return Head::read(&text[..end - 4]).map(Some);
            }
        }
    }

    /// Passes a body on as it comes. The end of the connection before the
    /// body's own is an error, so nobody takes half of it for all.
    pub fn body(&mut self, body: Body, to: &mut Sock) -> io::Result<()> {
        if body != Body::Chunked {
            return self.each(body, &mut |part| to.write_all(part));
        }
        self.each(body, &mut |part| chunk(part, to))?;
        to.write_all(b"0\r\n\r\n")
    }

    /// What is in a body, part by part, without how it was sent.
    pub fn each(&mut self, body: Body, to: &mut Each) -> io::Result<()> {
        match body {
            Body::None => Ok(()),
            Body::Sized(n) => self.pass(n, to),
            Body::ToTheEnd => loop {
                let part = self.next()?;
                if part.is_empty() {
                    return Ok(());
                }
                to(part)?;
                self.at = self.part.len();
            },
            Body::Chunked => loop {
                let line = self.line(1024)?;
                let digits = line.split(|b| *b == b';').next().unwrap_or_default();
                let size = std::str::from_utf8(digits).unwrap_or_default().trim_end();
                if size.is_empty() || !size.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(bad("a part's size is not one"));
                }
                let size = u64::from_str_radix(size, 16).map_err(|_| bad("a part is too big"))?;
                if size == 0 {
                    // What may follow the last part is dropped.
                    let mut left = HEAD;
                    loop {
                        let line = self.line(left)?;
                        if line.is_empty() {
                            return Ok(());
                        }
                        left -= line.len();
                    }
                }
                self.pass(size, to)?;
                if !self.line(2)?.is_empty() {
                    return Err(bad("a part does not end as it should"));
                }
            },
        }
    }

    fn pass(&mut self, mut left: u64, to: &mut Each) -> io::Result<()> {
        while left > 0 {
            let part = self.next()?;
            if part.is_empty() {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            let n = usize::try_from(left).map_or(part.len(), |left| part.len().min(left));
            to(&part[..n])?;
            self.at += n;
            left -= n as u64;
        }
        Ok(())
    }
}

type Each<'a> = dyn FnMut(&[u8]) -> io::Result<()> + 'a;

/// One part of a body whose length nobody knows yet.
pub fn chunk(part: &[u8], to: &mut impl Write) -> io::Result<()> {
    to.write_all(format!("{:x}\r\n", part.len()).as_bytes())?;
    to.write_all(part)?;
    to.write_all(b"\r\n")
}

impl Head {
    fn read(text: &[u8]) -> io::Result<Self> {
        let mut lines = text.split(|b| *b == b'\n').map(|l| {
            let l = l.strip_suffix(b"\r").unwrap_or(l);
            (!l.contains(&b'\r') && !l.contains(&0)).then_some(l)
        });
        // Every line but the last ended in `\r\n`, or a bare `\n` hid one.
        let ends = text.iter().filter(|b| **b == b'\n').count();
        if ends != text.windows(2).filter(|w| w == b"\r\n").count() {
            return Err(bad("a line does not end as it should"));
        }
        let first = lines.next().flatten().unwrap_or_default();
        let first = std::str::from_utf8(first).map_err(|_| bad("the first line"))?;
        let mut words = first.splitn(3, ' ').map(String::from);
        let mut word = || words.next().unwrap_or_default();
        let first = [word(), word(), word()];
        let mut headers = Vec::new();
        for line in lines {
            let line = line.ok_or_else(|| bad("a header"))?;
            let colon = line.iter().position(|b| *b == b':');
            let (name, value) = line.split_at(colon.ok_or_else(|| bad("a header"))?);
            // Neither a space before the colon nor a line that goes on.
            if !token(name) || headers.len() >= HEADERS {
                return Err(bad("a header"));
            }
            let name = String::from_utf8_lossy(name).into_owned();
            headers.push((name, value[1..].trim_ascii().to_vec()));
        }
        Ok(Self { first, headers })
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a [u8]> {
        let named = move |(n, _): &&(String, Vec<u8>)| n.eq_ignore_ascii_case(name);
        self.headers.iter().filter(named).map(|(_, v)| v.as_slice())
    }

    /// The header when it is there once, as text; None too when it is there
    /// twice, or is not text.
    pub fn one<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        let mut all = self.all(name);
        let one = all.next()?;
        all.next().is_none().then_some(())?;
        std::str::from_utf8(one).ok()
    }

    pub fn has(&self, name: &str) -> bool {
        self.all(name).next().is_some()
    }

    /// Whether one of a header's words, between commas, is `word`.
    pub fn says(&self, name: &str, word: &str) -> bool {
        self.all(name)
            .flat_map(|v| v.split(|b| *b == b','))
            .any(|w| w.trim_ascii().eq_ignore_ascii_case(word.as_bytes()))
    }

    pub fn drop(&mut self, gone: impl Fn(&str) -> bool) {
        self.headers.retain(|(n, _)| !gone(n));
    }

    pub fn put(&mut self, name: &str, value: &str) {
        self.headers.push((name.into(), value.into()));
    }

    /// What says how long the body is, one way or not at all.
    fn length(&self) -> io::Result<Option<Body>> {
        let (sized, coded) = (self.has("content-length"), self.has("transfer-encoding"));
        match (sized, coded) {
            (false, false) => Ok(None),
            (true, false) => {
                let n = self.one("content-length").unwrap_or_default();
                let digits = !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
                let n = n.parse().ok().filter(|_| digits);
                n.map(|n| Some(Body::Sized(n)))
                    .ok_or_else(|| bad("its length"))
            }
            (false, true) => match self.one("transfer-encoding") {
                Some(c) if c.eq_ignore_ascii_case("chunked") => Ok(Some(Body::Chunked)),
                _ => Err(bad("its encoding")),
            },
            (true, true) => Err(bad("two lengths")),
        }
    }

    /// A request that can be understood in one way, and its body.
    pub fn request(&self) -> io::Result<Body> {
        let [method, target, version] = &self.first;
        let whole = target.starts_with('/') || (target == "*" && method == "OPTIONS");
        let plain = target.bytes().all(|b| b.is_ascii_graphic());
        if !token(method.as_bytes()) || !whole || !plain {
            return Err(bad("the first line"));
        }
        match version.as_str() {
            "HTTP/1.1" => Ok(self.length()?.unwrap_or(Body::None)),
            // It has no parts; a length is the same.
            "HTTP/1.0" if !self.has("transfer-encoding") => {
                Ok(self.length()?.unwrap_or(Body::None))
            }
            _ => Err(bad("the version")),
        }
    }

    /// An answer's number and its body, to a request with this method.
    pub fn answer(&self, method: &str) -> io::Result<(u16, Body)> {
        let [version, number, _] = &self.first;
        let number = Some(number).filter(|n| n.len() == 3 && version.starts_with("HTTP/1."));
        let number: u16 = number
            .and_then(|n| n.parse().ok())
            .filter(|n| (100..600).contains(n))
            .ok_or_else(|| bad("the app's first line"))?;
        let none = method == "HEAD" || number < 200 || matches!(number, 204 | 304);
        let body = match none {
            true => Body::None,
            false => self.length()?.unwrap_or(Body::ToTheEnd),
        };
        Ok((number, body))
    }

    pub fn send(&self, to: &mut impl Write) -> io::Result<()> {
        let mut text = self.first.join(" ").into_bytes();
        for (name, value) in &self.headers {
            text.extend_from_slice(b"\r\n");
            text.extend_from_slice(name.as_bytes());
            text.extend_from_slice(b": ");
            text.extend_from_slice(value);
        }
        text.extend_from_slice(b"\r\n\r\n");
        to.write_all(&text)
    }
}

fn waits(e: &io::Error) -> bool {
    matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

fn token(word: &[u8]) -> bool {
    let of = |b: &u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(b);
    !word.is_empty() && word.iter().all(of)
}
