//! The one recovery key, and what the pages say of who belongs (who.rs).
use super::*;
use crate::api::wire::DesiredState;
use crate::controller::{
    link::{DesiredEntry, Limits, Registry},
    rotation::Keys,
    who::Home,
};
use crate::identity::Identity;
use crate::link::wire::{NodeKind, Policy};
use crate::who::{Ask, By, Who};
use daedalus_core::identity::node_id_of;
use daedalus_people::TypedKey;

struct House {
    f: Fixture,
    id: Identity,
    registry: Arc<Registry>,
    home: Arc<Home>,
}

fn house(name: &str) -> House {
    let mut f = fixture(name, HOST, ORIGIN);
    let id = Identity::generate();
    let home = Arc::new(Home::open(&f.dir, Arc::new(Keys::fixed(&id).unwrap())));
    let registry = Registry::new(Arc::default(), Limits::default()).with_who(home.clone());
    let registry = Arc::new(registry);
    let web = Arc::get_mut(&mut f.web).unwrap();
    Arc::get_mut(&mut web.access).unwrap().registry = Some(registry.clone());
    House {
        f,
        id,
        registry,
        home,
    }
}

fn key(id: &Identity) -> [u8; 32] {
    *id.public_key().as_bytes()
}
fn signer(typed: &str) -> [u8; 32] {
    key(&TypedKey::read(typed).unwrap().signer())
}

impl House {
    fn joined(&self, computers: &[(&str, &Identity)]) {
        let one = |(name, id): &(&str, &Identity)| DesiredEntry {
            id: node_id_of(&key(id)),
            public_key: key(id),
            state: DesiredState::Approved,
            policy: Policy::default(),
            kind: NodeKind::Agent,
            name: Some((*name).into()),
            offer_lemonade: false,
            alert_link: true,
        };
        self.registry
            .set_desired(computers.iter().map(one).collect());
        self.registry.refresh_who().unwrap();
    }
    /// What a computer holds, once it said so.
    fn who(&self) -> Who {
        Who::read(&self.home.list().unwrap().1.who.unwrap()).unwrap()
    }
    fn hears(&self, computer: &Identity, who: &Who) {
        let ask = Ask {
            who: Some(who.text()),
        };
        self.home.hear(&key(computer), &ask).unwrap();
    }
    async fn read(&self, path: &str, cookie: &str) -> Value {
        let res = send(self.f.web.clone(), get(HOST, path, Some(cookie))).await;
        assert_eq!(res.status(), 200, "{path}");
        body(res).await
    }
    async fn of_home(&self, cookie: &str) -> Value {
        self.read("/access/api/recovery", cookie).await["home"].clone()
    }
    async fn says(&self, cookie: &str, path: &str, b: Value) -> (u16, Value) {
        outcome(&self.f.web, Some(cookie), path, b).await
    }
}

const USE: &str = "/access/api/recovery/use";
const HOLD: &str = "/access/api/recovery/hold";

/// A home of before this list: its owner has a key and two computers are in.
/// Nothing is locked; the page offers, and the key they have will do.
#[tokio::test]
async fn the_key_an_owner_has_becomes_the_homes() {
    let h = house("one-key");
    let (ana, _) = first_owner(&h.f).await;
    let me = h.f.people.sign_in("ana", PW, now()).unwrap().unwrap().1;
    // Behind the list's back, as the last version made it.
    let made = h.f.people.rotate_recovery_key(&me, PW, now());
    let had = made.unwrap().unwrap();
    let [a, b] = [(); 2].map(|()| Identity::generate());
    h.joined(&[("desk", &a), ("mac", &b)]);
    assert_eq!(
        h.of_home(&ana).await,
        json!({"key": "none", "of": null, "computers": 2})
    );
    assert_eq!(h.who().recovery(), None, "one that ended is not named");
    let ask = |pw: &str, key: &str| json!({"password": pw, "key": key});
    let other = "00000-00000-00000-00000-00000-00000-00000-00000";
    for (b, no) in [
        (ask("not my password", &had), "password"),
        (ask(PW, other), "recovery-key"),
        (ask(PW, "half"), "recovery-key"),
    ] {
        assert_eq!(h.says(&ana, USE, b).await, (403, json!(no)));
    }
    assert_eq!(h.who().recovery(), None);
    assert_eq!(h.says(&ana, USE, ask(PW, &had)).await, (200, Value::Null));
    assert_eq!(h.who().recovery(), Some(signer(&had)));
    assert_eq!(h.of_home(&ana).await["key"], "mine");
    // It still lets them in, and the next one takes its place in both.
    let new_pw = "the new passphrase here";
    let (ana, back) = signs_in(
        &h.f.web,
        "/access/api/recover/key",
        json!({"key": had, "password": new_pw}),
    )
    .await;
    let next = back["recoveryKey"].as_str().unwrap();
    assert_eq!(h.who().recovery(), Some(signer(next)));
    assert_eq!(h.of_home(&ana).await["key"], "mine");
    // Ended: the list names none, and the page offers one again.
    let ended = h
        .says(
            &ana,
            "/access/api/recovery/revoke",
            json!({"password": new_pw}),
        )
        .await;
    assert_eq!(ended, (200, Value::Null));
    assert_eq!(h.who().recovery(), None);
    assert_eq!(h.of_home(&ana).await["key"], "none");
    // Nothing on the disk holds a key.
    for file in std::fs::read_dir(&h.f.dir).unwrap() {
        let file = file.unwrap().path();
        let text = std::fs::read(&file).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        for key in [&had[..], next] {
            assert!(!text.contains(key), "{file:?}");
            assert!(!text.contains(&key.replace('-', "")), "{file:?}");
        }
    }
}

/// A home has one key. Another owner's lets that owner in and changes nothing
/// here, until whoever's it was is an owner no more.
#[tokio::test]
async fn another_owners_key_is_not_the_homes() {
    let h = house("two-owners");
    let (ana, first) = first_owner(&h.f).await;
    let add = json!({"username": "ben", "password": PW, "role": "owner"});
    let added = h.says(&ana, "/access/api/people/add", add).await;
    assert_eq!(added, (200, Value::Null));
    let sign = json!({"username": "ben", "password": PW});
    let (ben, _) = signs_in(&h.f.web, "/access/api/sign-in", sign).await;
    let his = makes_key(&h.f.web, &ben).await;
    assert_eq!(h.who().recovery(), Some(signer(&first)));
    assert_eq!(
        h.of_home(&ben).await,
        json!({"key": "other", "of": "ana", "computers": 0})
    );
    let role = json!({"username": "ana", "role": "member"});
    let done = h.says(&ben, "/access/api/people/role", role).await;
    assert_eq!(done, (200, Value::Null));
    assert_eq!(h.who().recovery(), None, "at once");
    let own = json!({"password": PW, "key": his});
    assert_eq!(h.says(&ben, USE, own).await, (200, Value::Null));
    assert_eq!(h.who().recovery(), Some(signer(&his)));
    // Who is no owner is told nothing of it.
    for path in ["/access/api/recovery", "/access/api/who"] {
        let res = send(h.f.web.clone(), get(HOST, path, Some(&ana))).await;
        assert_eq!(res.status(), 403, "{path}");
        let res = send(h.f.web.clone(), get(HOST, path, None)).await;
        assert_eq!(res.status(), 401, "{path}");
    }
}

/// The recovery key gave the settings to another computer. Coming back in
/// here does not take them again; typing the key for that does.
#[tokio::test]
async fn only_the_recovery_key_brings_the_settings_back() {
    let h = house("hold");
    let (ana, typed) = first_owner(&h.f).await;
    let [a, thief] = [(); 2].map(|()| Identity::generate());
    h.joined(&[("desk", &a)]);
    let recovery = TypedKey::read(&typed).unwrap().signer();
    let away = h
        .who()
        .with_word(By::Recovery, &recovery, &thief, Some(key(&recovery)), 0)
        .unwrap();
    h.hears(&a, &away);
    let told = h.read("/access/api/who", &ana).await;
    assert_eq!(told["overruled"], true);
    let (code, _) = h.f.people.mint_console_code(now()).unwrap().unwrap();
    let (ana, back) = signs_in(
        &h.f.web,
        "/access/api/recover/console",
        json!({"code": code, "username": "ana", "password": PW}),
    )
    .await;
    assert_eq!(h.who().holder(), key(&thief), "it took them by itself");
    let ask = |key: &str| json!({"password": PW, "key": key});
    let next = back["recoveryKey"].as_str().unwrap();
    assert_eq!(
        h.says(&ana, HOLD, ask(next)).await,
        (403, json!("recovery-key")),
        "a key the list does not name"
    );
    assert_eq!(h.who().holder(), key(&thief));
    assert_eq!(h.says(&ana, HOLD, ask(&typed)).await, (200, Value::Null));
    assert_eq!(h.who().holder(), key(&h.id));
    assert!(h.who().beats(&away));
    // The key they have now was made since: the page offers to name it.
    assert_eq!(h.of_home(&ana).await["key"], "none");
    assert_eq!(h.says(&ana, USE, ask(next)).await, (200, Value::Null));
    assert_eq!(h.who().recovery(), Some(signer(next)));
}

#[tokio::test]
async fn the_page_names_who_has_not_heard() {
    let h = house("not-heard");
    let (ana, _) = first_owner(&h.f).await;
    let [a, b, c] = [(); 3].map(|()| Identity::generate());
    h.joined(&[("desk", &a), ("mac", &b), ("old laptop", &c)]);
    let old = h.who();
    h.hears(&a, &old);
    h.hears(&b, &old);
    assert_eq!(
        h.read("/access/api/who", &ana).await,
        json!({
            "overruled": false,
            "without": [{"name": "old laptop", "on": false}],
            "removed": [],
        })
    );
    h.joined(&[("desk", &a), ("mac", &b)]);
    h.hears(&a, &h.who());
    let told = h.read("/access/api/who", &ana).await;
    assert_eq!(told["without"], json!([]));
    assert_eq!(told["removed"][0]["name"], "old laptop");
    assert!(told["removed"][0]["at"].as_i64().unwrap() >= now() - 60);
    assert_eq!(told["removed"][0]["waiting"], json!(["mac"]));
    h.hears(&b, &h.who());
    let told = h.read("/access/api/who", &ana).await;
    assert_eq!(told["removed"], json!([]));
}
