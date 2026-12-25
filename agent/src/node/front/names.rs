//! Which app a name in the browser means. An app is `<app>.localhost` on
//! every computer of the home. Where two computers have one of the same name,
//! this computer's own keeps it; between others a page asks which. Each one is
//! also `<app>--<computer>.localhost`, which is always that one.

use std::collections::BTreeMap;

use super::{App, Elsewhere};

#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    Here(App),
    There(Elsewhere),
    /// The names to choose from, and the computer each is on.
    Several(Vec<(String, String)>),
    Nothing,
}

/// A computer's name as part of one: `Ana's MacBook` is `ana-s-macbook`.
fn part(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() { "computer" } else { out }.into()
}

/// The longest a name between two dots may be.
const LONGEST: usize = 63;

/// The whole name of each app of another computer, in the same order.
fn whole(there: &[Elsewhere]) -> Vec<String> {
    let mut computers: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for a in there {
        let same = computers.entry(part(&a.computer_name)).or_default();
        if !same.contains(&a.computer.as_str()) {
            same.push(&a.computer);
        }
    }
    let name = |a: &Elsewhere| {
        let mut computer = part(&a.computer_name);
        // Two computers with one name: the ID tells them apart, whichever of
        // them is there.
        if computers[&computer].len() > 1 {
            computer = format!("{computer}-{}", part(&a.computer));
        }
        let mut name = format!("{}--{computer}", a.id.to_ascii_lowercase());
        name.truncate(LONGEST);
        name.trim_end_matches('-').to_string()
    };
    there.iter().map(name).collect()
}

/// Every app that opens on this computer: its name, and what it is.
pub fn all(here: &[App], there: &[Elsewhere]) -> Vec<(String, Found)> {
    let mut all: Vec<(String, Found)> = here
        .iter()
        .map(|a| (a.id.to_ascii_lowercase(), Found::Here(a.clone())))
        .collect();
    for (a, whole) in there.iter().zip(whole(there)) {
        let id = a.id.to_ascii_lowercase();
        let alone = !here.iter().any(|h| h.id.eq_ignore_ascii_case(&id))
            && !there
                .iter()
                .any(|b| b.computer != a.computer && b.id.eq_ignore_ascii_case(&id));
        all.push((if alone { id } else { whole }, Found::There(a.clone())));
    }
    all
}

pub fn find(label: &str, here: &[App], there: &[Elsewhere]) -> Found {
    if let Some(a) = here.iter().find(|a| a.id.eq_ignore_ascii_case(label)) {
        return Found::Here(a.clone());
    }
    let whole = whole(there);
    let same: Vec<(&Elsewhere, &String)> = there
        .iter()
        .zip(&whole)
        .filter(|(a, _)| a.id.eq_ignore_ascii_case(label))
        .collect();
    match &same[..] {
        [] => match there.iter().zip(&whole).find(|(_, w)| *w == label) {
            Some((a, _)) => Found::There(a.clone()),
            None => Found::Nothing,
        },
        [(one, _)] => Found::There((*one).clone()),
        all => Found::Several(
            all.iter()
                .map(|(a, w)| ((*w).clone(), a.computer_name.clone()))
                .collect(),
        ),
    }
}
