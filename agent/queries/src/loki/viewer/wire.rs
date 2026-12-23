//! One bounded page per private reader request. The edge independently
//! checks the host registry, the controller checks the actor's subset.
use super::{counts::Counts, Level, Page, Read, Source, Window, MAX_LINES, MAX_REPLY};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
pub const MAGIC: &[u8; 8] = b"LOG:WEB\n";
pub const INPUT: usize = 2048;
pub const OUTPUT: usize = MAX_REPLY + 128;
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Range {
    History(Window),
    Since(u64),
    Between(u64, u64),
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub source: Source,
    pub filter: String,
    pub range: Range,
    #[serde(default)]
    pub levels: Vec<Level>,
    /// How many lines there are, in place of the lines.
    #[serde(default)]
    pub count: bool,
}
impl Request {
    pub fn plan<'a>(&'a self, allowed: &'a BTreeSet<Source>, end: u64) -> Option<Read<'a>> {
        let read = match self.range {
            Range::History(window) => {
                Read::history(allowed, &self.source, &self.filter, window, end)
            }
            Range::Since(start) => Read::interval(allowed, &self.source, &self.filter, start, end),
            Range::Between(start, stop) => {
                Read::between(allowed, &self.source, &self.filter, (start, stop), end)
            }
        }?;
        Some(read.at(&self.levels))
    }
    pub fn encode(
        &self,
        allowed: &BTreeSet<Source>,
        end: u64,
        nonce: [u8; 16],
    ) -> Option<[u8; 16 + INPUT]> {
        self.plan(allowed, end)?;
        let bytes = serde_json::to_vec(&(nonce, self)).ok()?;
        let mut frame = [0; 16 + INPUT];
        frame[..16].copy_from_slice(&crate::frame(MAGIC, end));
        frame.get_mut(16..16 + bytes.len())?.copy_from_slice(&bytes);
        Some(frame)
    }
    pub fn decode(
        header: [u8; 16],
        payload: &[u8; INPUT],
        now: u64,
    ) -> Option<(u64, [u8; 16], Self)> {
        let end = crate::decode(MAGIC, header, now)?;
        let n = payload.iter().position(|b| *b == 0).unwrap_or(INPUT);
        if payload[n..].iter().any(|b| *b != 0) {
            return None;
        }
        let (nonce, req) = serde_json::from_slice(&payload[..n]).ok()?;
        Some((end, nonce, req))
    }
    /// The counts a reply holds, for the request it answers.
    pub fn verify_counts(
        &self,
        allowed: &BTreeSet<Source>,
        end: u64,
        nonce: [u8; 16],
        bytes: &[u8],
    ) -> Option<Counts> {
        let read = self.plan(allowed, end)?;
        let (time, id, counts): (u64, [u8; 16], Counts) = serde_json::from_slice(bytes).ok()?;
        (bytes.len() <= OUTPUT && time == end && id == nonce && read.admits(&counts))
            .then_some(counts)
    }
    pub fn verify(
        &self,
        allowed: &BTreeSet<Source>,
        end: u64,
        nonce: [u8; 16],
        bytes: &[u8],
    ) -> Option<Page> {
        let read = self.plan(allowed, end)?;
        if bytes.len() > OUTPUT {
            return None;
        }
        let (time, id, page): (u64, [u8; 16], Page) = serde_json::from_slice(bytes).ok()?;
        if time != end
            || id != nonce
            || page.entries.len() > MAX_LINES
            || serde_json::to_vec(&page).ok()?.len() > MAX_REPLY
        {
            return None;
        }
        let mut last = (read.end - read.span) * 1_000_000_000;
        for e in &page.entries {
            let at = e.at_ns.parse::<u64>().ok()?;
            if at.to_string() != e.at_ns
                || at < last
                || at >= read.end * 1_000_000_000
                || e.line.len() > 4096
                || e.source.as_ref().is_some_and(|s| !s.permitted(allowed))
            {
                return None;
            }
            last = at;
        }
        Some(page)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_current_authorized_pages_cross_the_socket() {
        let end = 1800000000;
        let req = Request {
            source: Source::Container("demo".into()),
            filter: String::new(),
            range: Range::Since(end - 3),
            levels: vec![],
            count: false,
        };
        let allowed = BTreeSet::from([req.source.clone()]);
        let nonce = [9; 16];
        assert!(req.encode(&BTreeSet::new(), end, nonce).is_none());
        let frame = req.encode(&allowed, end, nonce).unwrap();
        let header = frame[..16].try_into().unwrap();
        let mut data: [u8; INPUT] = frame[16..].try_into().unwrap();
        assert!(Request::decode(header, &data, end + 31).is_none());
        assert!(Request::decode(header, &data, end).is_some());
        data[INPUT - 1] = 1;
        assert!(Request::decode(header, &data, end).is_none());
        let reply = |ns: u64| {
            serde_json::to_vec(&(
                end,
                nonce,
                Page {
                    truncated: false,
                    entries: vec![super::super::Entry {
                        at_ns: ns.to_string(),
                        line: "ok".into(),
                        shortened: false,
                        level: None,
                        source: None,
                    }],
                },
            ))
            .unwrap()
        };
        let b = reply((end - 3) * 1_000_000_000);
        assert!(req.verify(&allowed, end, nonce, &b).is_some());
        assert!(req.verify(&allowed, end, [1; 16], &b).is_none());
        assert!(req.verify(&BTreeSet::new(), end, nonce, &b).is_none());
        assert!(req
            .verify(&allowed, end, nonce, &reply(end * 1_000_000_000))
            .is_none());
        assert!(req
            .verify(&allowed, end, nonce, &reply((end - 3) * 1_000_000_000 - 1))
            .is_none());
    }
}
