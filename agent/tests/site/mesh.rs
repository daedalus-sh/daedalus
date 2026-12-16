//! Executable design cases. The authority record survives restoring Git.
//! No protocol definitions or connections to real machines.
use super::{Inventory, HOST, PC};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Platform {
    Nix,
    Mac,
    NodeOnly,
}

struct Authority {
    site: &'static str,
    epoch: u64,
    writer: Option<Platform>,
}

impl Authority {
    fn start(&mut self, target: Platform, fenced: bool, expected: u64) -> bool {
        if target == Platform::NodeOnly
            || self.writer.is_some()
            || !fenced
            || expected != self.epoch
        {
            return false;
        }
        self.epoch += 1;
        self.writer = Some(target);
        true
    }
    fn accepts(&self, invitation: (&str, u64)) -> bool {
        self.writer.is_some() && invitation == (self.site, self.epoch)
    }
}

#[test]
fn transfer_requires_positive_fencing_and_survives_git_restore() {
    use Platform::*;
    let mut authority = Authority {
        site: "home",
        epoch: 0,
        writer: None,
    };
    assert!(!authority.start(NodeOnly, true, 0));
    assert!(authority.start(Nix, true, 0));
    let invitation = ("home", 1);
    assert!(authority.accepts(invitation));
    assert!(!authority.accepts(("other", 1)));
    let git = Inventory::read(Some(HOST), &["server", "pc-a"])
        .unwrap()
        .json();
    assert!(!authority.start(Mac, true, 1));
    authority.writer = None;
    assert!(!authority.accepts(invitation));
    assert!(!authority.start(Mac, false, 1));
    assert!(authority.start(Mac, true, 1));
    assert!(!authority.accepts(invitation));
    assert!(!authority.start(Nix, true, 1));
    let restored = Inventory::read(Some(&git), &["server", "pc-a"]).unwrap();
    assert_eq!(restored.bindings["personal-chat"].machine, "pc-a");
    authority.writer = None;
    assert!(!authority.start(Nix, true, 1));
    assert!(authority.start(Nix, true, 2));
    assert_eq!(authority.epoch, 3);
}

#[test]
fn joining_is_independent_of_controller_eligibility() {
    let mut mac = Inventory::read(Some(PC), &["pc-a"]).unwrap();
    assert_eq!(mac.nodes.len(), 1);
    let local =
        Inventory::read(Some(&HOST.replace("linux", "macos")), &["server", "pc-a"]).unwrap();
    for (id, node) in local.nodes {
        let duplicate = id == "pc-a";
        let old = mac.nodes.len();
        mac.nodes.entry(id).or_insert(node);
        assert_eq!(mac.nodes.len() == old, duplicate);
    }
    assert_eq!(mac.bindings["personal-chat"].machine, "pc-a");
}

#[test]
fn preflight_partitions_changes_before_dispatch() {
    let plan = |target, native, publication, image, address| {
        if native && target != Platform::Nix {
            return None;
        }
        Some([address, image, publication || address])
    };
    assert_eq!(
        plan(Platform::Mac, false, true, false, false),
        Some([false, false, true])
    );
    assert_eq!(
        plan(Platform::Nix, true, false, true, false),
        Some([false, true, false])
    );
    assert_eq!(
        plan(Platform::Mac, false, false, false, true),
        Some([true, false, true])
    );
    assert_eq!(plan(Platform::Mac, true, true, true, true), None);
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Origin {
    Local,
    Mediated,
    Unknown,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Path {
    Direct,
    Gateway,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Stop {
    Expired,
    Stale,
    Denied,
    Unreachable,
    AlreadySent,
}
#[derive(Clone, Copy)]
struct Session {
    peer: &'static str,
    revision: u64,
    caller: &'static str,
    origin: Origin,
    exact: bool,
    consent: bool,
    offline: bool,
    writer: bool,
    gateway: Option<bool>,
    now: Option<u64>,
    epoch: u64,
    awake: bool,
}
impl Session {
    fn route(&self, site: &Inventory, operation: &str) -> Result<Path, Stop> {
        let binding = &site.bindings["personal-chat"];
        if self.epoch != 2
            || self.revision != binding.revision
            || self.peer != binding.machine
            || self.now.is_none()
        {
            return Err(Stop::Stale);
        }
        if self.now.unwrap() >= 10 {
            return Err(Stop::Expired);
        }
        if !self.consent
            || self.caller != "client"
            || operation != "infer"
            || (!self.writer && !self.offline)
            || (self.exact && self.origin != Origin::Local)
        {
            return Err(Stop::Denied);
        }
        if !self.awake || self.gateway == Some(false) {
            return Err(Stop::Unreachable);
        }
        Ok(if self.gateway.is_some() {
            Path::Gateway
        } else {
            Path::Direct
        })
    }
}
#[derive(Default)]
struct Provider {
    sent: bool,
    cancelled: bool,
}
impl Provider {
    fn dispatch(&mut self, s: &Session, site: &Inventory) -> Result<Path, Stop> {
        let path = s.route(site, "infer")?;
        if self.sent {
            return Err(Stop::AlreadySent);
        }
        self.sent = true;
        Ok(path)
    }
    fn next(&mut self, s: &Session, site: &Inventory, cancel: bool) -> bool {
        self.cancelled |= cancel || s.route(site, "infer").is_err();
        self.sent && !self.cancelled
    }
}

#[test]
fn private_stream_is_bound_to_identity_policy_and_time() {
    use Stop::*;
    let site = Inventory::read(Some(PC), &["pc-a"]).unwrap();
    let s = Session {
        peer: "pc-a",
        revision: 7,
        caller: "client",
        origin: Origin::Local,
        exact: true,
        consent: true,
        offline: true,
        writer: false,
        gateway: None,
        now: Some(7),
        epoch: 2,
        awake: true,
    };
    let route = |v: Session| v.route(&site, "infer");
    assert_eq!(route(s), Ok(Path::Direct));
    assert_eq!(s.route(&site, "admin"), Err(Denied));
    assert_eq!(
        route(Session {
            gateway: Some(true),
            ..s
        }),
        Ok(Path::Gateway)
    );
    assert_eq!(route(Session { awake: false, ..s }), Err(Unreachable));
    assert_eq!(route(s), Ok(Path::Direct));
    for origin in [Origin::Mediated, Origin::Unknown] {
        assert_eq!(route(Session { origin, ..s }), Err(Denied));
        assert!(route(Session {
            origin,
            exact: false,
            ..s
        })
        .is_ok());
    }
    for (change, error) in [
        (
            Session {
                gateway: Some(false),
                ..s
            },
            Unreachable,
        ),
        (Session { peer: "pc-b", ..s }, Stale),
        (Session { revision: 6, ..s }, Stale),
        (Session { epoch: 1, ..s }, Stale),
        (Session { now: None, ..s }, Stale),
        (Session { now: Some(10), ..s }, Expired),
        (
            Session {
                offline: false,
                ..s
            },
            Denied,
        ),
        (
            Session {
                consent: false,
                ..s
            },
            Denied,
        ),
        (
            Session {
                caller: "other",
                ..s
            },
            Denied,
        ),
    ] {
        let mut provider = Provider::default();
        assert_eq!(provider.dispatch(&s, &site), Ok(Path::Direct));
        assert_eq!(provider.dispatch(&s, &site), Err(AlreadySent));
        assert!(provider.next(&s, &site, false));
        assert_eq!(route(change), Err(error));
        assert!(!provider.next(&change, &site, false));
        assert!(!provider.next(&s, &site, false));
    }
    let mut provider = Provider::default();
    provider.dispatch(&s, &site).unwrap();
    assert!(!provider.next(&s, &site, true));
    assert!(provider.cancelled);
}

#[cfg(feature = "controller")]
#[test]
fn role_selection_keeps_join_independent_of_site_ownership() {
    use daedalus_controller_core::{Roles, Supervisor, Updater};
    for platform in [Platform::Nix, Platform::Mac, Platform::NodeOnly] {
        let eligible = platform != Platform::NodeOnly;
        let managed = platform == Platform::Nix;
        let join = Roles::Node.plan(eligible, managed).unwrap();
        assert!(join.join && !join.create);
        let controller = Roles::Controller.plan(eligible, managed);
        let combined = Roles::Both.plan(eligible, managed);
        if !eligible {
            assert!(controller.is_none() && combined.is_none());
            continue;
        }
        let controller = controller.unwrap();
        let combined = combined.unwrap();
        assert!(controller.create && !controller.join);
        assert!(combined.create && combined.join);
        assert_eq!(combined.local_supervisor, Supervisor::Node);
        assert_eq!(controller.local_supervisor, Supervisor::Controller);
        assert_eq!(controller.updater, combined.updater);
        assert_eq!(combined.updater == Updater::Host, managed);
    }
}
