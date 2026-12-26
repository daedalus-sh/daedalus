//! Which computer answers one request for a model name (card 11.8). Pure:
//! given what is known now of each computer the name was given to, the one
//! that answers and why, and why each of the others does not.
//!
//! The order of two computers is one key, compared part by part, so the
//! choice is steady (the same facts, the same computer) and its reason is
//! the first part in which the two differ:
//!
//! 1. it would not have to put another model away;
//! 2. fewer requests wait there;
//! 3. it has the model ready;
//! 4. the person's own order.
use crate::litellm::{self, permits, Policies, Read, STALE_MS};
use serde::Serialize;

/// Why a computer cannot answer now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Not {
    /// It belongs to this home no more.
    Left,
    /// Its own settings refuse to run models for others.
    Refused,
    /// Models are off for it here, or this one is.
    Off,
    NoModel,
    Asleep,
    /// It is awake; its models do not answer.
    Silent,
}

impl Not {
    pub fn words(self) -> &'static str {
        match self {
            Not::Left => "is not part of your home any more",
            Not::Refused => "does not allow it in its own settings",
            Not::Off => "is not allowed to answer for it",
            Not::NoModel => "does not have the model",
            Not::Asleep => "is asleep or away",
            Not::Silent => "is awake, but its models do not answer",
        }
    }
    /// Time may change it, with nobody deciding anything: worth waiting for
    /// after it was woken.
    pub fn passes(self) -> bool {
        matches!(self, Not::Asleep | Not::Silent)
    }
}

/// What is in the computer's memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Memory {
    /// The model that is asked for.
    Ready,
    /// Nothing, or it is not known.
    Free,
    /// Others.
    Others,
}

/// A computer the name was given to, in the person's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub machine: String,
    pub kind: String,
    pub model: String,
    /// How a person calls it.
    pub name: String,
    pub able: Result<Memory, Not>,
    /// Requests it is answering now for Daedalus.
    pub waiting: usize,
}

/// The one that answers: its place in the list, and why it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub at: usize,
    pub why: &'static str,
}

pub fn choose(all: &[Candidate]) -> Option<Choice> {
    let key = |at: usize| {
        let c = &all[at];
        c.able.ok().map(|m| (m == Memory::Others, c.waiting, m, at))
    };
    let mut able: Vec<_> = (0..all.len()).filter_map(key).collect();
    able.sort_unstable();
    let (best, next) = (able.first()?, able.get(1));
    let why = match next {
        None if all.len() == 1 => "It is the only one allowed.",
        None => "It is the only one that can answer now.",
        Some(next) if best.0 != next.0 => "It does not have to put another model away.",
        Some(next) if best.1 != next.1 => "Fewer requests wait there.",
        Some(next) if best.2 != next.2 => "It has the model ready.",
        Some(_) => "It is the first in your order.",
    };
    Some(Choice { at: best.3, why })
}

/// Why nobody answers for `alias`, in one line that an app can show.
pub fn nobody(alias: &str, all: &[Candidate]) -> String {
    let asleep = |c: &Candidate| c.able.is_err_and(Not::passes);
    let head = match all.iter().any(asleep) {
        true => format!("No computer that may answer for \"{alias}\" is awake."),
        false => format!("No computer can answer for \"{alias}\"."),
    };
    let each = all.iter().filter_map(|c| {
        let not = c.able.err()?;
        Some(format!(" {} {}.", c.name, not.words()))
    });
    std::iter::once(head).chain(each).collect()
}

/// What the home sees of a computer at this moment.
#[derive(Clone, Copy, Debug)]
pub struct Live {
    pub belongs: bool,
    pub connected: bool,
    pub allows: bool,
}

/// Whether a computer can answer for a name now.
pub fn able(
    read: Option<&Read>,
    policies: Option<&Policies>,
    c: (&str, &str),
    live: Live,
    reported: Option<f64>,
    now: f64,
) -> Result<Memory, Not> {
    let (model, alias) = c;
    let read = read.filter(|_| live.belongs).ok_or(Not::Left)?;
    if !live.allows {
        return Err(Not::Refused);
    }
    if !permits(&read.provider, policies, model, alias) {
        return Err(Not::Off);
    }
    if !live.connected {
        return Err(Not::Asleep);
    }
    let has = |m: &&litellm::Model| m.id == model && m.downloaded;
    let mine = read.reading.models.iter().find(has);
    if !read.reading.reachable {
        // It just woke up: its last report is from before, and only asking
        // tells more. A new report that says its models are down counts.
        return match reported {
            Some(at) if now - at <= STALE_MS => Err(Not::Silent),
            _ => Ok(Memory::Free),
        };
    }
    let mine = mine.ok_or(Not::NoModel)?;
    let loaded = &read.reading.health.loaded;
    if loaded.iter().any(|l| l.id == model) {
        return Ok(Memory::Ready);
    }
    // One of another kind stays where it is: only its like makes room.
    let mode = |id: &str| read.reading.models.iter().find(|m| m.id == id);
    let alike = |id: &str| mode(id).is_none_or(|m| m.mode == mine.mode);
    Ok(match loaded.iter().any(|l| alike(&l.id)) {
        true => Memory::Others,
        false => Memory::Free,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::litellm::{node_reading, Provider};
    use serde_json::json;
    use Memory::{Free, Others, Ready};

    fn one(name: &str, able: Result<Memory, Not>, waiting: usize) -> Candidate {
        Candidate {
            machine: name.into(),
            kind: "lemonade".into(),
            model: "m".into(),
            name: name.into(),
            able,
            waiting,
        }
    }
    fn picked(all: &[Candidate]) -> (&str, &'static str) {
        let c = choose(all).unwrap();
        (&all[c.at].name, c.why)
    }

    #[test]
    fn the_only_one_that_can() {
        let a = one("a", Err(Not::Asleep), 0);
        let b = one("b", Ok(Free), 9);
        let why = "It is the only one that can answer now.";
        assert_eq!(picked(&[a.clone(), b.clone()]), ("b", why));
        assert_eq!(picked(&[b]), ("b", "It is the only one allowed."));
        assert_eq!(choose(&[a]), None);
        assert_eq!(choose(&[]), None);
    }

    #[test]
    fn two_equal_ones_stay_in_order() {
        let all = [one("a", Ok(Ready), 0), one("b", Ok(Ready), 0)];
        for _ in 0..100 {
            assert_eq!(picked(&all), ("a", "It is the first in your order."));
        }
    }

    #[test]
    fn each_reason_in_its_turn() {
        let two = |a, x, b, y| [one("a", a, x), one("b", b, y)];
        // The model that is there already.
        let ready = two(Ok(Free), 0, Ok(Ready), 0);
        assert_eq!(picked(&ready), ("b", "It has the model ready."));
        // Many at once spread over both.
        let busy = two(Ok(Ready), 2, Ok(Free), 1);
        assert_eq!(picked(&busy), ("b", "Fewer requests wait there."));
        // Never by throwing out what someone else uses, busy or not.
        let used = two(Ok(Others), 0, Ok(Ready), 5);
        let why = "It does not have to put another model away.";
        assert_eq!(picked(&used), ("b", why));
        let both = two(Ok(Others), 1, Ok(Others), 0);
        assert_eq!(picked(&both), ("b", "Fewer requests wait there."));
    }

    #[test]
    fn nobody_is_said_by_name() {
        let all = [
            one("Studio", Err(Not::Asleep), 0),
            one("Attic", Err(Not::Refused), 0),
        ];
        assert_eq!(
            nobody("chat", &all),
            "No computer that may answer for \"chat\" is awake. Studio is asleep or away. \
             Attic does not allow it in its own settings."
        );
        assert_eq!(
            nobody("chat", &all[1..]),
            "No computer can answer for \"chat\". Attic does not allow it in its own settings."
        );
    }

    const HERE: Live = Live {
        belongs: true,
        connected: true,
        allows: true,
    };

    fn read(offered: bool, running: bool, loaded: &[&str]) -> Read {
        let answer = json!({"connected": true, "providers": [{
            "kind": "lemonade", "running": running,
            "models": [
                {"id": "m", "labels": [], "downloaded": true},
                {"id": "n", "labels": [], "downloaded": true},
                {"id": "ears", "labels": ["transcription"], "downloaded": true},
                {"id": "far", "labels": [], "downloaded": false}],
            "loaded": loaded.iter().map(|l| json!({"id": l})).collect::<Vec<_>>()}]});
        Read {
            provider: Provider {
                machine: "a".into(),
                kind: "lemonade".into(),
                base: "http://studio.lan:13305".into(),
                offered,
            },
            reading: node_reading("lemonade", Ok(&answer), 1e6, Some(1e6)).unwrap(),
        }
    }

    #[test]
    fn what_is_known_decides() {
        let ask =
            |r: &Read, live, model| able(Some(r), None, (model, "chat"), live, Some(1e6), 1e6);
        let up = read(true, true, &[]);
        assert_eq!(ask(&up, HERE, "m"), Ok(Memory::Free));
        assert_eq!(ask(&up, HERE, "far"), Err(Not::NoModel));
        assert_eq!(ask(&up, HERE, "gone"), Err(Not::NoModel));
        assert_eq!(ask(&read(true, true, &["m"]), HERE, "m"), Ok(Memory::Ready));
        assert_eq!(
            ask(&read(true, true, &["n"]), HERE, "m"),
            Ok(Memory::Others)
        );
        // Another kind of model is not in its way.
        assert_eq!(
            ask(&read(true, true, &["ears"]), HERE, "m"),
            Ok(Memory::Free)
        );
        assert_eq!(ask(&read(false, true, &[]), HERE, "m"), Err(Not::Off));
        let left = Live {
            belongs: false,
            ..HERE
        };
        assert_eq!(ask(&up, left, "m"), Err(Not::Left));
        assert_eq!(
            able(None, None, ("m", "chat"), HERE, None, 1e6),
            Err(Not::Left)
        );
        let refuses = Live {
            allows: false,
            connected: false,
            ..HERE
        };
        assert_eq!(ask(&up, refuses, "m"), Err(Not::Refused));
        let away = Live {
            connected: false,
            ..HERE
        };
        assert_eq!(ask(&up, away, "m"), Err(Not::Asleep));
        // Its models are down, says a new report; an old one says nothing.
        let down = read(true, false, &[]);
        assert_eq!(ask(&down, HERE, "m"), Err(Not::Silent));
        let old = 1e6 + STALE_MS + 1.0;
        let woke = able(Some(&down), None, ("m", "chat"), HERE, Some(1e6), old);
        assert_eq!(woke, Ok(Memory::Free));
    }
}
