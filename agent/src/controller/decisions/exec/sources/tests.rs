//! Sources against an in-memory LiteLLM that behaves as the real one does
//! where it matters here: a row that ends in `*` is listed as every model it
//! knows and not at all once each has a row of its own, an id is taken once,
//! and a key lives in a credential that rows name.
use super::*;
use daedalus_controller_core::litellm::{
    inventory,
    outside::{Chosen, Kind, Offered},
    rows_of, Gateway, Row,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const NOW: i64 = 1_800_000_000_000;
/// The models LiteLLM's own list has for Vercel.
const LISTED: [&str; 2] = ["openai/gpt-old", "x/embed"];
const LUNA: &str = "vercel_ai_gateway/openai/gpt-luna";

#[derive(Default)]
struct Fake {
    rows: Vec<Value>,
    /// name → the key it holds.
    keys: BTreeMap<String, String>,
    /// Models app keys name.
    allowed: Vec<String>,
    /// The key the source accepts.
    good: String,
    log: Vec<String>,
    /// The next add happens and its answer is lost.
    lost: bool,
    /// No add happens.
    full: bool,
    down: bool,
    /// Names that must be served after every single change.
    never_missing: Vec<String>,
}

impl Fake {
    /// What an app gets that asks for `name`: the key it goes out with.
    fn ask(&self, name: &str) -> Option<String> {
        self.rows.iter().find_map(|r| {
            let called = r["model_name"].as_str().unwrap();
            let hit = match called.strip_suffix('*') {
                Some(front) => name.starts_with(front),
                None => called == name,
            };
            let p = &r["litellm_params"];
            let key = match p["litellm_credential_name"].as_str() {
                Some(c) => self.keys.get(c).cloned().unwrap_or_default(),
                None => p["api_key"].as_str().unwrap_or_default().to_owned(),
            };
            hit.then_some(key)
        })
    }
    fn watch(&self) {
        for name in &self.never_missing {
            let key = self.ask(name);
            assert_eq!(key.as_deref(), Some(&*self.good), "{name} missing");
        }
    }
    fn hand(&mut self, id: &str, name: &str, model: &str, key: &str) {
        self.rows.push(json!({
            "model_name": name,
            "litellm_params": {"model": model, "api_key": key,
                "custom_llm_provider": "vercel_ai_gateway"},
            "model_info": {"id": id, "db_model": true},
        }));
    }
    fn names(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self
            .rows
            .iter()
            .map(|r| r["model_name"].as_str().unwrap())
            .collect();
        out.sort_unstable();
        out
    }
    fn took(&mut self) -> String {
        std::mem::take(&mut self.log).join(", ")
    }
}

impl Gateway for Fake {
    fn info(&mut self) -> Result<Vec<Row>, String> {
        if self.down {
            return Err("gateway down".into());
        }
        let own: Vec<&Value> = self.rows.iter().map(|r| &r["model_name"]).collect();
        let mut data = vec![];
        for row in &self.rows {
            match row["model_name"].as_str().unwrap().strip_suffix('*') {
                None => data.push(row.clone()),
                Some(front) => {
                    for m in LISTED {
                        let mut one = row.clone();
                        one["model_name"] = format!("{front}{m}").into();
                        one["litellm_params"]["model"] = format!("{front}{m}").into();
                        if m.ends_with("embed") {
                            one["model_info"]["mode"] = "embedding".into();
                        }
                        if !own.contains(&&one["model_name"]) {
                            data.push(one);
                        }
                    }
                }
            }
        }
        inventory(&json!({ "data": data }))
    }
    fn probe(&mut self, route: &Value) -> Result<(), String> {
        let p = &route["litellm_params"];
        self.log.push(format!(
            "ask {} {}",
            p["model"].as_str().unwrap(),
            route["model_info"]["mode"].as_str().unwrap()
        ));
        let key = self
            .keys
            .get(p["litellm_credential_name"].as_str().unwrap());
        (key == Some(&self.good))
            .then_some(())
            .ok_or("invalid key".into())
    }
    fn add(&mut self, route: &Value) -> Result<(), String> {
        let id = &route["model_info"]["id"];
        assert!(
            !self.rows.iter().any(|r| &r["model_info"]["id"] == id),
            "an id twice"
        );
        self.log
            .push(format!("add {}", route["model_name"].as_str().unwrap()));
        if self.full {
            return Err("refused".into());
        }
        let mut row = route.clone();
        row["model_info"]["db_model"] = true.into();
        self.rows.push(row);
        self.watch();
        match std::mem::take(&mut self.lost) {
            true => Err("no answer".into()),
            false => Ok(()),
        }
    }
    fn remove(&mut self, id: &str) -> Result<(), String> {
        let at = self.rows.iter().position(|r| r["model_info"]["id"] == id);
        let row = self.rows.remove(at.ok_or("no such row")?);
        let by = match row["model_info"]["daedalus"].is_null() {
            true => "hand's",
            false => "own",
        };
        self.log.push(format!(
            "remove {by} {}",
            row["model_name"].as_str().unwrap()
        ));
        self.watch();
        Ok(())
    }
}

impl Outside for Fake {
    fn row(&mut self, id: &str) -> Result<Option<Row>, String> {
        let found: Vec<&Value> = self
            .rows
            .iter()
            .filter(|r| r["model_info"]["id"] == id)
            .collect();
        Ok(rows_of(&json!({ "data": found })).pop())
    }
    fn credentials(&mut self) -> Result<Vec<String>, String> {
        Ok(self.keys.keys().cloned().collect())
    }
    fn copy_credential(&mut self, name: &str, id: &str) -> Result<(), String> {
        self.log.push("copy key".into());
        let row = self.rows.iter().find(|r| r["model_info"]["id"] == id);
        let key = row.unwrap()["litellm_params"]["api_key"].as_str().unwrap();
        assert!(self.keys.insert(name.into(), key.into()).is_none());
        Ok(())
    }
    fn drop_credential(&mut self, name: &str) -> Result<(), String> {
        self.log.push("drop key".into());
        self.keys.remove(name).map(drop).ok_or("no such key".into())
    }
    fn allowed(&mut self) -> Result<Vec<(String, Vec<String>)>, String> {
        Ok(vec![("an app".into(), self.allowed.clone())])
    }
}

struct House(std::path::PathBuf, Store);
impl Drop for House {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn house(name: &str) -> House {
    let dir = std::env::temp_dir().join(format!("outside-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("core.sqlite")).unwrap();
    House(dir, store)
}
impl House {
    fn sync(&mut self, gw: &mut Fake) -> Summary {
        let mut out = Summary::default();
        sync(&mut self.1, gw, NOW, &mut out).unwrap();
        out
    }
    fn change(&mut self, id: &str, f: impl FnOnce(&mut Source)) {
        assert!(self.1.change_source(id, "op", None, f).unwrap());
    }
    fn problem(&self, id: &str) -> String {
        let kept = self.1.source(id).unwrap().unwrap();
        kept.problem.unwrap_or_default()
    }
    fn get(&self, id: &str) -> Source {
        self.1.source(id).unwrap().unwrap().source
    }
}

const VERCEL: &str = "vercel_ai_gateway";

/// LiteLLM as it is in a house that added the gateway by hand.
fn by_hand() -> Fake {
    let mut gw = Fake {
        good: "k1".into(),
        allowed: vec![LUNA.into(), "chat".into()],
        never_missing: vec![LUNA.into(), "vercel_ai_gateway/x/embed".into()],
        ..Fake::default()
    };
    gw.hand("h1", "vercel_ai_gateway/*", "vercel_ai_gateway/*", "k1");
    gw
}

/// A source of one's own address with two models, keyed and on.
fn added(name: &str) -> (House, Fake) {
    let mut b = house(name);
    let mut gw = Fake {
        good: "k".into(),
        ..Fake::default()
    };
    let one = |id: &str| Chosen {
        id: id.into(),
        name: format!("lab/{id}"),
    };
    let source = Source {
        id: "lab".into(),
        kind: Kind::Compatible,
        name: "Lab".into(),
        base: Some("https://lab.example/v1".into()),
        on: true,
        every: false,
        chosen: vec![one("a"), one("b")],
        models: ["a", "b", "c"]
            .map(|id| Offered {
                id: id.into(),
                name: id.into(),
                mode: None,
            })
            .into(),
        leaving: false,
    };
    b.1.add_source(&source, "op").unwrap();
    gw.keys.insert(outside::credential("lab"), "k".into());
    let s = b.sync(&mut gw);
    assert_eq!(s.created, ["lab/a", "lab/b"], "{s:?}");
    assert_eq!(gw.took(), "add lab/a, add lab/b");
    (b, gw)
}

#[test]
fn what_was_added_by_hand_is_taken_over_without_a_gap_or_a_new_name() {
    let (mut b, mut gw) = (house("hand"), by_hand());
    let s = b.sync(&mut gw);
    assert_eq!(s.error, None);
    assert_eq!(
        gw.took(),
        "copy key, ask vercel_ai_gateway/openai/gpt-luna chat, add vercel_ai_gateway/*, \
         remove hand's vercel_ai_gateway/*"
    );
    assert_eq!(gw.ask(LUNA).as_deref(), Some("k1"));
    let source = b.get(VERCEL);
    assert!(source.on && source.every && source.chosen.is_empty());
    assert_eq!(
        (source.name.as_str(), source.kind),
        ("Vercel AI Gateway", Kind::Vercel)
    );
    assert_eq!(source.models.len(), LISTED.len());
    // The key is in LiteLLM and nowhere else.
    assert!(!gw.rows[0].to_string().contains("k1"));
    assert_eq!(b.problem(VERCEL), "");
    // Nothing is left to do.
    assert_eq!(b.sync(&mut gw).kept, ["vercel_ai_gateway/*"]);
    assert_eq!(gw.took(), "");
}

#[test]
fn a_key_that_does_not_answer_leaves_what_was_added_by_hand() {
    let (mut b, mut gw) = (house("refused"), by_hand());
    gw.good = "k2".into();
    gw.never_missing.clear();
    let s = b.sync(&mut gw);
    assert_eq!(s.skipped.len(), 1);
    assert!(b.problem(VERCEL).ends_with("invalid key"));
    assert_eq!(gw.names(), ["vercel_ai_gateway/*"]);
    assert!(gw.rows[0]["model_info"]["daedalus"].is_null());
    // A new key given on the page: the next turn goes through.
    gw.keys.insert(outside::credential(VERCEL), "k2".into());
    b.sync(&mut gw);
    assert_eq!(b.problem(VERCEL), "");
    assert_eq!(gw.ask(LUNA).as_deref(), Some("k2"));
    assert_eq!(gw.rows.len(), 1);
}

#[test]
fn a_model_added_by_hand_keeps_the_name_it_was_given() {
    let (mut b, mut gw) = (house("names"), Fake::default());
    gw.good = "k".into();
    gw.never_missing = vec!["smart".into(), "vercel_ai_gateway/x/y".into()];
    gw.hand("h1", "smart", "vercel_ai_gateway/openai/gpt-luna", "k");
    gw.hand("h2", "vercel_ai_gateway/x/y", "vercel_ai_gateway/x/y", "k");
    // Neither is one of ours: a file's row, and one of an address.
    gw.hand("h3", "file", "openai/f", "k");
    gw.rows[2]["model_info"]["db_model"] = false.into();
    gw.hand("h4", "near", "openai/n", "k");
    gw.rows[3]["litellm_params"]["api_base"] = "http://near.lan/v1".into();
    b.sync(&mut gw);
    assert_eq!(
        gw.names(),
        ["file", "near", "smart", "vercel_ai_gateway/x/y"]
    );
    let source = b.get(VERCEL);
    assert!(!source.every);
    let names: Vec<&str> = source.chosen.iter().map(|c| &*c.name).collect();
    assert_eq!(names, ["smart", "vercel_ai_gateway/x/y"]);
    assert_eq!(b.1.sources().unwrap().len(), 1);
    // "All of them" keeps the name that is not its own.
    b.change(VERCEL, |s| {
        s.every = true;
        outside::tidy(s);
    });
    b.sync(&mut gw);
    assert_eq!(gw.names(), ["file", "near", "smart", "vercel_ai_gateway/*"]);
}

#[test]
fn an_answer_that_was_lost_is_not_asked_twice() {
    let (mut b, mut gw) = (house("lost"), by_hand());
    gw.lost = true;
    b.sync(&mut gw);
    assert_eq!(b.problem(VERCEL), "");
    assert_eq!(gw.rows.len(), 1);
    assert!(!gw.rows[0]["model_info"]["daedalus"].is_null());
}

#[test]
fn nothing_goes_while_its_replacement_is_not_there() {
    let (mut b, mut gw) = (house("full"), by_hand());
    gw.full = true;
    b.sync(&mut gw);
    assert_eq!(b.problem(VERCEL), "refused");
    assert_eq!(gw.names(), ["vercel_ai_gateway/*"]);
    // The same for a change of an own one.
    let (mut b, mut gw) = added("full2");
    gw.full = true;
    b.change("lab", |s| {
        s.chosen = vec![Chosen {
            id: "c".into(),
            name: "lab/c".into(),
        }]
    });
    b.sync(&mut gw);
    assert_eq!(gw.names(), ["lab/a", "lab/b"]);
    gw.full = false;
    let s = b.sync(&mut gw);
    assert_eq!((s.created, s.deleted.len()), (vec!["lab/c".to_owned()], 2));
    assert_eq!(gw.names(), ["lab/c"]);
}

#[test]
fn a_new_key_moves_no_row() {
    let (mut b, mut gw) = added("key");
    gw.keys.insert(outside::credential("lab"), "k9".into());
    assert_eq!(b.sync(&mut gw).kept.len(), 2);
    assert_eq!(gw.took(), "");
    assert_eq!(gw.ask("lab/a").as_deref(), Some("k9"));
}

#[test]
fn off_takes_the_models_and_keeps_the_key_and_on_brings_them_back() {
    let (mut b, mut gw) = added("off");
    b.change("lab", |s| s.on = false);
    assert_eq!(b.sync(&mut gw).deleted, ["lab/a", "lab/b"]);
    assert!(gw.rows.is_empty() && gw.keys.len() == 1);
    b.change("lab", |s| s.on = true);
    assert_eq!(b.sync(&mut gw).created, ["lab/a", "lab/b"]);
    // All of them, for an address: one row each.
    b.change("lab", |s| s.every = true);
    assert_eq!(b.sync(&mut gw).created, ["lab/c"]);
}

#[test]
fn off_is_off_even_for_what_was_added_by_hand() {
    let (mut b, mut gw) = (house("off-hand"), by_hand());
    b.sync(&mut gw);
    gw.never_missing.clear();
    b.change(VERCEL, |s| s.on = false);
    b.sync(&mut gw);
    assert!(gw.rows.is_empty());
    gw.hand("h7", "vercel_ai_gateway/*", "vercel_ai_gateway/*", "k1");
    b.sync(&mut gw);
    assert!(gw.rows.is_empty() && gw.keys.len() == 1);
}

#[test]
fn a_whole_source_that_is_not_listed_is_still_found() {
    let (mut b, mut gw) = (house("unlisted"), by_hand());
    b.sync(&mut gw);
    // Every model LiteLLM knows has a row of its own beside it.
    for (n, m) in LISTED.iter().enumerate() {
        let name = format!("vercel_ai_gateway/{m}");
        gw.hand(&format!("f{n}"), &name, &name, "k1");
        gw.rows.last_mut().unwrap()["model_info"]["db_model"] = false.into();
    }
    gw.took();
    assert_eq!(b.sync(&mut gw).kept, ["vercel_ai_gateway/*"]);
    assert_eq!(gw.took(), "");
    gw.never_missing.clear();
    b.change(VERCEL, |s| s.on = false);
    b.sync(&mut gw);
    assert_eq!(gw.took(), "remove own vercel_ai_gateway/*");
}

#[test]
fn removed_leaves_neither_models_nor_key_nor_record() {
    let (mut b, mut gw) = added("gone");
    b.change("lab", |s| s.leaving = true);
    gw.down = true;
    assert!(b.sync(&mut gw).error.is_some());
    assert_eq!(b.problem("lab"), "gateway down");
    gw.down = false;
    b.sync(&mut gw);
    assert!(gw.rows.is_empty() && gw.keys.is_empty());
    assert_eq!(b.1.sources().unwrap(), vec![]);
    // A removal that stopped before its key went.
    gw.keys.insert(outside::credential("old"), "k".into());
    gw.keys.insert("someone's".into(), "k".into());
    b.sync(&mut gw);
    assert_eq!(gw.keys.keys().collect::<Vec<_>>(), ["someone's"]);
}

#[test]
fn a_source_without_its_key_says_so_and_holds_up_no_other() {
    let (mut b, mut gw) = added("two");
    let other = Source {
        id: "openai".into(),
        kind: Kind::Openai,
        name: "OpenAI".into(),
        base: None,
        every: true,
        chosen: vec![],
        ..b.get("lab")
    };
    b.1.add_source(&other, "op").unwrap();
    gw.keys.clear();
    gw.keys.insert(outside::credential("openai"), "k".into());
    let s = b.sync(&mut gw);
    assert!(b.problem("lab").contains("Give the key again"));
    assert_eq!(s.created, ["openai/*"]);
    // What served still does.
    assert_eq!(gw.names(), ["lab/a", "lab/b", "openai/*"]);
}

#[test]
fn a_store_that_lost_its_records_reads_them_back() {
    let (_b, mut gw) = added("lost-store");
    let mut b = house("lost-store2");
    b.sync(&mut gw);
    assert_eq!(gw.took(), "", "the same rows stand");
    let source = b.get("lab");
    assert_eq!(source.base.as_deref(), Some("https://lab.example/v1"));
    assert_eq!(source.chosen.len(), 2);
    assert_eq!(gw.keys.len(), 1);
}
