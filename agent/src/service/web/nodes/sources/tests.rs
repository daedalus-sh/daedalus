use super::*;
use std::cell::RefCell;

struct House {
    dir: std::path::PathBuf,
    store: Store,
    /// What each source answers, and what it was asked.
    has: Answer,
    asked: RefCell<Vec<Ask>>,
    /// LiteLLM's keys, and whether it takes one.
    keys: Vec<(String, String)>,
    full: bool,
}
impl Drop for House {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
fn house(name: &str) -> House {
    let dir = std::env::temp_dir().join(format!("sources-web-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("core.sqlite")).unwrap();
    House {
        dir,
        store,
        has: Ok(["m1", "m2"].map(model).into()),
        asked: RefCell::default(),
        keys: vec![],
        full: false,
    }
}
fn model(id: &str) -> reader::Model {
    reader::Model {
        id: id.into(),
        name: id.to_uppercase(),
        mode: None,
    }
}
impl House {
    fn at<T>(&mut self, act: impl FnOnce(&mut Desk) -> T) -> T {
        let House {
            store,
            has,
            asked,
            keys,
            full,
            ..
        } = self;
        act(&mut Desk {
            store,
            ask: &|a| {
                asked.borrow_mut().push(a.clone());
                has.clone()
            },
            keep: &mut |name, key| {
                if *full {
                    return Err("/credentials: gateway returned 500".into());
                }
                keys.push((name.into(), key.into()));
                Ok(())
            },
            actor: "op",
            now: 50,
        })
    }
    fn get(&self, id: &str) -> Kept {
        self.store.source(id).unwrap().unwrap()
    }
}

fn add(kind: Kind, name: &str, key: &str) -> Add {
    Add {
        kind,
        name: name.into(),
        base: (kind == Kind::Compatible).then(|| "https://lab.example".into()),
        key: Key(key.into()),
        every: false,
        chosen: vec!["m2".into()],
    }
}

/// The two crates name the kinds alike, and none is missing.
#[test]
fn a_kind_is_the_same_word_everywhere() {
    let ours = Kind::NAMED.into_iter().chain([Kind::Compatible]);
    for (ours, theirs) in ours.zip(reader::Kind::ALL) {
        assert_eq!(asks(ours), theirs);
        assert_eq!(json!(ours), json!(theirs));
    }
}

#[test]
fn a_source_is_asked_then_keyed_then_on() {
    let mut h = house("add");
    let id = h
        .at(|d| d.add(add(Kind::Openai, " Work ", " sk-long-secret ")))
        .unwrap();
    assert_eq!(id, "openai");
    let kept = h.get("openai");
    assert!(kept.source.on && kept.keyed_at == Some(50));
    assert_eq!(kept.source.name, "Work");
    assert_eq!(kept.source.chosen[0].name, "openai/m2");
    assert_eq!(
        h.keys,
        [("daedalus-source-openai".into(), "sk-long-secret".into())]
    );
    // The key is in no record and no answer.
    let shown = listed(&h.store.sources().unwrap(), None).to_string();
    assert!(!shown.contains("secret") && !format!("{kept:?}").contains("secret"));
    let again = h.at(|d| d.add(add(Kind::Openai, "More", "sk-long-secret")));
    assert_eq!(again, Err("OpenAI is already here.".into()));
}

#[test]
fn a_key_that_is_refused_leaves_nothing() {
    let mut h = house("refused");
    h.has = Err("OpenAI does not accept this key.".into());
    let no = h.at(|d| d.add(add(Kind::Openai, "Work", "sk-long-secret")));
    assert_eq!(no, Err("OpenAI does not accept this key.".into()));
    h.has = Ok(vec![model("m2")]);
    h.full = true;
    let no = h.at(|d| d.add(add(Kind::Openai, "Work", "sk-long-secret")));
    assert!(no.unwrap_err().contains("nothing was changed"));
    assert!(h.store.sources().unwrap().is_empty() && h.keys.is_empty());
    // One that cannot be a key is never sent.
    h.asked.borrow_mut().clear();
    assert!(h
        .at(|d| d.add(add(Kind::Openai, "Work", "two words")))
        .is_err());
    assert!(h.at(|d| d.add(add(Kind::Openai, "Work", ""))).is_err());
    assert!(h.asked.borrow().is_empty());
}

#[test]
fn an_address_gets_a_word_of_its_own_and_may_have_no_key() {
    let mut h = house("address");
    for (name, id) in [
        ("My GPU", "my-gpu"),
        ("my gpu!", "my-gpu-2"),
        ("OpenAI", "openai-2"),
        ("日", "source"),
    ] {
        // "openai" is the service's, whether or not it is here.
        let got = h.at(|d| d.add(add(Kind::Compatible, name, "")));
        assert_eq!(got.as_deref(), Ok(id), "{name}");
    }
    assert_eq!(h.keys[0].1, NO_KEY);
    assert_eq!(h.asked.borrow()[0].key, None);
    let kept = h.get("my-gpu").source;
    assert_eq!(kept.base.as_deref(), Some("https://lab.example/v1"));
    let twice = h.at(|d| d.add(add(Kind::Compatible, "MY GPU", "")));
    assert_eq!(twice, Err("There is already one called MY GPU.".into()));
    let mut open = add(Kind::Compatible, "Open", "a-long-key");
    open.base = Some("http://lab.example/v1".into());
    assert!(h.at(|d| d.add(open)).unwrap_err().contains("https"));
}

#[test]
fn a_new_key_is_proven_before_the_old_one_goes() {
    let mut h = house("key");
    h.at(|d| d.add(add(Kind::Openai, "Work", "sk-first-key")))
        .unwrap();
    h.has = Err("OpenAI does not accept this key.".into());
    assert!(h
        .at(|d| d.key("openai", Key("sk-wrong-key".into())))
        .is_err());
    assert_eq!(h.keys.len(), 1);
    h.has = Ok(["m1", "m2", "m3"].map(model).into());
    h.at(|d| d.key("openai", Key("sk-second-key".into())))
        .unwrap();
    assert_eq!(h.keys[1].1, "sk-second-key");
    assert_eq!(h.get("openai").source.models.len(), 3);
    assert_eq!(
        h.at(|d| d.key("openrouter", Key("sk-second-key".into()))),
        Err(GONE.into())
    );
}

#[test]
fn choosing_again_keeps_the_names_apps_already_use() {
    let mut h = house("pick");
    h.at(|d| d.add(add(Kind::Openai, "Work", "sk-first-key")))
        .unwrap();
    let smart = |s: &mut Source| {
        s.chosen = vec![Chosen {
            id: "m2".into(),
            name: "smart".into(),
        }]
    };
    h.store.change_source("openai", "op", None, smart).unwrap();
    let mut c = Change {
        id: "openai".into(),
        name: "Ours".into(),
        every: false,
        chosen: vec!["m1".into(), "m2".into()],
    };
    h.at(|d| d.change(&c)).unwrap();
    let names = |h: &House| {
        let s = h.get("openai").source;
        s.chosen.into_iter().map(|c| c.name).collect::<Vec<_>>()
    };
    assert_eq!(names(&h), ["openai/m1", "smart"]);
    c.every = true;
    h.at(|d| d.change(&c)).unwrap();
    assert_eq!(names(&h), ["smart"]);
    // What cannot be is refused whole: the name is not changed either.
    c.name = "Other".into();
    c.every = false;
    for chosen in [vec![], vec!["nope".to_owned()]] {
        c.chosen = chosen;
        assert!(h.at(|d| d.change(&c)).is_err());
    }
    assert_eq!(h.get("openai").source.name, "Ours");
}

#[test]
fn an_address_with_too_many_models_must_be_chosen_from() {
    let mut h = house("many");
    h.has = Ok((0..=MOST).map(|n| model(&format!("m{n}"))).collect());
    let mut a = add(Kind::Compatible, "Big", "");
    a.every = true;
    assert!(h.at(|d| d.add(a)).unwrap_err().contains("Choose"));
    // A service LiteLLM knows takes one row for all of them.
    let mut a = add(Kind::Openrouter, "Router", "sk-first-key");
    a.every = true;
    h.at(|d| d.add(a)).unwrap();
}

#[test]
fn the_list_says_who_uses_a_source_and_what_is_wrong() {
    let mut h = house("list");
    h.at(|d| d.add(add(Kind::Openai, "Work", "sk-first-key")))
        .unwrap();
    h.store
        .source_followed("openai", Some("/model/new: gateway returned 500"), 60)
        .unwrap();
    let keys = [
        (
            "news".to_owned(),
            vec!["openai/m2".to_owned(), "chat".into()],
        ),
        ("other".to_owned(), vec!["chat".to_owned()]),
    ];
    let shown = listed(&h.store.sources().unwrap(), Some(&keys));
    assert_eq!(
        shown[0]["users"],
        json!([{"key": "news", "models": ["openai/m2"]}])
    );
    assert_eq!(shown[0]["keyedAt"], 50_000);
    assert!(shown[0]["problem"]
        .as_str()
        .unwrap()
        .starts_with("LiteLLM did not take"));
    assert!(listed(&h.store.sources().unwrap(), None)[0]["users"].is_null());
}

#[test]
fn a_list_that_is_open_is_read_anew() {
    let mut h = house("open");
    h.at(|d| d.add(add(Kind::Vercel, "Gateway", "vck-first-key")))
        .unwrap();
    let source = h.get("vercel_ai_gateway").source;
    let more: Answer = Ok(["m1", "m2", "new"].map(model).into());
    assert_eq!(current(&|_| more.clone(), &source).len(), 3);
    assert_eq!(current(&|_| Err("down".into()), &source).len(), 2);
    let closed = Source {
        id: "openai".into(),
        kind: Kind::Openai,
        ..source
    };
    assert_eq!(current(&|_| unreachable!(), &closed).len(), 2);
}
