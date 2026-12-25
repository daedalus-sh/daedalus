//! Who answers for one model name: the computers that may, the preferred one
//! first, and what happens when none of them is awake (card 11.8). Both
//! switches are off until a person turns them on, and a field that is not
//! used is not in the file.
use super::{label, model_id, BOX};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The most computers one name has.
pub const COMPUTERS: usize = 16;

/// One alias's binding. `machine` None: no machine serves it (withdrawn, or
/// its machines left); kind and model are what it last served.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub machine: Option<String>,
    pub kind: String,
    pub model: String,
    pub revision: u64,
    /// The other computers that may answer, in the order they are preferred.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<Computer>,
    /// Wake one of them when none is awake.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wake: bool,
    /// The outside model, which may cost money, that answers when none of
    /// them can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outside: Option<String>,
}

/// Bindings by alias.
pub type Bindings = BTreeMap<String, Binding>;

/// A computer that may answer for a name, and with which model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Computer {
    pub machine: String,
    pub kind: String,
    pub model: String,
}

impl Binding {
    /// All that may answer, the preferred one first.
    pub fn computers(&self) -> Vec<Computer> {
        let first = self.machine.clone().map(|machine| Computer {
            machine,
            kind: self.kind.clone(),
            model: self.model.clone(),
        });
        first.into_iter().chain(self.also.iter().cloned()).collect()
    }

    /// The same with these computers. Without any, nobody answers for the
    /// name, and both switches are off with them.
    pub fn with(self, computers: Vec<Computer>) -> Self {
        let mut all = computers.into_iter();
        match all.next() {
            Some(c) => Self {
                machine: Some(c.machine),
                kind: c.kind,
                model: c.model,
                also: all.collect(),
                ..self
            },
            None => Self {
                machine: None,
                kind: self.kind,
                model: self.model,
                revision: self.revision,
                ..Self::default()
            },
        }
    }

    /// As the machines `ids` can carry it: one that is no longer among them
    /// answers for no name, and the revision moves on.
    pub(super) fn carried(&self, ids: &BTreeSet<&str>) -> Self {
        let mut all = self.computers();
        let had = all.len();
        all.retain(|c| known(&c.machine, ids));
        if all.len() == had {
            return self.clone();
        }
        Self {
            revision: self.revision.saturating_add(1),
            ..self.clone().with(all)
        }
    }

    /// Well formed, and each machine it names one of `ids` or this box, once.
    pub(super) fn valid(&self, ids: &BTreeSet<&str>) -> bool {
        let all = self.computers();
        let mut seen = BTreeSet::new();
        let bare = self.also.is_empty() && !self.wake && self.outside.is_none();
        label(&self.kind)
            && model_id(&self.model)
            && self.revision >= 1
            && all.len() <= COMPUTERS
            && all.iter().all(|c| {
                label(&c.kind)
                    && model_id(&c.model)
                    && known(&c.machine, ids)
                    && seen.insert((&c.machine, &c.kind))
            })
            && self.outside.as_deref().is_none_or(model_id)
            && (self.machine.is_some() || bare)
    }
}

fn known(machine: &str, ids: &BTreeSet<&str>) -> bool {
    machine == BOX || ids.contains(machine)
}

/// The bindings' difference from `was` in the bar's words; `names` turns a
/// machine id into its name.
pub fn binding_fields(was: &Bindings, now: &Bindings, names: &BTreeMap<&str, &str>) -> Vec<String> {
    let mut fields = Vec::new();
    for (alias, b) in now {
        let old = was.get(alias).cloned().unwrap_or_default();
        if *b == old {
            continue;
        }
        let before = fields.len();
        if b.computers() != old.computers() || !was.contains_key(alias) {
            let by: Vec<_> = b.computers();
            let by: Vec<_> = by.iter().map(|c| named(names, &c.machine)).collect();
            fields.push(match by.is_empty() {
                true => format!("{alias} unassigned"),
                false => format!("{alias} served from {}", by.join(", ")),
            });
        }
        if b.wake != old.wake {
            let what = if b.wake { "wakes" } else { "no longer wakes" };
            fields.push(format!("{alias} {what} a computer"));
        }
        if b.outside != old.outside {
            fields.push(match &b.outside {
                Some(model) => format!("{alias} may be answered outside by {model}"),
                None => format!("{alias} is never answered outside"),
            });
        }
        if fields.len() == before {
            fields.push(format!("{alias} binding updated"));
        }
    }
    for alias in was.keys().filter(|a| !now.contains_key(*a)) {
        fields.push(format!("{alias} binding removed"));
    }
    fields
}

/// A machine id in the bar's words: its name in `names`, else the id.
fn named<'a>(names: &'a BTreeMap<&str, &str>, machine: &'a str) -> &'a str {
    if machine == BOX {
        return "this box";
    }
    names.get(machine).copied().unwrap_or(machine)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(machine: &str) -> Computer {
        Computer {
            machine: machine.into(),
            kind: "lemonade".into(),
            model: "m".into(),
        }
    }
    fn two() -> Binding {
        Binding {
            revision: 3,
            wake: true,
            outside: Some("paid".into()),
            ..Binding::default()
        }
        .with(vec![on("a"), on("b")])
    }

    #[test]
    fn what_is_not_used_is_not_written() {
        let plain = Binding {
            revision: 1,
            ..Binding::default()
        }
        .with(vec![on("a")]);
        assert_eq!(
            serde_json::to_string(&plain).unwrap(),
            r#"{"machine":"a","kind":"lemonade","model":"m","revision":1}"#
        );
        let all = serde_json::to_string(&two()).unwrap();
        assert_eq!(serde_json::from_str::<Binding>(&all).unwrap(), two());
    }

    #[test]
    fn a_computer_that_left_answers_for_nothing() {
        let ids = BTreeSet::from(["a", "b"]);
        assert_eq!(two().carried(&ids), two());
        let one = two().carried(&BTreeSet::from(["b"]));
        assert_eq!((one.computers(), one.revision), (vec![on("b")], 4));
        assert!(one.wake && one.outside.is_some());
        // The last one gone: nothing is sent outside for a name of nobody.
        let none = two().carried(&BTreeSet::new());
        assert_eq!((none.machine.clone(), none.revision), (None, 4));
        assert!(!none.wake && none.outside.is_none() && none.valid(&ids));
    }

    #[test]
    fn twice_the_same_computer_or_a_switch_of_nobody_is_refused() {
        let ids = BTreeSet::from(["a", "b"]);
        assert!(two().valid(&ids));
        assert!(!two().valid(&BTreeSet::from(["a"])));
        assert!(!two().with(vec![on("a"), on("a")]).valid(&ids));
        let paid = Binding {
            outside: Some("paid".into()),
            ..two().with(vec![])
        };
        assert!(!paid.valid(&ids));
    }

    #[test]
    fn the_bar_says_each_switch() {
        let names = BTreeMap::from([("a", "studio"), ("b", "attic")]);
        let was = Bindings::new();
        let now = Bindings::from([("chat".to_owned(), two())]);
        assert_eq!(
            binding_fields(&was, &now, &names),
            [
                "chat served from studio, attic",
                "chat wakes a computer",
                "chat may be answered outside by paid"
            ]
        );
    }
}
