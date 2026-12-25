use super::*;
use crate::tests::{people, PW};
use ring::{
    rand::SystemRandom,
    signature::{EcdsaKeyPair, Ed25519KeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING},
};

/// What a browser and its passkey do, with a key of our own.
struct Device {
    ec: Option<EcdsaKeyPair>,
    ed: Option<Ed25519KeyPair>,
    id: Vec<u8>,
    page: Page,
    count: u32,
    flags: u8,
}
fn home() -> Page {
    Page {
        origin: "http://daedalus.localhost:8480".into(),
        name: "daedalus.localhost".into(),
    }
}
impl Device {
    fn new(id: &str) -> Self {
        let rng = SystemRandom::new();
        let doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap();
        let alg = &ECDSA_P256_SHA256_ASN1_SIGNING;
        Self {
            ec: EcdsaKeyPair::from_pkcs8(alg, doc.as_ref(), &rng).ok(),
            ed: None,
            id: id.into(),
            page: home(),
            count: 0,
            flags: PRESENT | VERIFIED,
        }
    }
    fn edwards(id: &str) -> Self {
        let doc = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        Self {
            ec: None,
            ed: Ed25519KeyPair::from_pkcs8(doc.as_ref()).ok(),
            ..Self::new(id)
        }
    }
    fn cose(&self) -> Vec<u8> {
        if let Some(ec) = &self.ec {
            let point = ec.public_key().as_ref();
            let head = [0xa5, 1, 2, 3, 0x26, 0x20, 1, 0x21, 0x58, 32];
            return [&head[..], &point[1..33], &[0x22, 0x58, 32], &point[33..]].concat();
        }
        let head = [0xa4, 1, 1, 3, 0x27, 0x20, 6, 0x21, 0x58, 32];
        [&head[..], self.ed.as_ref().unwrap().public_key().as_ref()].concat()
    }
    fn answer(&self, kind: &str, challenge: &str) -> String {
        let client = serde_json::json!({
            "type": format!("webauthn.{kind}"), "challenge": challenge,
            "origin": self.page.origin, "crossOrigin": false,
        })
        .to_string();
        let mut data = sha256(self.page.name.as_bytes()).to_vec();
        let new = kind == "create";
        data.push(self.flags | if new { KEY_INSIDE } else { 0 });
        data.extend(self.count.to_be_bytes());
        if new {
            data.extend([0; 16]);
            data.extend((self.id.len() as u16).to_be_bytes());
            data.extend(&self.id);
            data.extend(self.cose());
        }
        let whole = [&data[..], &sha256(client.as_bytes())].concat();
        let signature = match (&self.ec, &self.ed) {
            _ if new => vec![],
            (Some(k), _) => k
                .sign(&SystemRandom::new(), &whole)
                .unwrap()
                .as_ref()
                .to_vec(),
            (_, Some(k)) => k.sign(&whole).as_ref().to_vec(),
            _ => unreachable!(),
        };
        let b = |x: &[u8]| URL_SAFE_NO_PAD.encode(x);
        serde_json::json!({
            "id": b(&self.id), "client": b(client.as_bytes()),
            "data": b(&data), "signature": b(&signature),
        })
        .to_string()
    }
}
fn owner(p: &People, d: &Device) -> Principal {
    let code = p.mint_setup_code(0).unwrap().unwrap();
    let made = d.answer("create", &p.passkey_challenge(1));
    let done = p.setup_with_passkey(&code, "ana", &made, &home(), 2);
    done.unwrap().unwrap().1
}

#[test]
fn an_owner_with_a_passkey_alone_comes_back_with_it() {
    for d in [Device::new("one"), Device::edwards("two")] {
        let (p, dir) = people(&format!("passkey-{}", d.ed.is_some()));
        let ana = owner(&p, &d);
        assert_eq!(ana.person.role, Role::Owner);
        let (password, keys) = p.ways_in(&ana).unwrap();
        assert!(!password && keys.len() == 1);
        let said = d.answer("get", &p.passkey_challenge(10));
        let (token, _) = p.sign_in_with_passkey(&said, &home(), 11).unwrap().unwrap();
        assert!(p.check(&token, 12).unwrap().is_some());
        // The same answer again is nothing: its question was spent.
        let again = p.sign_in_with_passkey(&said, &home(), 12).unwrap();
        assert_eq!(again.unwrap_err(), Refusal::Passkey);
        // No password opens an account that has none.
        for guess in ["none", "", "$argon2id$none", PW] {
            let r = p.sign_in("ana", guess, 13).unwrap();
            assert_eq!(r.unwrap_err(), Refusal::Credentials);
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn an_answer_with_anything_wrong_in_it_is_refused() {
    let (p, dir) = people("passkey-wrong");
    owner(&p, &Device::new("one"));
    let refused = |said: &str, at: i64| {
        let r = p.sign_in_with_passkey(said, &home(), at).unwrap();
        assert_eq!(r.unwrap_err(), Refusal::Passkey);
    };
    let mut d = Device::new("one");
    // Another key under the same id.
    refused(&d.answer("get", &p.passkey_challenge(10)), 11);
    // A question nobody asked, and one asked too long ago.
    refused(&d.answer("get", "made-up"), 11);
    let late = p.passkey_challenge(10);
    refused(&d.answer("get", &late), 10 + CHALLENGE_TTL);
    // An answer of the other kind, another page, another name, nobody there.
    refused(&d.answer("create", &p.passkey_challenge(10)), 11);
    d.page.origin = "http://evil.localhost".into();
    refused(&d.answer("get", &p.passkey_challenge(10)), 11);
    d.page = home();
    d.page.name = "localhost".into();
    refused(&d.answer("get", &p.passkey_challenge(10)), 11);
    refused("{}", 11);
    refused("", 11);

    // The same wrongs while a passkey is made, with the right code.
    let (q, dir2) = people("passkey-wrong-made");
    let code = q.mint_setup_code(0).unwrap().unwrap();
    let make = |d: &Device| {
        let said = d.answer("create", &q.passkey_challenge(1));
        q.setup_with_passkey(&code, "ana", &said, &home(), 2)
            .unwrap()
            .map(|_| ())
    };
    let mut d = Device::new("one");
    d.flags = PRESENT;
    assert_eq!(make(&d), Err(Refusal::Passkey));
    d.flags |= VERIFIED;
    d.page.origin = "http://ana.example".into();
    assert_eq!(make(&d), Err(Refusal::Passkey));
    d.page = home();
    // A wrong code makes nobody, whatever the passkey.
    let said = d.answer("create", &q.passkey_challenge(1));
    let r = q.setup_with_passkey("0", "ana", &said, &home(), 2).unwrap();
    assert_eq!(r.unwrap_err(), Refusal::Code);
    assert!(!q.owner_exists().unwrap());
    assert_eq!(make(&d), Ok(()));
    assert_eq!(make(&d), Err(Refusal::OwnerExists));
    for d in [dir, dir2] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn a_passkey_stands_for_the_password_once_and_for_its_person_alone() {
    let (p, dir) = people("passkey-again");
    let mut d = Device::new("one");
    d.count = 3;
    let ana = owner(&p, &d);
    let word = |d: &Device, who: &Principal, at: i64| {
        let said = d.answer("get", &p.passkey_challenge(at));
        p.passkey_again(who, &said, &home(), at).unwrap()
    };
    // The count did not move: a copy of the passkey.
    assert_eq!(word(&d, &ana, 10), Err(Refusal::Passkey));
    d.count = 4;
    let once = word(&d, &ana, 10).unwrap();
    assert!(p.rotate_recovery_key(&ana, &once, 11).unwrap().is_ok());
    assert!(p.rotate_recovery_key(&ana, &once, 12).unwrap().is_err());
    d.count = 5;
    let late = word(&d, &ana, 20).unwrap();
    assert!(!p.verify_own_password(&ana, &late, 20 + WORD_TTL).unwrap());

    p.add(&ana, "bo", Role::Member, PW, 30).unwrap().unwrap();
    let (_, bo) = p.sign_in("bo", PW, 31).unwrap().unwrap();
    d.count = 6;
    assert_eq!(word(&d, &bo, 32), Err(Refusal::Passkey));
    d.count = 7;
    let hers = word(&d, &ana, 33).unwrap();
    assert!(!p.verify_own_password(&bo, &hers, 34).unwrap());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn passkeys_are_added_and_removed_but_the_last_way_in_stays() {
    let (p, dir) = people("passkey-more");
    let d = Device::new("one");
    let ana = owner(&p, &d);
    let id = |s: &str| URL_SAFE_NO_PAD.encode(s);
    let only = p.remove_passkey(&ana, &id("one"), 3).unwrap();
    assert_eq!(only, Err(Refusal::LastWayIn));
    let word = |at| {
        let said = d.answer("get", &p.passkey_challenge(at));
        p.passkey_again(&ana, &said, &home(), at).unwrap().unwrap()
    };
    let two = Device::new("two").answer("create", &p.passkey_challenge(4));
    let bad = p.add_passkey(&ana, PW, &two, &home(), 4).unwrap();
    assert_eq!(bad, Err(Refusal::Credentials));
    let w = word(5);
    assert_eq!(p.add_passkey(&ana, &w, &two, &home(), 5).unwrap(), Ok(()));
    assert_eq!(p.remove_passkey(&ana, &id("one"), 6).unwrap(), Ok(()));

    // Someone else's is not theirs to remove.
    p.add(&ana, "bo", Role::Owner, PW, 7).unwrap().unwrap();
    let (_, bo) = p.sign_in("bo", PW, 8).unwrap().unwrap();
    assert!(p.remove_passkey(&bo, &id("two"), 9).unwrap().is_err());

    // A recovery ends them: the device they are on may be the lost one.
    let (code, _) = p.mint_console_code(10).unwrap().unwrap();
    let back = p.recover_with_console(&code, "ana", PW, 11).unwrap();
    let ana = back.unwrap().principal;
    assert_eq!(p.ways_in(&ana).unwrap(), (true, vec![]));
    let _ = std::fs::remove_dir_all(dir);
}
