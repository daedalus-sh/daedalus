use super::*;
use crate::core::facts::Facts;
use crate::core::role::Role;
use crate::core::state::State;
use crate::link::wire::Policy;
use std::path::PathBuf;

const PIN: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const OTHER: &str = "2222222222222222222222222222222222222222222222222222222222222222";

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("permit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn config(&self) -> PathBuf {
        self.0.join("config.toml")
    }

    /// A config.toml as an agent of 0.46 left it.
    fn old(&self, allow: &str) -> PathBuf {
        let p = self.config();
        std::fs::write(
            &p,
            format!("# mine\nlog_level = \"info\"\ncontroller_pin = \"{PIN}\"\n{allow}"),
        )
        .unwrap();
        p
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn pinned(pin: &str) -> Config {
    Config {
        settings_key: Some(pin.into()),
        ..Config::default()
    }
}

fn settled(p: &Path, joined: bool, apps: bool) -> Allow {
    settle(&config::load_at(p).unwrap(), p, joined, apps)
}

fn refuses_all(a: &Allow) -> bool {
    Entry::all().all(|e| !a.permits(e))
}

fn shared() -> Shared {
    Shared::new(
        Role::plain(),
        Facts::default(),
        State::default(),
        Policy::default(),
        crate::util::Shutdown::new(),
    )
}

#[test]
fn a_new_install_allows_nothing_even_once_it_joined() {
    let d = Dir::new("new");
    let p = d.config();
    config::write_link_config_at(&p, &Config::default()).unwrap();
    assert!(refuses_all(&settled(&p, false, false)));
    // It pairs, is approved, starts again: still nothing.
    config::write_link_config_at(&p, &pinned(PIN)).unwrap();
    assert!(refuses_all(&settled(&p, true, true)));
    // Installed with the pin at once.
    let q = d.0.join("two.toml");
    config::write_link_config_at(&q, &pinned(PIN)).unwrap();
    assert!(refuses_all(&settled(&q, true, true)));
}

/// The Mac and the PC joined today have no `allow`: what they did is written
/// down, name by name, and the rest of the file stays. (The iPhone and the
/// Watch run no agent: controller/link/tests.rs.)
#[test]
fn a_joined_machine_keeps_what_it_did_written_down() {
    for (name, apps) in [("mac", false), ("linux", true), ("pc", false)] {
        let d = Dir::new(name);
        let p = d.old("");
        let a = settled(&p, true, apps);
        for e in Entry::all() {
            // What it never did waits for its owner.
            let did = e != Entry::Inventory && (e != Entry::Apps || apps);
            assert_eq!(a.permits(e), did, "{name}: {e}");
        }
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.starts_with("# mine\n"), "{text}");
        let cfg = config::load_at(&p).unwrap();
        assert_eq!(cfg.allow_version, ALLOW_VERSION);
        assert_eq!(cfg.settings_key.as_deref(), Some(PIN));
        // Settled for good: the switch of the apps no longer decides.
        assert_eq!(settled(&p, true, !apps), a);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), text);
    }
}

#[test]
fn a_joined_machine_with_a_list_keeps_that_list() {
    let d = Dir::new("list");
    let p = d.old("allow = [\"runners\", \"later\"]\n");
    let a = settled(&p, true, false);
    assert_eq!(
        a.entries().unwrap(),
        [Entry::State, Entry::Awake, Entry::Updates, Entry::Runners]
    );
    assert_eq!(a.unknown(), ["later"]);
}

#[test]
fn an_old_file_that_never_joined_allows_nothing() {
    let d = Dir::new("never");
    let p = d.old("");
    assert!(refuses_all(&settled(&p, false, false)));
    // One without a pin, paired before its service ever settled it.
    let q = d.0.join("two.toml");
    std::fs::write(&q, "log_level = \"info\"\n").unwrap();
    config::write_link_config_at(&q, &pinned(PIN)).unwrap();
    assert!(refuses_all(&settled(&q, true, false)));
}

#[test]
fn the_list_is_the_controllers_it_was_given_to() {
    let d = Dir::new("other");
    let p = d.config();
    config::write_link_config_at(&p, &pinned(PIN)).unwrap();
    set_at(&p, Entry::Runners, true).unwrap();
    let on = |p: &Path| config::load_at(p).unwrap().allow().permits(Entry::Runners);
    // An install again, and a rotated key: kept.
    config::write_link_config_at(&p, &pinned(PIN)).unwrap();
    assert!(on(&p));
    config::set_settings_key_at(&p, OTHER).unwrap();
    assert!(on(&p));
    // Another controller, and a log-out: gone.
    config::write_link_config_at(&p, &pinned(PIN)).unwrap();
    assert!(!on(&p));
    set_at(&p, Entry::Runners, true).unwrap();
    config::clear_link_keys_at(&p).unwrap();
    assert!(!on(&p));
}

#[test]
fn a_switch_is_kept_and_taken_at_once() {
    let d = Dir::new("switch");
    let p = d.config();
    config::write_link_config_at(&p, &pinned(PIN)).unwrap();
    let s = shared();
    s.settings.set_allow(settled(&p, true, false));
    s.settings.set_policy(Policy {
        awake_hold: true,
        ..Policy::default()
    });
    assert!(!s.settings.policy().awake_hold);
    let keys = s.link.keys().1;
    switch(&s, &p, Entry::Awake, true).unwrap();
    assert!(s.settings.policy().awake_hold);
    assert_ne!(s.link.keys().1, keys, "the link starts over");
    switch(&s, &p, Entry::Awake, false).unwrap();
    assert!(!s.settings.policy().awake_hold);
    switch(&s, &p, Entry::State, true).unwrap();
    forget(&s, &p);
    assert!(refuses_all(&s.settings.allow()));
    assert!(refuses_all(&settled(&p, true, false)));
}

#[test]
fn a_file_not_settled_yet_is_not_switched() {
    let d = Dir::new("early");
    let p = d.old("");
    assert!(set_at(&p, Entry::State, true).is_err());
    assert!(!std::fs::read_to_string(&p).unwrap().contains("allow"));
}
