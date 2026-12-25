//! The parts of one app, and why they cannot run together. Nix's reader is
//! nix/lib/manifest/parts.nix, and nix/tests/part-refusals.json holds the two
//! to the same words.

use serde_json::Value;
use std::collections::BTreeMap;

/// What only version 3 of the words has.
const WORDS: [&str; 4] = ["arguments", "dependsOn", "ready", "stopSeconds"];

/// The name a part has beside the others, and its container's on NixOS.
pub fn part_name(app: &str, run: &str) -> String {
    match run == app {
        true => app.into(),
        false => format!("{app}-{run}"),
    }
}

/// The same of any module: one with its own code names its containers itself,
/// and may offer one its `runs` do not tell.
pub(crate) fn container(app: &str, run: &str, m: &Value) -> String {
    match m.get("native").is_none() && m["runs"].get(run).is_some() {
        true => part_name(app, run),
        false => run.into(),
    }
}

/// The parts that wait for each other: what is left once every part that waits
/// for nothing left, and every part nothing left waits for, is gone.
pub fn circle<'a>(waits: &BTreeMap<&'a str, Vec<&'a str>>) -> Vec<&'a str> {
    let mut left: Vec<&str> = waits.keys().copied().collect();
    loop {
        let on = |name: &str| waits[name].iter().filter(|d| left.contains(d));
        let awaited: Vec<&str> = left.iter().flat_map(|n| on(n)).copied().collect();
        let next: Vec<&str> = left
            .iter()
            .filter(|n| on(n).next().is_some() && awaited.contains(n))
            .copied()
            .collect();
        if next.len() == left.len() {
            return left;
        }
        left = next;
    }
}

/// The parts of a circle, in a sentence.
pub fn said(circle: &[&str]) -> Option<String> {
    Some(match circle {
        [] => return None,
        [one] => format!("the part {one} waits for itself"),
        [most @ .., last] => {
            format!(
                "the parts {} and {last} wait for each other",
                most.join(", ")
            )
        }
    })
}

fn words(v: &Value) -> impl Iterator<Item = &str> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str)
}

fn one(m: &Value, app: &str, name: &str, r: &Value) -> Option<String> {
    let at = format!("runs.{name}");
    if m.get("native").is_some() {
        let mut own = WORDS.iter().filter(|w| **w != "dependsOn");
        let word = own.find(|w| r.get(**w).is_some())?;
        return Some(format!(
            "{at}.{word} is there, and this app's own code runs its parts"
        ));
    }
    let own = part_name(app, name);
    if own.len() > 63 {
        return Some(format!("{at}: the name {own} is longer than 63 letters"));
    }
    if let Some(d) = words(&r["dependsOn"]).find(|d| m["runs"].get(d).is_none()) {
        return Some(format!(
            "{at}.dependsOn names {d}, and the app has no such part"
        ));
    }
    if let Some(ready) = r.get("ready") {
        if !ready["port"]
            .as_i64()
            .is_some_and(|p| (1..=65535).contains(&p))
        {
            return Some(format!("{at}.ready.port is not a port"));
        }
        if ready["path"].as_str().is_some_and(|p| !path(p)) {
            return Some(format!("{at}.ready.path is not a path"));
        }
    }
    if r["arguments"].as_array().is_some_and(Vec::is_empty) {
        return Some(format!("{at}.arguments is empty. Leave it out"));
    }
    let seconds = r.get("stopSeconds").and_then(Value::as_i64);
    if seconds.is_some_and(|s| !(1..=120).contains(&s)) {
        return Some(format!("{at}.stopSeconds is not between 1 and 120"));
    }
    None
}

/// What a part answers a GET at, when it is ready.
pub fn path(p: &str) -> bool {
    p.starts_with('/')
        && p.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._~/?=&%-".contains(&b))
}

/// The `state` folders a part writes.
fn writes<'a>(m: &'a Value, r: &'a Value) -> Vec<&'a str> {
    let folder = |key: &'a str| {
        let x = &m["resources"][key];
        let usual = if x.get("owner").is_some() { "ro" } else { "rw" };
        let mode = x["mode"].as_str().unwrap_or(usual);
        (x["kind"] == "state" && mode == "rw").then(|| x["folder"].as_str().unwrap_or(key))
    };
    words(&r["mounts"]).filter_map(folder).collect()
}

/// Two parts that write one `state` folder, and are not the same program.
fn both_write(m: &Value) -> Option<String> {
    let runs = m["runs"].as_object()?;
    let image = |r: &Value| {
        let c = r["component"].as_str().unwrap_or_default();
        let pin = m["components"][c]["pin"].as_str();
        pin.unwrap_or(c).to_string()
    };
    let inside = |a: &str, b: &str| {
        a.strip_prefix(b)
            .is_some_and(|r| r.is_empty() || r.starts_with('/'))
    };
    for (a, x) in runs {
        for (b, y) in runs.iter().filter(|(b, _)| a < *b) {
            if image(x) == image(y) {
                continue;
            }
            let theirs = writes(m, y);
            let mut own = writes(m, x).into_iter();
            if let Some(f) = own.find(|f| theirs.iter().any(|t| inside(f, t) || inside(t, f))) {
                let folder = f.split('/').next().unwrap_or(f);
                return Some(format!(
                    "the parts {a} and {b} both write the folder {folder}. Only one may, or two of the same image"
                ));
            }
        }
    }
    None
}

/// Why the app's parts cannot run together. Its fields have their types.
pub(crate) fn refusal(m: &Value) -> Option<String> {
    let native = m.get("native").is_some();
    let app = m["id"].as_str()?;
    let runs = m["runs"].as_object()?;
    if !native && m["version"].as_i64().is_some_and(|v| v < 3) {
        if runs.len() > 1 {
            let names: Vec<&str> = runs.keys().map(String::as_str).collect();
            return Some(format!(
                "it has several parts ({}), and those are version 3 of the words. Say \"version\": 3",
                names.join(", ")
            ));
        }
        for (name, r) in runs {
            if let Some(word) = WORDS.iter().find(|w| r.get(**w).is_some()) {
                return Some(format!(
                    "runs.{name}.{word} is version 3 of the words. Say \"version\": 3"
                ));
            }
        }
    }
    if let Some(why) = runs.iter().find_map(|(name, r)| one(m, app, name, r)) {
        return Some(why);
    }
    let waits = runs
        .iter()
        .map(|(name, r)| (name.as_str(), words(&r["dependsOn"]).collect()));
    if let Some(why) = said(&circle(&waits.collect())) {
        return Some(why);
    }
    if native {
        return None;
    }
    both_write(m)
}
