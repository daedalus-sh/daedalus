//! What the computer's firewall lets in, as far as it can be read. A port a
//! program holds open is not reachable when the firewall stops it, and a rule
//! that cannot be read is never taken for one that does.

use std::net::IpAddr;

use super::ports::Socket;
use super::Reach;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Firewall {
    pub state: State,
    pub untold: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    /// Nothing says whether one is on.
    #[default]
    NotTold,
    Off,
    /// It lets in what a rule allows; the first rule that fits decides.
    On(Vec<Rule>),
    /// It lets everything in but what a rule stops.
    Except(Vec<Rule>),
}

/// Whom a rule is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum From {
    Anyone,
    Home,
    /// An address or a network, as the rule names it.
    Some(String),
}

/// One rule for what comes in; None fits everything.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub allow: bool,
    pub udp: Option<bool>,
    pub v6: Option<bool>,
    pub ports: Option<(u16, u16)>,
    pub from: From,
    /// The program's file name, in lower case.
    pub program: Option<String>,
    pub service: Option<String>,
}

impl Rule {
    pub fn allow() -> Self {
        Self {
            allow: true,
            udp: None,
            v6: None,
            ports: None,
            from: From::Anyone,
            program: None,
            service: None,
        }
    }

    fn fits(&self, s: &Socket, v6: bool) -> bool {
        let is = |rule: &Option<String>, has: &Option<String>| {
            rule.as_ref()
                .is_none_or(|r| has.as_ref().is_some_and(|h| h.eq_ignore_ascii_case(r)))
        };
        self.udp.is_none_or(|u| u == s.udp)
            && self.v6.is_none_or(|v| v == v6)
            && self.ports.is_none_or(|(a, b)| (a..=b).contains(&s.port))
            && is(&self.program, &s.by.program)
            && is(&self.service, &s.by.service)
    }
}

/// What the firewall makes of one open port.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    /// As far as the program itself opens it.
    AsOpened,
    /// The home network at most.
    Home,
    Stopped,
    /// Only for this address, network or way in.
    Only(String),
    NotTold,
}

impl Firewall {
    pub fn on(rules: Vec<Rule>) -> Self {
        Self {
            state: State::On(rules),
            untold: Vec::new(),
        }
    }

    pub fn verdict(&self, s: &Socket) -> Verdict {
        let (rules, otherwise) = match &self.state {
            State::NotTold => return Verdict::NotTold,
            State::Off => return Verdict::AsOpened,
            State::On(rules) => (rules, Verdict::Stopped),
            State::Except(rules) => (rules, Verdict::AsOpened),
        };
        let one = |v6: bool| {
            let mut only: Vec<String> = Vec::new();
            let mut otherwise = otherwise.clone();
            for rule in rules.iter().filter(|r| r.fits(s, v6)) {
                match (&rule.from, rule.allow) {
                    (From::Anyone, false) => {
                        otherwise = Verdict::Stopped;
                        break;
                    }
                    (From::Anyone, true) => return Verdict::AsOpened,
                    (From::Home, true) => return Verdict::Home,
                    (From::Some(who), true) if !only.contains(who) => only.push(who.clone()),
                    // Somebody is kept out, not everybody.
                    _ => {}
                }
            }
            if only.is_empty() {
                otherwise
            } else {
                Verdict::Only(super::listed(&only))
            }
        };
        // A port open to both kinds of address is as open as the wider one.
        let wide = |v: &Verdict| match v {
            Verdict::AsOpened => 3,
            Verdict::Home => 2,
            Verdict::Only(_) | Verdict::NotTold => 1,
            Verdict::Stopped => 0,
        };
        let (four, six) = (one(false), one(true));
        match s.at {
            Some(IpAddr::V4(_)) => four,
            Some(IpAddr::V6(_)) => six,
            None if wide(&six) > wide(&four) => six,
            None => four,
        }
    }
}

/// Whether an address or network (`192.168.1.0/24`) is a home's own.
pub fn private(net: &str) -> bool {
    match net.split('/').next().and_then(|a| a.parse().ok()) {
        Some(ip) => ports_scope(ip) == Some(Reach::Home),
        None => false,
    }
}

fn ports_scope(ip: IpAddr) -> Option<Reach> {
    match ip {
        IpAddr::V4(a) if a.is_private() || a.is_link_local() => Some(Reach::Home),
        IpAddr::V6(a) if a.is_unique_local() || a.is_unicast_link_local() => Some(Reach::Home),
        _ => None,
    }
}

/// ufw's own file (`/etc/ufw/user.rules`): before each rule a line for ufw,
/// `### tuple ### allow tcp 22 0.0.0.0/0 any 0.0.0.0/0 in`. The words are the
/// same in every language.
pub fn ufw(rules: &str, v6: bool) -> Vec<Rule> {
    let mut all = Vec::new();
    for line in rules.lines() {
        let Some(t) = line.strip_prefix("### tuple ### ") else {
            continue;
        };
        let t: Vec<&str> = t.split_whitespace().collect();
        let [action, proto, to, _dst, _from_port, from, rest @ ..] = t.as_slice() else {
            continue;
        };
        // A comment comes last, when there is one.
        let way = rest.iter().rev().find(|w| !w.starts_with("comment="));
        let way = way.copied().unwrap_or("in");
        if action.starts_with("route:") || way.starts_with("out") {
            continue;
        }
        let allow = action.starts_with("allow") || action.starts_with("limit");
        let from = match *from {
            "0.0.0.0/0" | "::/0" => match way.strip_prefix("in_") {
                Some(interface) => From::Some(interface.into()),
                None => From::Anyone,
            },
            net if private(net) && net.contains('/') => From::Home,
            net => From::Some(net.into()),
        };
        let udp = match *proto {
            "tcp" => Some(false),
            "udp" => Some(true),
            _ => None,
        };
        let mut push = |ports| {
            all.push(Rule {
                allow,
                udp,
                v6: Some(v6),
                ports,
                from: from.clone(),
                ..Rule::allow()
            })
        };
        if *to == "any" {
            push(None);
        }
        for p in to.split(',').filter_map(|p| range(p, ':')) {
            push(Some(p));
        }
    }
    all
}

/// `8080` or `6000:6007`.
pub fn range(s: &str, between: char) -> Option<(u16, u16)> {
    let (a, b) = s.split_once(between).unwrap_or((s, s));
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

/// One value of ufw's `KEY=value` files.
pub fn setting<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .filter_map(|l| l.trim().split_once('='))
        .find(|(k, _)| k.trim() == key)
        .map(|(_, v)| v.trim().trim_matches('"'))
}

/// The ports and services one of firewalld's files opens (a zone, or a
/// service): `<port protocol="tcp" port="22"/>`, `<service name="ssh"/>`.
pub struct Zone {
    pub ports: Vec<Rule>,
    pub services: Vec<String>,
    /// `target="ACCEPT"`: everything.
    pub all: bool,
    /// Rules of its own language, which are not read.
    pub rich: bool,
}

pub fn firewalld(xml: &str) -> Zone {
    let mut zone = Zone {
        ports: Vec::new(),
        services: Vec::new(),
        all: false,
        rich: false,
    };
    for tag in xml.split('<').skip(1) {
        let tag = tag.split('>').next().unwrap_or_default();
        let name = tag.split([' ', '/', '\n']).next().unwrap_or_default();
        match name {
            "zone" => zone.all = attribute(tag, "target") == Some("ACCEPT"),
            "rule" => zone.rich = true,
            // One service may be made of others.
            "include" => zone
                .services
                .extend(attribute(tag, "service").map(str::to_string)),
            "service" => zone
                .services
                .extend(attribute(tag, "name").map(str::to_string)),
            "port" => {
                let ports = attribute(tag, "port").and_then(|p| range(p, '-'));
                let udp = match attribute(tag, "protocol") {
                    Some("tcp") => Some(false),
                    Some("udp") => Some(true),
                    _ => continue,
                };
                if ports.is_some() {
                    zone.ports.push(Rule {
                        udp,
                        ports,
                        ..Rule::allow()
                    });
                }
            }
            _ => {}
        }
    }
    zone
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let after = tag.split_once(&format!(" {name}=\""))?.1;
    Some(after.split_once('"')?.0)
}

/// macOS: `socketfilterfw --getglobalstate --getblockall --listapps`. The
/// number is the state (0 off, 1 on, 2 everything stopped); an app's line is
/// followed by what is done with it.
pub fn macos(said: &str) -> Firewall {
    let number = said
        .split_once("State = ")
        .and_then(|(_, n)| n.chars().next()?.to_digit(10));
    let state = match number {
        Some(0) => State::Off,
        Some(2) => State::On(Vec::new()),
        // Later ones list the programs without saying what is done with each.
        Some(1) if said.contains("incoming connections") => {
            let mut stopped = Vec::new();
            let mut app = None;
            for line in said.lines() {
                let line = line.trim();
                if let Some((n, path)) = line.split_once(" : ") {
                    if n.trim().parse::<u32>().is_ok() {
                        app = Some(super::ports::app_of(path.trim()));
                    }
                } else if line.contains("Block incoming") {
                    if let Some(name) = app.take() {
                        stopped.push(Rule {
                            allow: false,
                            program: Some(name),
                            ..Rule::allow()
                        });
                    }
                }
            }
            State::Except(stopped)
        }
        _ => State::NotTold,
    };
    Firewall {
        untold: matches!(state, State::NotTold)
            .then_some(match number {
                Some(_) => "The firewall is on, and macOS did not say which programs it stops.",
                None => "macOS did not say what its firewall does.",
            })
            .map(String::from)
            .into_iter()
            .collect(),
        state,
    }
}

/// Windows: its firewall in the registry, `reg query …\FirewallPolicy /s`. A
/// rule is one value: `v2.32|Action=Allow|Active=TRUE|Dir=In|Protocol=6|
/// Profile=Private|LPort=22|App=…|Name=…|`.
pub fn windows(said: &str) -> Firewall {
    let on = said.lines().filter_map(|l| {
        let mut words = l.split_whitespace();
        (words.next()? == "EnableFirewall").then(|| words.nth(1))?
    });
    let on: Vec<bool> = on.map(|v| v != "0x0").collect();
    if on.is_empty() {
        return Firewall {
            state: State::NotTold,
            untold: vec!["Windows did not say what its firewall does.".into()],
        };
    }
    if on.iter().all(|on| !on) {
        return Firewall {
            state: State::Off,
            untold: Vec::new(),
        };
    }
    let (mut stop, mut allow) = (Vec::new(), Vec::new());
    for line in said.lines() {
        let Some((_, rule)) = line.split_once("|Action=") else {
            continue;
        };
        let rule = format!("Action={rule}");
        let fields: Vec<(&str, &str)> = rule.split('|').filter_map(|f| f.split_once('=')).collect();
        let of = |key: &str| fields.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
        if of("Active") != Some("TRUE") || of("Dir") != Some("In") {
            continue;
        }
        let udp = match of("Protocol") {
            Some("6") => Some(false),
            Some("17") => Some(true),
            None => None,
            _ => continue,
        };
        let program = of("App").filter(|a| *a != "System").map(|a| {
            let name = a.rsplit('\\').next().unwrap_or(a);
            name.to_lowercase()
        });
        let service = of("Svc").filter(|s| *s != "*").map(str::to_string);
        // Several of one key are several ports or networks.
        let mut ports: Vec<Option<(u16, u16)>> = Vec::new();
        let mut words = false;
        for (_, p) in fields.iter().filter(|(k, _)| k.starts_with("LPort")) {
            match range(p, '-') {
                Some(r) => ports.push(Some(r)),
                None => words = true,
            }
        }
        // `LPort=RPC`: a port chosen as it runs, known by its program alone.
        if words && (service.is_some() || program.is_some()) {
            ports.push(None);
        }
        if ports.is_empty() {
            if words {
                continue;
            }
            ports.push(None);
        }
        let nets: Vec<&str> = fields
            .iter()
            .filter(|(k, _)| k.starts_with("RA4") || k.starts_with("RA6"))
            .map(|(_, v)| *v)
            .collect();
        let from = match nets.first() {
            None => From::Anyone,
            Some(_) if nets.iter().all(|n| *n == "LocalSubnet" || private(n)) => From::Home,
            Some(one) => From::Some(one.to_string()),
        };
        let to = if of("Action") == Some("Allow") {
            &mut allow
        } else {
            &mut stop
        };
        for ports in ports {
            to.push(Rule {
                allow: of("Action") == Some("Allow"),
                udp,
                ports,
                from: from.clone(),
                program: program.clone(),
                service: service.clone(),
                ..Rule::allow()
            });
        }
    }
    // A rule that stops wins over one that allows.
    stop.append(&mut allow);
    Firewall {
        state: State::On(stop),
        untold: if on.iter().any(|on| !on) {
            vec!["The firewall is off for some kinds of network, and Windows did not say which this one is.".into()]
        } else {
            Vec::new()
        },
    }
}
