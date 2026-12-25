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

#[cfg(test)]
mod tests {
    use super::*;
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
}
