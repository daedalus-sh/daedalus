//! A home in rows: its computers, domains and names, and where each thing
//! lives. The rules are here too: what is refused before any app is looked at,
//! in words that say what to do.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What a home has, each fact a row.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Home {
    pub computers: BTreeMap<String, Computer>,
    /// A domain and the account that answers for it, where there is one.
    #[serde(default)]
    pub domains: BTreeMap<String, Option<String>>,
    /// A whole name -> what opens there. `sign-in` is the home's own.
    #[serde(default)]
    pub addresses: BTreeMap<String, Address>,
    /// A thing -> the computer it lives on: an app, `settings`, `sign-in`,
    /// `builds`; and one for each computer, `database/<it>` and `door/<it>`.
    pub homes: BTreeMap<String, Row>,
    /// Absent: this home sends no mail.
    pub mail: Option<Mail>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Computer {
    pub timezone: String,
    /// Image references with their digest, by pin.
    #[serde(default)]
    pub images: BTreeMap<String, String>,
    /// The agent's own front is the only way in here, and it asks each visit
    /// itself: an app that wants a sign-in before it needs no other.
    #[serde(default)]
    pub front: bool,
    /// The home itself passes on what its apps ask of models: no app here does.
    #[serde(default)]
    pub models: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Address {
    pub app: String,
    /// The computer a visit comes in through.
    pub door: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub home: String,
    /// It rises each time the home changes, so an old copy is recognised.
    pub number: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Mail {
    pub host: String,
    pub port: u16,
    pub sender: String,
}

/// The thing that signs people in, in `homes` and in `addresses`.
pub const SIGN_IN: &str = "sign-in";

impl Home {
    /// The name a thing answers at, and the door to it.
    pub fn address_of(&self, thing: &str) -> Option<(&String, &Address)> {
        self.addresses.iter().find(|(_, a)| a.app == thing)
    }
}

/// What lives on this computer, each with its number.
pub fn on(home: &Home, machine: &str) -> BTreeMap<String, u32> {
    let here = home.homes.iter().filter(|(_, row)| row.home == machine);
    here.map(|(thing, row)| (thing.clone(), row.number))
        .collect()
}

/// Everything wrong with the rows.
pub fn refusals(home: &Home, machine: &str) -> Vec<String> {
    let mut no = Vec::new();
    if !home.computers.contains_key(machine) {
        no.push(format!("{machine} is not a computer of this home"));
    }
    for (thing, row) in &home.homes {
        if !home.computers.contains_key(&row.home) {
            no.push(format!(
                "{thing}: its home {} is not a computer of this home",
                row.home
            ));
        }
        if row.number == 0 {
            no.push(format!("{thing}: the number of its home starts at 1"));
        }
        if let Some((job, computer)) = thing.split_once('/') {
            if computer != row.home {
                no.push(format!(
                    "{thing}: the {job} of {computer} cannot live on {}",
                    row.home
                ));
            }
        }
    }
    let mut names = BTreeMap::new();
    for (name, a) in &home.addresses {
        no.extend(name_refused(home, name));
        if !home.homes.contains_key(&a.app) {
            no.push(format!("{name}: {} has no home here", a.app));
        }
        if !home.homes.contains_key(&format!("door/{}", a.door)) {
            no.push(format!(
                "{name}: {} has no door. Turn one on there, or choose another computer's",
                a.door
            ));
        }
        if let Some(other) = names.insert(&a.app, name) {
            no.push(format!(
                "{}: it has two addresses, {other} and {name}. Keep one",
                a.app
            ));
        }
    }
    no
}

/// Why nothing may answer at this name.
fn name_refused(home: &Home, name: &str) -> Option<String> {
    let under = |d: &&String| name == **d || name.ends_with(&format!(".{d}"));
    let Some(domain) = home.domains.keys().filter(under).max_by_key(|d| d.len()) else {
        return Some(format!(
            "{name}: its domain is not one of this home's. Add the domain first"
        ));
    };
    let label = name.strip_suffix(domain.as_str()).unwrap_or_default();
    let label = label.trim_end_matches('.');
    if label.is_empty() {
        return Some(format!(
            "{name}: it needs a name in front of the domain, like app.{domain}"
        ));
    }
    if label.contains('.') {
        return Some(format!(
            "{name}: only one name fits in front of {domain}, because its certificate covers no more. Choose {}.{domain}",
            label.replace('.', "-")
        ));
    }
    // Whole words: `boxes` does not contain the computer `box`.
    let words = format!("-{label}-");
    let computer = home
        .computers
        .keys()
        .find(|c| words.contains(&format!("-{}-", c.to_lowercase())))?;
    Some(format!(
        "{name}: a name never contains a computer, and {computer} is one. What opens there can move; choose a name that stays true"
    ))
}
