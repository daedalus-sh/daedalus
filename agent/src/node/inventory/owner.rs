//! Whose a thing is. That it is Daedalus's is only ever said of what Daedalus
//! knows it made: what this very process holds, the services its installer
//! registers under names of their own, and, on the server, what the site says
//! of each service (nix/lib/manifest/ownership.nix).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::firewall::{Firewall, From, Rule, State};

#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "MadeBy"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Owner {
    /// Another program, or somebody by hand.
    Other,
    Daedalus,
    System,
    #[serde(other)]
    Unknown,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Whose {
    pub by: Owner,
    /// The program or service; for Daedalus, what it is there for.
    pub name: Option<String>,
}

impl Whose {
    pub fn unknown() -> Self {
        Self {
            by: Owner::Unknown,
            name: None,
        }
    }
    pub fn system(name: impl Into<String>) -> Self {
        Self {
            by: Owner::System,
            name: Some(name.into()),
        }
    }
    pub fn other(name: impl Into<String>) -> Self {
        Self {
            by: Owner::Other,
            name: Some(name.into()),
        }
    }
    pub fn daedalus(name: Option<String>) -> Self {
        Self {
            by: Owner::Daedalus,
            name,
        }
    }
}

/// The program behind a thing, as far as the system says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct By {
    pub pid: Option<u32>,
    pub program: Option<String>,
    /// The service it runs as: a systemd unit, a launchd job, a Windows
    /// service.
    pub service: Option<String>,
    /// The systemd unit that starts it, when that is not the service.
    pub unit: Option<String>,
    pub container: Option<Container>,
    /// The system itself says it is a part of it.
    pub system: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Container {
    pub id: String,
    pub name: Option<String>,
}

/// What Daedalus knows it made here.
#[derive(Default)]
pub struct Known {
    /// This process.
    pub pid: Option<u32>,
    /// The services the installer registers.
    pub services: Vec<String>,
    /// On the server, what its site says.
    pub site: Option<Site>,
}

impl Known {
    /// A computer with the agent.
    pub fn here() -> Self {
        Self {
            pid: Some(std::process::id()),
            services: crate::os::inventory::OURS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            site: None,
        }
    }

    /// The server: what its site made, from the facts in `dir`.
    #[cfg(feature = "controller")]
    pub fn server(dir: Option<&std::path::Path>) -> Self {
        Self {
            pid: Some(std::process::id()),
            services: Vec::new(),
            site: dir.and_then(Site::read),
        }
    }

    pub fn whose(&self, by: &By) -> Whose {
        let service = by.service.as_deref();
        if let Some(site) = &self.site {
            let container = by.container.as_ref().and_then(|c| c.name.as_deref());
            let made = service.and_then(|s| site.service(s));
            let made = made.or_else(|| site.starter(by.unit.as_deref()?));
            if let Some(w) = made.or_else(|| container.and_then(|c| site.container(c))) {
                return w;
            }
        }
        if (by.pid.is_some() && by.pid == self.pid)
            || service.is_some_and(|s| self.services.iter().any(|o| o == s))
        {
            return Whose::daedalus(None);
        }
        let name = match (&by.container, service, &by.program) {
            (Some(c), ..) => Some(match &c.name {
                Some(name) => format!("{name} (container)"),
                None => format!("container {}", c.id.chars().take(12).collect::<String>()),
            }),
            (None, Some(s), _) => Some(stem(s).to_string()),
            (None, None, Some(p)) => Some(p.clone()),
            (None, None, None) => None,
        };
        match name {
            Some(name) if by.system => Whose::system(name),
            Some(name) => Whose::other(name),
            None => Whose::unknown(),
        }
    }
}

/// `sshd.service` as people say it.
pub fn stem(unit: &str) -> &str {
    ["service", "socket", "timer", "path"]
        .iter()
        .find_map(|kind| unit.strip_suffix(kind)?.strip_suffix('.'))
        .unwrap_or(unit)
}

/// A part of the system by the name it runs under.
fn called(whose: Whose, name: &str) -> Whose {
    match (whose.by, &whose.name) {
        (Owner::System, None) => Whose::system(name),
        _ => whose,
    }
}

/// The server's site: who declared each service, container and setting.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Site {
    units: BTreeMap<String, String>,
    /// What starts a service, by its whole name (`backup.timer`).
    starters: BTreeMap<String, String>,
    containers: BTreeMap<String, String>,
    names: BTreeMap<String, String>,
    /// `dns`, `ssh`, `smb`, `nfs`: who decides it; `host` for the site's own
    /// configuration.
    settings: BTreeMap<String, String>,
    firewall: Option<Doors>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Doors {
    on: bool,
    /// Rules beside the ones here.
    extra: bool,
    open: Vec<Door>,
}

/// One opening: a port or a range, on every way in or on one.
#[derive(Clone, Debug, Deserialize)]
struct Door {
    udp: bool,
    from: u16,
    to: u16,
    interface: Option<String>,
    /// That way in is the home network.
    #[serde(default)]
    home: bool,
}

impl Site {
    #[cfg(feature = "controller")]
    fn read(dir: &std::path::Path) -> Option<Self> {
        #[derive(Deserialize)]
        struct Export {
            data: Site,
        }
        let text = std::fs::read(dir.join("ownership.json")).ok()?;
        Some(serde_json::from_slice::<Export>(&text).ok()?.data)
    }

    fn named(&self, owner: &str) -> Option<Whose> {
        Some(match owner.split_once(':') {
            Some((_, id)) => {
                let name = self.names.get(id).cloned();
                Whose::daedalus(Some(name.unwrap_or_else(|| id.into())))
            }
            None if owner == "daedalus" => Whose::daedalus(None),
            None if owner == "os" => Whose {
                by: Owner::System,
                name: None,
            },
            _ => return None,
        })
    }

    /// A service by its name; one of many made from a template is its
    /// template's.
    fn service(&self, unit: &str) -> Option<Whose> {
        let name = stem(unit);
        let of = |n: &str| self.units.get(n).and_then(|o| self.named(o));
        let whose = of(name).or_else(|| of(&format!("{}@", name.split_once('@')?.0)))?;
        Some(called(whose, name))
    }

    fn starter(&self, unit: &str) -> Option<Whose> {
        let whose = self.starters.get(unit).and_then(|o| self.named(o))?;
        Some(called(whose, stem(unit)))
    }

    fn container(&self, name: &str) -> Option<Whose> {
        self.containers.get(name).and_then(|o| self.named(o))
    }

    /// Who decides a setting of the system.
    pub fn setting(&self, id: &str) -> Option<Whose> {
        let owner = self.settings.get(id)?;
        if owner == "host" {
            return Some(Whose::other("This server's own configuration"));
        }
        self.named(owner)
    }

    pub fn firewall(&self) -> Option<Firewall> {
        let d = self.firewall.as_ref()?;
        let rules = d.open.iter().map(|o| Rule {
            udp: Some(o.udp),
            ports: Some((o.from, o.to)),
            from: match &o.interface {
                None => From::Anyone,
                Some(_) if o.home => From::Home,
                Some(i) => From::Some(i.clone()),
            },
            ..Rule::allow()
        });
        Some(Firewall {
            state: if d.on {
                State::On(rules.collect())
            } else {
                State::Off
            },
            untold: d
                .extra
                .then_some("The firewall also has other rules, which are not looked at.")
                .map(Into::into)
                .into_iter()
                .collect(),
        })
    }
}
