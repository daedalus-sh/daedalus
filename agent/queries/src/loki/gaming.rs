//! Fixed game event filters. Do not return the original log message.
use super::{entries, Daily, DAY, LIMIT};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MC: &[u8; 8] = b"LOGMINE\n";
const FACTORIO: &[u8; 8] = b"LOGFACT\n";
#[derive(Copy, Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Game {
    Minecraft,
    Factorio,
}
#[derive(Copy, Clone)]
pub struct Query {
    game: Game,
    time: Daily,
}
#[derive(Copy, Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Join,
    Leave,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Event {
    at: u64,
    who: String,
    kind: Kind,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub events: Vec<Event>,
    pub seen: BTreeMap<String, u64>,
    pub lifecycle: Option<(u64, bool)>,
}
fn user(name: &str, min: usize) -> bool {
    (min..=16).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
fn minecraft(line: &str, min: usize) -> Option<(String, Kind)> {
    // Ignore player chat quoting an event.
    if line.contains("]: <") {
        return None;
    }
    let (left, kind) = line
        .strip_suffix(" joined the game")
        .map(|v| (v, Kind::Join))
        .or_else(|| {
            line.strip_suffix(" left the game")
                .map(|v| (v, Kind::Leave))
        })?;
    let (_, name) = left.rsplit_once(':')?;
    let name = name.trim();
    user(name, min).then(|| (name.to_owned(), kind))
}
fn factorio(line: &str) -> Option<(String, Kind)> {
    if line.contains("[CHAT]") {
        return None;
    }
    for (tag, kind) in [("[JOIN]", Kind::Join), ("[LEAVE]", Kind::Leave)] {
        if let Some((_, s)) = line.split_once(tag) {
            let who = s.split_whitespace().next()?;
            return Some((who.into(), kind));
        }
    }
    None
}
impl Game {
    fn magic(self) -> &'static [u8; 8] {
        if self == Self::Minecraft {
            MC
        } else {
            FACTORIO
        }
    }
    fn stack(self) -> &'static str {
        if self == Self::Minecraft {
            "minecraft"
        } else {
            "factorio"
        }
    }
}
impl Query {
    pub fn new(time: Daily, game: Game) -> Self {
        Self { time, game }
    }
    pub fn encode(self) -> [u8; 16] {
        crate::frame(self.game.magic(), self.time.as_of())
    }
    pub fn decode(frame: [u8; 16], now: u64) -> Option<Self> {
        [Game::Minecraft, Game::Factorio]
            .into_iter()
            .find_map(|game| {
                Some(Self::new(
                    Daily(crate::decode(game.magic(), frame, now)?),
                    game,
                ))
            })
    }
    pub fn roster(self) -> bool {
        self.game == Game::Minecraft
    }
    fn spec(self, joins: bool) -> Option<(&'static str, u64, usize)> {
        match (self.game, joins) {
            (Game::Minecraft, true) => {
                Some((r#"{stack="minecraft"} |= "joined the game""#, 30 * DAY, 200))
            }
            (Game::Minecraft, false) => Some((
                r#"{stack="minecraft"} |~ "(joined|left) the game""#,
                7 * DAY,
                30,
            )),
            (Game::Factorio, false) => Some((
                r#"{stack="factorio"} |~ "\\[(JOIN|LEAVE)\\]|started on port|Factorio server stopped""#,
                30 * DAY,
                60,
            )),
            _ => None,
        }
    }
    pub fn path(self, joins: bool) -> Option<String> {
        let (selector, span, limit) = self.spec(joins)?;
        let t = self.time.as_of();
        Some(format!("/loki/api/v1/query_range?query={}&start={}000000000&end={t}000000000&limit={limit}&direction=backward",crate::encode(selector),t.saturating_sub(span)))
    }
    pub fn project(self, events: &[u8], roster: Option<&[u8]>) -> Option<Vec<u8>> {
        let t = self.time.as_of();
        let mut r = Report {
            events: vec![],
            seen: BTreeMap::new(),
            lifecycle: None,
        };
        if self.roster() != roster.is_some() {
            return None;
        }
        if let Some(bytes) = roster {
            let (_, span, limit) = self.spec(true)?;
            for (at, name) in entries(
                bytes,
                t,
                ("stack", self.game.stack()),
                span,
                limit,
                |line| Some(minecraft(line, 1)),
            )? {
                if let Some((who, Kind::Join)) = name {
                    r.seen.entry(who.to_ascii_lowercase()).or_insert(at);
                }
            }
        }
        let (_, span, limit) = self.spec(false)?;
        for (at, (event, lifecycle)) in entries(
            events,
            t,
            ("stack", self.game.stack()),
            span,
            limit,
            |line| {
                if self.roster() {
                    return Some((minecraft(line, 3), None));
                }
                let state = if line.contains("[CHAT]") {
                    None
                } else if line.contains("started on port") {
                    Some(true)
                } else if line.contains("Factorio server stopped") {
                    Some(false)
                } else {
                    None
                };
                Some((factorio(line), state))
            },
        )? {
            if r.lifecycle.is_none() {
                r.lifecycle = lifecycle.map(|on| (at, on))
            }
            if let Some((who, kind)) = event {
                r.events.push(Event { at, who, kind })
            }
        }
        let b = serde_json::to_vec(&(self.game, t, r)).ok()?;
        self.parse(&b)?;
        Some(b)
    }
    pub fn parse(self, b: &[u8]) -> Option<Report> {
        if b.len() > LIMIT {
            return None;
        }
        let (game, t, r): (Game, u64, Report) = serde_json::from_slice(b).ok()?;
        if game != self.game || t != self.time.as_of() {
            return None;
        }
        let valid = |at: u64, span: u64| (t.saturating_sub(span) * 1000..=t * 1000).contains(&at);
        let (_, span, limit) = self.spec(false)?;
        if r.events.len() > limit
            || r.events.windows(2).any(|v| v[0].at < v[1].at)
            || r.events.iter().any(|v| {
                !valid(v.at, span)
                    || if self.roster() {
                        !user(&v.who, 3)
                    } else {
                        v.who.is_empty()
                            || v.who.len() > 128
                            || v.who.chars().any(|c| c.is_control() || c.is_whitespace())
                    }
            })
        {
            return None;
        }
        if r.lifecycle
            .is_some_and(|(at, _)| self.roster() || !valid(at, span))
            || r.seen.len() > 200
            || r.seen
                .iter()
                .any(|(who, at)| !self.roster() || !user(who, 1) || !valid(*at, 30 * DAY))
        {
            return None;
        }
        Some(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn stream(stack: &str, line: &str) -> Vec<u8> {
        serde_json::to_vec(&json!({"status":"success","data":{"resultType":"streams","result":[{"stream":{"stack":stack},"values":[["1799999999000000000",line]]}]}})).unwrap()
    }
    #[test]
    fn server_events_only() {
        let t = Daily::now(1800000000).unwrap();
        let mc = Query::new(t, Game::Minecraft);
        let f = Query::new(t, Game::Factorio);
        let join = stream("minecraft", "[Server thread/INFO]: Fixture joined the game");
        let chat = stream(
            "minecraft",
            "[Async Chat Thread/INFO]: <Speaker> Test: Fixture joined the game",
        );
        let b = mc.project(&chat, Some(&join)).unwrap();
        let r = mc.parse(&b).unwrap();
        assert_eq!(r.seen.get("fixture"), Some(&1799999999000));
        assert!(r.events.is_empty());
        assert!(f.parse(&b).is_none());
        assert!(f.project(&join, None).is_none());
        assert!(f.path(true).is_none());
        let row = stream("factorio", "[CHAT] [JOIN] Fixture started on port");
        let r = f.parse(&f.project(&row, None).unwrap()).unwrap();
        assert!(r.events.is_empty() && r.lifecycle.is_none());
        let row = stream("factorio", "[LEAVE] Fixture left the game");
        let r = f.parse(&f.project(&row, None).unwrap()).unwrap();
        assert_eq!(r.events[0].kind, Kind::Leave);
    }
}
