//! The list: the site's `tools.json`. Which tool, which version with its
//! fingerprints, on which computers. The home writes it; each computer gets
//! its own lines of it (`of`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::file::Print;
use crate::version;

pub const SCHEMA: u32 = 1;

/// The home's own line under `computers`: it has no id of its own there.
pub const HOME: &str = "home";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct List {
    pub schema_version: u32,
    pub tools: BTreeMap<String, Entry>,
}

impl Default for List {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA,
            tools: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    #[serde(flatten)]
    pub now: Release,
    /// The one before, to go back to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Release>,
    /// The computers that have it, by id (`HOME` for the home).
    pub computers: BTreeMap<String, Mode>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    pub builds: BTreeMap<String, Print>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// Put there where the tool is not there yet.
    #[default]
    Install,
    /// A person handed over the copy that was there.
    TakeOver,
}

/// One change to the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Change {
    /// Each tool to that version, everywhere it is.
    Update { tools: BTreeMap<String, String> },
    /// The tool back to the version before, everywhere it is.
    Back { tool: String },
    /// The tool on one more computer; `version` where the list has none.
    Add {
        tool: String,
        computer: String,
        #[serde(default)]
        mode: Mode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
    },
    /// The tool no longer looked after on that computer.
    Remove { tool: String, computer: String },
}

/// What a computer is told of one tool.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    pub tool: String,
    #[serde(flatten)]
    pub release: Release,
    pub mode: Mode,
}

/// A computer's id as `computers` has it.
pub fn valid_computer(id: &str) -> bool {
    id == HOME || (id.len() == 16 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

impl Release {
    pub fn check(&self) -> Result<(), String> {
        if !version::valid(&self.version) {
            return Err(format!("{:?} is not a version", self.version));
        }
        self.builds.values().try_for_each(|p| p.check().map(|_| ()))
    }
}

impl List {
    pub fn read(text: &[u8]) -> Result<Self, String> {
        let list: Self = serde_json::from_slice(text).map_err(|e| format!("tools.json: {e}"))?;
        list.check()?;
        Ok(list)
    }

    pub fn check(&self) -> Result<(), String> {
        if self.schema_version != SCHEMA {
            return Err(format!("tools.json has format {}", self.schema_version));
        }
        for (id, e) in &self.tools {
            let at = |m: String| format!("{id}: {m}");
            if crate::find(id).is_none() {
                return Err(at("there is no file for this tool".into()));
            }
            e.now.check().map_err(at)?;
            if let Some(b) = &e.before {
                b.check().map_err(at)?;
            }
            if let Some(c) = e.computers.keys().find(|c| !valid_computer(c)) {
                return Err(at(format!("{c:?} is not a computer")));
            }
        }
        Ok(())
    }

    pub fn write(&self) -> Vec<u8> {
        let mut out = serde_json::to_vec_pretty(self).unwrap_or_default();
        out.push(b'\n');
        out
    }

    /// The computer's own lines.
    pub fn of(&self, computer: &str) -> Vec<Wanted> {
        let mine = |(id, e): (&String, &Entry)| {
            Some(Wanted {
                tool: id.clone(),
                mode: *e.computers.get(computer)?,
                release: e.now.clone(),
            })
        };
        self.tools.iter().filter_map(mine).collect()
    }

    /// The versions a change needs that the list does not hold, by tool:
    /// looked up at the makers before `change`.
    pub fn needs(&self, change: &Change) -> BTreeMap<String, String> {
        match change {
            Change::Update { tools } => tools
                .iter()
                .filter(|(id, v)| self.tools.get(*id).is_none_or(|e| e.now.version != **v))
                .map(|(id, v)| (id.clone(), v.clone()))
                .collect(),
            Change::Add {
                tool,
                version: Some(v),
                ..
            } if !self.tools.contains_key(tool) => [(tool.clone(), v.clone())].into(),
            _ => BTreeMap::new(),
        }
    }

    /// The list after `change`, with what `needs` asked for in `found`.
    pub fn changed(
        &self,
        change: &Change,
        found: &BTreeMap<String, Release>,
    ) -> Result<Self, String> {
        let mut next = self.clone();
        let entry = |list: &Self, id: &str| {
            list.tools
                .get(id)
                .cloned()
                .ok_or_else(|| format!("{id} is not on the list"))
        };
        match change {
            Change::Update { tools } => {
                for id in tools.keys() {
                    let e = entry(&next, id)?;
                    if let Some(r) = found.get(id) {
                        let moved = Entry {
                            before: Some(e.now),
                            now: r.clone(),
                            computers: e.computers,
                        };
                        next.tools.insert(id.clone(), moved);
                    }
                }
            }
            Change::Back { tool } => {
                let e = entry(&next, tool)?;
                let before = e
                    .before
                    .ok_or_else(|| format!("{tool} has no version before this one"))?;
                let back = Entry {
                    now: before,
                    before: Some(e.now),
                    computers: e.computers,
                };
                next.tools.insert(tool.clone(), back);
            }
            Change::Add {
                tool,
                computer,
                mode,
                ..
            } => {
                let mut e = match next.tools.get(tool) {
                    Some(e) => e.clone(),
                    None => Entry {
                        now: found
                            .get(tool)
                            .cloned()
                            .ok_or_else(|| format!("no version of {tool} was named"))?,
                        before: None,
                        computers: BTreeMap::new(),
                    },
                };
                e.computers.insert(computer.clone(), *mode);
                next.tools.insert(tool.clone(), e);
            }
            Change::Remove { tool, computer } => {
                let mut e = entry(&next, tool)?;
                e.computers.remove(computer);
                if e.computers.is_empty() {
                    next.tools.remove(tool);
                } else {
                    next.tools.insert(tool.clone(), e);
                }
            }
        }
        next.check()?;
        Ok(next)
    }

    /// Whether the home itself runs something else after this change: only
    /// then does its system have to be built again.
    pub fn home_differs(&self, next: &Self) -> bool {
        self.of(HOME) != next.of(HOME)
    }
}

/// The change in a few words, for the commit and the screen.
pub fn words(change: &Change) -> String {
    let name = |id: &str| crate::find(id).map_or(id.to_string(), |t| t.name.clone());
    match change {
        Change::Update { tools } => tools
            .iter()
            .map(|(id, v)| format!("{} {v}", name(id)))
            .collect::<Vec<_>>()
            .join(", "),
        Change::Back { tool } => format!("{} back to the version before", name(tool)),
        Change::Add { tool, .. } => format!("{} on one more computer", name(tool)),
        Change::Remove { tool, .. } => format!("{} on one computer less", name(tool)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: &str = "07122fc9eb01b748";

    fn release(v: &str) -> Release {
        Release {
            version: v.into(),
            builds: [(
                "linux-x64".to_string(),
                Print {
                    sha256: "ab".repeat(32),
                    size: 10,
                },
            )]
            .into(),
        }
    }
    fn found(v: &str) -> BTreeMap<String, Release> {
        [("codex".to_string(), release(v))].into()
    }
    fn add(computer: &str, mode: Mode) -> Change {
        Change::Add {
            tool: "codex".into(),
            computer: computer.into(),
            mode,
            version: Some("1.0.0".into()),
        }
    }
    fn update(v: &str) -> Change {
        Change::Update {
            tools: [("codex".to_string(), v.to_string())].into(),
        }
    }

    #[test]
    fn a_tool_is_added_moved_and_taken_back_everywhere_at_once() {
        let empty = List::default();
        let first = add(HOME, Mode::Install);
        assert_eq!(empty.needs(&first)["codex"], "1.0.0");
        let list = empty.changed(&first, &found("1.0.0")).unwrap();
        assert!(empty.home_differs(&list));
        // On the list already: nothing to look up, and the home is untouched.
        let second = add(MAC, Mode::TakeOver);
        assert!(list.needs(&second).is_empty());
        let both = list.changed(&second, &BTreeMap::new()).unwrap();
        assert!(!list.home_differs(&both));
        assert_eq!(both.of(MAC)[0].mode, Mode::TakeOver);

        assert!(both.needs(&update("1.0.0")).is_empty());
        let moved = both.changed(&update("1.1.0"), &found("1.1.0")).unwrap();
        for c in [HOME, MAC] {
            assert_eq!(moved.of(c)[0].release.version, "1.1.0");
        }
        let back = Change::Back {
            tool: "codex".into(),
        };
        let old = moved.changed(&back, &BTreeMap::new()).unwrap();
        assert_eq!(old.of(MAC)[0].release, release("1.0.0"));
        // And forward again.
        let new = old.changed(&back, &BTreeMap::new()).unwrap();
        assert_eq!(new, moved);
        assert!(both.changed(&back, &BTreeMap::new()).is_err());
        assert_eq!(List::read(&moved.write()).unwrap(), moved);
    }

    #[test]
    fn a_computer_taken_off_loses_only_its_line() {
        let list = List::default()
            .changed(&add(HOME, Mode::Install), &found("1.0.0"))
            .unwrap()
            .changed(&add(MAC, Mode::Install), &BTreeMap::new())
            .unwrap();
        let off = |c: &str| Change::Remove {
            tool: "codex".into(),
            computer: c.into(),
        };
        let one = list.changed(&off(MAC), &BTreeMap::new()).unwrap();
        assert!(one.of(MAC).is_empty() && one.of(HOME).len() == 1);
        let none = one.changed(&off(HOME), &BTreeMap::new()).unwrap();
        assert!(none.tools.is_empty());
    }

    #[test]
    fn a_list_that_is_wrong_is_not_read() {
        let good = String::from_utf8(
            List::default()
                .changed(&add(MAC, Mode::Install), &found("1.0.0"))
                .unwrap()
                .write(),
        )
        .unwrap();
        assert!(List::read(good.as_bytes()).is_ok());
        for (from, to) in [
            ("\"codex\"", "\"unknown\""),
            ("1.0.0", "../1.0.0"),
            (MAC, "my mac"),
            (&"ab".repeat(32), "ab"),
            ("\"schemaVersion\": 1", "\"schemaVersion\": 2"),
            ("\"install\"", "\"replace\""),
        ] {
            assert!(good.contains(from), "{from}");
            assert!(
                List::read(good.replace(from, to).as_bytes()).is_err(),
                "{to}"
            );
        }
    }
}
