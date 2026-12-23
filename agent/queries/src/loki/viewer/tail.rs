//! One stream per reader. No background producer or queue is kept alive by
//! an idle client. The consumer asks for the next batch after flushing the
//! previous one. Resume starts with an explicit gap on a new connection.
use super::{Entry, Page};
use std::time::{Duration, Instant};

/// Leave most of the relay's and controller's 64 slots for short requests.
pub const MAX_STREAMS: usize = 12;
const LIFETIME: Duration = Duration::from_secs(55 * 60);
const PAGE_DELAY: Duration = Duration::from_secs(3);

#[derive(PartialEq, Eq, Debug)]
pub enum Stop {
    Expired,
    Revoked,
    Backpressure,
    InvalidPage,
}
#[derive(Debug, serde::Serialize)]
pub struct Event {
    pub sequence: u64,
    pub entry: Entry,
}
#[derive(Debug, serde::Serialize)]
pub struct Batch {
    pub gap: bool,
    pub events: Vec<Event>,
}
pub struct Subscription {
    expires: Instant,
    next: Instant,
    sequence: u64,
    from: u64,
    resumed: bool,
    revoked: bool,
}
impl Subscription {
    pub fn start(now: Instant, from: u64, resumed: bool) -> Option<Self> {
        Some(Self {
            expires: now.checked_add(LIFETIME)?,
            next: now,
            sequence: 0,
            from,
            resumed,
            revoked: false,
        })
    }
    pub fn expires(&self) -> Instant {
        self.expires
    }
    /// Wall time belongs to the reader. Expiration and rate limiting use
    /// monotonic time. The authorization callback is bounded by the caller.
    pub fn ready(&mut self, now: Instant, authorized: bool) -> Result<u64, Stop> {
        self.revoked |= !authorized;
        if self.revoked {
            return Err(Stop::Revoked);
        }
        if now >= self.expires {
            return Err(Stop::Expired);
        }
        if now < self.next {
            return Err(Stop::Backpressure);
        }
        Ok(self.from)
    }
    /// Advance only after a complete scoped read and another grant check.
    /// Windows are [from, through) in nanoseconds. Never try to reconstruct missing events
    /// from a truncated page or silently bridge a clock discontinuity.
    pub fn accept(
        &mut self,
        now: Instant,
        authorized: bool,
        through: u64,
        page: Page,
    ) -> Result<Batch, Stop> {
        let from = self.ready(now, authorized)?;
        if through <= from || page.entries.len() > super::MAX_LINES {
            return Err(Stop::InvalidPage);
        }
        if serde_json::to_vec(&page)
            .map_err(|_| Stop::InvalidPage)?
            .len()
            > super::MAX_REPLY
        {
            return Err(Stop::InvalidPage);
        }
        let mut last = from;
        let mut events = Vec::with_capacity(page.entries.len());
        for entry in page.entries {
            let stamp = entry.at_ns.parse::<u64>().map_err(|_| Stop::InvalidPage)?;
            if stamp < last || stamp >= through || entry.line.len() > 4096 {
                return Err(Stop::InvalidPage);
            }
            last = stamp;
            let sequence = self
                .sequence
                .checked_add(events.len() as u64 + 1)
                .ok_or(Stop::InvalidPage)?;
            events.push(Event { sequence, entry });
        }
        let gap = self.resumed || page.truncated;
        self.resumed = false;
        self.from = through;
        self.sequence += events.len() as u64;
        self.next = now.checked_add(PAGE_DELAY).unwrap_or(self.expires);
        Ok(Batch { gap, events })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn page(at: &[u64], truncated: bool) -> Page {
        Page {
            entries: at
                .iter()
                .map(|v| Entry {
                    at_ns: v.to_string(),
                    line: "ok".into(),
                    shortened: false,
                    level: None,
                    source: None,
                })
                .collect(),
            truncated,
        }
    }
    #[test]
    fn equal_timestamps_survive_and_crossed_pages_never_advance() {
        let t = Instant::now();
        let mut sub = Subscription::start(t, 100, true).unwrap();
        for vals in [&[99][..], &[101, 110, 109], &[110]] {
            assert_eq!(
                sub.accept(t, true, 110, page(vals, false)).unwrap_err(),
                Stop::InvalidPage
            );
            assert_eq!(sub.ready(t, true), Ok(100));
        }
        let got = sub.accept(t, true, 110, page(&[101, 101], false)).unwrap();
        assert!(got.gap);
        assert_eq!(got.events[1].sequence, 2);
        assert_eq!(sub.ready(t, true), Err(Stop::Backpressure));
        let next = t + PAGE_DELAY;
        let b = sub.accept(next, true, 120, page(&[], false)).unwrap();
        assert!(!b.gap);
        let b = sub
            .accept(next + PAGE_DELAY, true, 130, page(&[120], true))
            .unwrap();
        assert!(b.gap);
        assert_eq!(b.events[0].sequence, 3);
    }
    #[test]
    fn revocation_after_fetch_and_expiration_discard_pending_text() {
        let t = Instant::now();
        let mut sub = Subscription::start(t, 0, false).unwrap();
        assert_eq!(sub.ready(t, true), Ok(0));
        assert_eq!(
            sub.accept(t, false, 10, page(&[5], false)).unwrap_err(),
            Stop::Revoked
        );
        assert_eq!(sub.ready(t, true), Err(Stop::Revoked));
        let mut sub = Subscription::start(t, 0, false).unwrap();
        assert_eq!(
            sub.accept(t + LIFETIME, true, 10, page(&[5], false))
                .unwrap_err(),
            Stop::Expired
        );
    }
}
