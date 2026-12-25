use super::*;
use crate::identity::Identity;
use crate::who::{By, Kind, Member};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("daedalus-who-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn key(id: &Identity) -> [u8; 32] {
    *id.public_key().as_bytes()
}
fn pin(id: &Identity) -> [u8; 32] {
    digest(&key(id))
}
fn member(id: &Identity) -> Member {
    Member {
        key: daedalus_core::meeting::signed::Bytes32(key(id)),
        kind: Kind::Computer,
    }
}
fn started(dir: &Path) -> NodeWho {
    let who = NodeWho::default();
    who.open(dir);
    who
}

#[test]
fn a_computer_keeps_the_newest_list_of_its_home_alone() {
    let dir = scratch("newest");
    let [home, other, a, b] = [(); 4].map(|()| Identity::generate());
    let one = Who::begin(&home, vec![member(&a), member(&b)], 100).unwrap();
    let two = one.with_members(&home, vec![member(&a)], 200).unwrap();
    let foreign = Who::begin(&other, vec![member(&a)], 900).unwrap();

    let held = started(&dir);
    let mut said = None;
    assert_eq!(held.ask(&mut said), Some(Ask::default()));
    assert_eq!(held.ask(&mut said), None);
    // The first one is believed for the key this computer trusts alone.
    assert!(held.take(&pin(&home), &foreign.text()).is_err());
    assert!(!held.holds());
    assert!(held.take(&pin(&home), &two.text()).unwrap());
    // It says so once, which is how the home knows.
    let ask = held.ask(&mut said).unwrap();
    assert_eq!(ask.who, Some(two.text()));
    assert_eq!(held.ask(&mut said), None);
    // The older one, played again: not taken, nor after a restart.
    assert!(!held.take(&pin(&home), &one.text()).unwrap());
    let held = started(&dir);
    assert!(!held.take(&pin(&home), &one.text()).unwrap());
    assert!(!held.take(&pin(&home), &foreign.text()).unwrap());
    assert_eq!(held.ask(&mut None).unwrap().who, Some(two.text()));
    assert!(held.settle(&pin(&home)).is_none());

    // Joined to another home: nothing of the first one stays.
    assert!(held.settle(&pin(&other)).is_none());
    assert!(!held.holds() && !dir.join(who::FILE).exists());
    assert!(held.take(&pin(&other), &foreign.text()).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_damaged_file_is_asked_for_again() {
    let dir = scratch("damaged");
    let (home, a) = (Identity::generate(), Identity::generate());
    let one = Who::begin(&home, vec![member(&a)], 100).unwrap();
    let text = one.text();
    std::fs::write(dir.join(who::FILE), &text[..text.len() / 2]).unwrap();
    let held = started(&dir);
    assert_eq!(held.ask(&mut None), Some(Ask::default()));
    assert!(held.take(&pin(&home), &text).unwrap());
    assert!(started(&dir).holds());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_words_move_the_trust_to_the_holder_of_today() {
    let dir = scratch("moves");
    let [home, next, a] = [(); 3].map(|()| Identity::generate());
    let one = Who::begin(&home, vec![member(&a)], 100).unwrap();
    let two = one.with_word(By::Holder, &home, &next, None, 200).unwrap();
    // The first one it ever hears, long after the key it trusts was retired.
    let held = started(&dir);
    assert!(held.take(&pin(&home), &two.text()).unwrap());
    assert_eq!(held.moves(&pin(&home)), Some(key(&next)));
    // Stopped before config.toml had it: the next start goes on.
    let held = started(&dir);
    assert_eq!(held.settle(&pin(&home)), Some(key(&next)));
    assert_eq!(held.settle(&pin(&next)), None);
    assert!(held.holds());
    let _ = std::fs::remove_dir_all(&dir);
}
