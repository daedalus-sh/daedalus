//! `allow`: what this machine accepts from the box, in its own config.toml.
//!
//! The box decides a machine's policy and sends it commands (node/link.rs).
//! `allow` is the machine's bound on that: the features named in it are the
//! only ones the box may turn on here or drive. It is read at start, like
//! every key of config.toml, and nothing on the link can write it, so a box
//! that goes wrong — a bug in its backend, a stolen key — reaches no
//! further than this list.
//!
//! ```toml
//! # every entry; leave one out to refuse it
//! allow = ["claude_sessions", "remote_control", "runners", "providers",
//!          "santree", "league", "screenshots", "<integration>"]
//! ```
//!
//! | entry             | what the box may do here                                          |
//! |-------------------|-------------------------------------------------------------------|
//! | `claude_sessions` | the verbs on Claude sessions (`claude_session`) and `claude_update` |
//! | `remote_control`  | turn Claude remote control on (policy) and `claude_restart` it      |
//! | `runners`         | turn GitHub Actions runners on (policy) and `runner_start` one       |
//! | `providers`       | model hosting: the providers' policy, `provider_model`, `provider_install`, `provider_power`; the providers are not read either |
//! | `santree`         | turn santree on: this machine's projects opened on the box          |
//! | `league`          | the League of Legends reader runs                                  |
//! | `screenshots`     | pictures of a game's window are taken and sent                     |
//! | an integration's id | its reader runs (crate::integrations); an id this agent does not have is refused |
//!
//! **No key, every feature** — the behaviour before `allow` existed, so a
//! release that brings it changes nothing by itself. `allow = []` refuses
//! every one of them. Keeping the machine awake, the telemetry (its own
//! knob, `telemetry`), the update check and the controller's key rotation
//! are not entries: they are the agent's own jobs.
//!
//! **A list is a list of what is allowed**: an entry a later release adds is
//! refused on a machine whose list does not name it. A name this agent does
//! not know is not an error — a typo then refuses the feature it meant, the
//! safe way round, and an older agent started on a newer list still starts
//! — but it is shown on the status page (`unknown`).
//!
//! **What a refusal looks like.** A policy is masked before anything reads
//! it (shared/settings.rs): the refused features read as off, and the
//! entries the box's policy asked for are on the status page as
//! `policy_refused`. A command is answered with the `refused` error code
//! and kept on the status page under `commands_refused`, its entry and when.
//! A reader that is not allowed is never started, and a picture the tray
//! offers is refused. The status page reaches the box as the link's
//! `status` document, so the box's page can say "refused by the machine".

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::link::wire::Policy;

/// One thing the box may ask of this machine (module doc).
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "AllowEntry", type = "string"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Entry {
    ClaudeSessions,
    RemoteControl,
    Runners,
    Providers,
    Santree,
    League,
    Screenshots,
    /// An integration's reader, by its id.
    Integration(&'static str),
}

impl Entry {
    /// Those that are not an integration's.
    const OWN: [Entry; 7] = [
        Entry::ClaudeSessions,
        Entry::RemoteControl,
        Entry::Runners,
        Entry::Providers,
        Entry::Santree,
        Entry::League,
        Entry::Screenshots,
    ];

    pub fn all() -> impl Iterator<Item = Entry> {
        let theirs = crate::integrations::ALL;
        Entry::OWN
            .into_iter()
            .chain(theirs.iter().map(|i| Entry::Integration(i.id)))
    }

    /// Its name in config.toml.
    pub fn name(self) -> &'static str {
        match self {
            Entry::ClaudeSessions => "claude_sessions",
            Entry::RemoteControl => "remote_control",
            Entry::Runners => "runners",
            Entry::Providers => "providers",
            Entry::Santree => "santree",
            Entry::League => "league",
            Entry::Screenshots => "screenshots",
            Entry::Integration(id) => id,
        }
    }

    pub fn parse(s: &str) -> Option<Entry> {
        Entry::all().find(|e| e.name() == s)
    }
}

impl Serialize for Entry {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for Entry {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        Entry::parse(&name).ok_or_else(|| serde::de::Error::custom("an entry not known here"))
    }
}

impl std::fmt::Display for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// config.toml's `allow`, read: the entries it names, or every one when
/// there is no key, and the names it holds that this agent does not know.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Allow {
    /// None: no key, everything allowed.
    list: Option<BTreeSet<Entry>>,
    unknown: Vec<String>,
}

impl Allow {
    /// Everything: no `allow` key.
    pub fn all() -> Self {
        Self::default()
    }

    /// From config.toml's value (`Config::allow`).
    pub fn of(raw: Option<&[String]>) -> Self {
        let Some(raw) = raw else {
            return Self::all();
        };
        let mut list = BTreeSet::new();
        let mut unknown = Vec::new();
        for name in raw {
            match Entry::parse(name.trim()) {
                Some(e) => {
                    list.insert(e);
                }
                None if !unknown.contains(name) => unknown.push(name.clone()),
                None => {}
            }
        }
        Self {
            list: Some(list),
            unknown,
        }
    }

    pub fn permits(&self, e: Entry) -> bool {
        self.list.as_ref().is_none_or(|l| l.contains(&e))
    }

    /// The entries named, or None for no key.
    pub fn entries(&self) -> Option<Vec<Entry>> {
        self.list.as_ref().map(|l| l.iter().copied().collect())
    }

    pub fn unknown(&self) -> &[String] {
        &self.unknown
    }

    /// The box's policy as this machine takes it: every feature it may not
    /// have turned off, and the names of what the box asked for that was
    /// refused. A policy that asks for nothing refused is returned as it
    /// came.
    pub fn mask(&self, p: &Policy) -> (Policy, Vec<String>) {
        let mut out = p.clone();
        let mut refused: Vec<String> = Vec::new();
        if !self.permits(Entry::RemoteControl) && out.claude_remote_control {
            out.claude_remote_control = false;
            refused.push(Entry::RemoteControl.name().into());
        }
        if !self.permits(Entry::Runners) && !out.runners.is_off() {
            out.runners = Default::default();
            refused.push(Entry::Runners.name().into());
        }
        if !self.permits(Entry::Providers) && !out.providers.is_empty() {
            out.providers = Default::default();
            refused.push(Entry::Providers.name().into());
        }
        if !self.permits(Entry::Santree) && (out.santree || out.session_host.is_some()) {
            out.santree = false;
            out.session_host = None;
            refused.push(Entry::Santree.name().into());
        }
        out.integrations.retain(|id| {
            let ok = crate::integrations::find(id)
                .is_some_and(|i| self.permits(Entry::Integration(i.id)));
            if !ok {
                refused.push(id.clone());
            }
            ok
        });
        (out, refused)
    }
}

/// One command from the box that this machine refused: its entry, the
/// link method (or `command`'s instruction) it came as, and the last time.
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "AllowRefused"))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refused {
    pub entry: Entry,
    pub what: String,
    pub at: String,
    /// How many times since the agent started.
    pub count: u64,
}

/// The most refused commands kept, one per entry and method.
pub const MAX_REFUSED: usize = 16;

/// `allow` on the status page (module doc).
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "AllowView"))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    /// The entries config.toml names; null when it has no `allow` key, and
    /// everything is allowed.
    pub entries: Option<Vec<Entry>>,
    /// Names in it this agent does not know (each refuses nothing it knows).
    pub unknown: Vec<String>,
    /// What the box's current policy asks for that this machine refused.
    pub policy_refused: Vec<String>,
    /// Commands refused since the agent started, the latest last.
    pub commands_refused: Vec<Refused>,
}

/// Note a refused command in `list`: one row per entry and method, the
/// oldest dropped past `MAX_REFUSED`.
pub fn note(list: &mut Vec<Refused>, entry: Entry, what: &str, at: String) {
    if let Some(i) = list.iter().position(|r| r.entry == entry && r.what == what) {
        let mut r = list.remove(i);
        r.at = at;
        r.count += 1;
        list.push(r);
    } else {
        list.push(Refused {
            entry,
            what: what.to_string(),
            at,
            count: 1,
        });
    }
    if list.len() > MAX_REFUSED {
        list.remove(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::wire::{ProviderPolicy, RunnersPolicy, SessionHost};

    /// A policy that asks for every feature the policy carries.
    fn asks_everything() -> Policy {
        Policy {
            awake_hold: true,
            claude_remote_control: true,
            claude_workdir: Some("/w".into()),
            providers: crate::link::wire::ProvidersPolicy {
                lemonade: Some(ProviderPolicy::default()),
            },
            santree: true,
            session_host: Some(SessionHost {
                address: "box:7789".into(),
                public_key: "00".repeat(32),
            }),
            runners: RunnersPolicy {
                enabled: true,
                parallel: 2,
                pin: None,
            },
            agent_pin: Some("0.39.0".into()),
            game_readers: true,
            integrations: crate::integrations::ALL
                .iter()
                .map(|i| i.id.to_string())
                .collect(),
        }
    }

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn no_key_allows_everything_and_masks_nothing() {
        let a = Allow::of(None);
        for e in Entry::all() {
            assert!(a.permits(e), "{e}");
        }
        assert_eq!(a.entries(), None);
        let p = asks_everything();
        assert_eq!(a.mask(&p), (p, vec![]));
    }

    #[test]
    fn every_entry_listed_is_the_same_as_no_key() {
        let all: Vec<String> = Entry::all().map(|e| e.name().to_string()).collect();
        let a = Allow::of(Some(&all));
        for e in Entry::all() {
            assert!(a.permits(e), "{e}");
        }
        let p = asks_everything();
        assert_eq!(a.mask(&p), (p, vec![]));
    }

    #[test]
    fn an_empty_list_refuses_everything_and_keeps_the_rest_of_the_policy() {
        let a = Allow::of(Some(&[]));
        for e in Entry::all() {
            assert!(!a.permits(e), "{e}");
        }
        let (p, refused) = a.mask(&asks_everything());
        let mut want = names(&["remote_control", "runners", "providers", "santree"]);
        want.extend(asks_everything().integrations);
        assert_eq!(refused, want);
        assert!(p.integrations.is_empty());
        assert!(!p.claude_remote_control && !p.santree);
        assert!(p.runners.is_off() && p.providers.is_empty() && p.session_host.is_none());
        // Not entries: the box's own say.
        assert!(p.awake_hold);
        assert_eq!(p.agent_pin.as_deref(), Some("0.39.0"));
    }

    /// The card's proof: each entry removed in turn refuses that one
    /// feature and no other.
    #[test]
    fn each_entry_removed_in_turn_refuses_that_one_alone() {
        let full = asks_everything();
        for gone in Entry::all() {
            let list: Vec<String> = Entry::all()
                .filter(|e| *e != gone)
                .map(|e| e.name().to_string())
                .collect();
            let a = Allow::of(Some(&list));
            for e in Entry::all() {
                assert_eq!(a.permits(e), e != gone, "{gone} removed, {e}");
            }
            let (p, refused) = a.mask(&full);
            let mut want = full.clone();
            match gone {
                Entry::RemoteControl => want.claude_remote_control = false,
                Entry::Runners => want.runners = RunnersPolicy::default(),
                Entry::Providers => want.providers = Default::default(),
                Entry::Santree => {
                    want.santree = false;
                    want.session_host = None;
                }
                // Not carried by the policy: a command, a reader.
                Entry::ClaudeSessions | Entry::League | Entry::Screenshots => {}
                Entry::Integration(id) => want.integrations.retain(|w| w != id),
            }
            assert_eq!(p, want, "{gone} removed");
            let policy_entry = matches!(
                gone,
                Entry::RemoteControl
                    | Entry::Runners
                    | Entry::Providers
                    | Entry::Santree
                    | Entry::Integration(_)
            );
            assert_eq!(
                refused,
                if policy_entry {
                    vec![gone.name().to_string()]
                } else {
                    vec![]
                }
            );
        }
    }

    #[test]
    fn a_policy_that_asks_for_nothing_refused_reports_nothing() {
        let a = Allow::of(Some(&[]));
        let off = Policy {
            claude_remote_control: false,
            ..Policy::default()
        };
        assert_eq!(a.mask(&off), (off, vec![]));
    }

    #[test]
    fn unknown_names_are_kept_once_and_refuse_nothing_known() {
        let a = Allow::of(Some(&names(&[
            "runners",
            "screenshot",
            "screenshot",
            " league ",
        ])));
        assert_eq!(a.unknown(), ["screenshot"]);
        assert_eq!(a.entries(), Some(vec![Entry::Runners, Entry::League]));
        assert!(!a.permits(Entry::Screenshots));
    }

    #[test]
    fn names_are_the_wire_names() {
        for e in Entry::all() {
            assert_eq!(
                serde_json::to_string(&e).unwrap(),
                format!("\"{}\"", e.name())
            );
            assert_eq!(Entry::parse(e.name()), Some(e));
        }
    }

    #[test]
    fn refusals_are_one_row_per_entry_and_method_and_bounded() {
        let mut l = Vec::new();
        note(&mut l, Entry::Runners, "runner_start", "t1".into());
        note(&mut l, Entry::Providers, "provider_model", "t2".into());
        note(&mut l, Entry::Runners, "runner_start", "t3".into());
        assert_eq!(l.len(), 2);
        assert_eq!(l[1].entry, Entry::Runners);
        assert_eq!((l[1].at.as_str(), l[1].count), ("t3", 2));
        for i in 0..40 {
            note(&mut l, Entry::League, &format!("m{i}"), "t".into());
        }
        assert_eq!(l.len(), MAX_REFUSED);
        assert_eq!(l.last().unwrap().what, "m39");
    }
}
