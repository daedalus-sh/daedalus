//! Remote login (SSH): whether it is on, on which port, and how somebody signs
//! in, from sshd's own settings. Never a key, nor the names of files with one.

use super::owner::By;
use super::ports::Ports;
use super::{Known, Part, Reach, Thing, Whose};

/// What sshd's settings say; what they do not, sshd decides itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    /// None: there are no settings to read, or they could not be read.
    pub config: Option<Config>,
    pub untold: Vec<String>,
    /// The service it is on this system.
    pub by: By,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub ports: Vec<u16>,
    pub password: Option<bool>,
    pub questions: Option<bool>,
    pub root: Option<String>,
    /// Who alone may sign in.
    pub only: Vec<String>,
    /// Some people or places have rules of their own.
    pub matches: bool,
}

impl Config {
    /// sshd's settings in the order it reads them: the first word on a thing
    /// counts. `include` brings the text behind an `Include` line.
    pub fn parse(text: &str, include: &dyn Fn(&str) -> Vec<String>) -> Self {
        let mut c = Self::default();
        c.read(text, include, 0);
        c
    }

    fn read(&mut self, text: &str, include: &dyn Fn(&str) -> Vec<String>, deep: u8) {
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or_default().trim();
            let Some((key, value)) = line.split_once([' ', '\t', '=']) else {
                continue;
            };
            let value = value.trim_matches([' ', '\t', '=', '"']);
            let yes = || Some(value.eq_ignore_ascii_case("yes"));
            match key.to_ascii_lowercase().as_str() {
                // The rest is for some alone.
                "match" => {
                    self.matches = true;
                    return;
                }
                "include" if deep < 4 => {
                    for path in value.split_whitespace() {
                        for more in include(path) {
                            self.read(&more, include, deep + 1);
                        }
                    }
                }
                "port" => self.ports.extend(value.parse::<u16>().ok()),
                "passwordauthentication" if self.password.is_none() => self.password = yes(),
                "kbdinteractiveauthentication" | "challengeresponseauthentication"
                    if self.questions.is_none() =>
                {
                    self.questions = yes()
                }
                "permitrootlogin" if self.root.is_none() => {
                    self.root = Some(value.to_ascii_lowercase())
                }
                "allowusers" => self
                    .only
                    .extend(value.split_whitespace().map(str::to_string)),
                _ => {}
            }
        }
    }
}

pub fn part(found: &Settings, ports: &Ports, known: &Known) -> Part {
    let mut untold = found.untold.clone();
    let config = found.config.clone().unwrap_or_default();
    let numbers = if config.ports.is_empty() {
        vec![22]
    } else {
        config.ports.clone()
    };
    let open: Vec<(u16, Reach)> = numbers
        .iter()
        .filter_map(|p| Some((*p, ports.tcp(*p)?)))
        .collect();
    let mut thing = Thing {
        what: "Remote login (SSH)".into(),
        notes: Vec::new(),
        reach: None,
        whose: known
            .site
            .as_ref()
            .and_then(|s| s.setting("ssh"))
            .unwrap_or_else(|| known.whose(&found.by)),
        wrong: None,
    };
    if open.is_empty() {
        if ports.told {
            thing.notes.push("Off".into());
        } else {
            untold.push("Whether it is on is not known, because the open ports are not.".into());
        }
        if found.config.is_none() {
            thing.whose = Whose {
                name: None,
                ..thing.whose
            };
        }
    } else {
        thing.reach = open.iter().map(|(_, r)| *r).reduce(Reach::wider);
        let on: Vec<String> = open.iter().map(|(p, _)| p.to_string()).collect();
        let word = if on.len() == 1 { "Port" } else { "Ports" };
        thing
            .notes
            .push(format!("On, {word} {}", super::listed(&on)).replace("On, P", "On, p"));
        if found.config.is_some() {
            // Not said means yes, for both.
            let password = config.password.unwrap_or(true) || config.questions.unwrap_or(true);
            thing.notes.push(
                if password {
                    "A password is enough to sign in"
                } else {
                    "Signs in with a key alone"
                }
                .into(),
            );
            thing.notes.push(
                match config.root.as_deref() {
                    Some("yes") => "root may sign in",
                    Some("no") => "root may not sign in",
                    _ => "root may sign in with a key",
                }
                .into(),
            );
            if !config.only.is_empty() {
                let who = super::listed(&config.only);
                thing.notes.push(format!("Only for {who}"));
            }
        }
    }
    if config.matches {
        untold.push(
            "Its settings have rules for some people or places alone, which are not shown.".into(),
        );
    }
    Part {
        id: "ssh".into(),
        name: "SSH".into(),
        things: vec![thing],
        more: 0,
        untold,
    }
}
