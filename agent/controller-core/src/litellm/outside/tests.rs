//! The pure half; the sync over a fake LiteLLM is the agent's
//! (`controller/decisions/exec/sources/tests.rs`).
use super::*;
use crate::litellm::{inventory, reconcile, Summary};

fn source(kind: Kind) -> Source {
    Source {
        id: kind.prefix().unwrap_or("home-lab").into(),
        kind,
        name: kind.name().into(),
        base: kind
            .prefix()
            .is_none()
            .then(|| "https://lab.example/v1".into()),
        on: true,
        every: true,
        chosen: vec![],
        models: vec![Offered {
            id: "team/embed-1".into(),
            name: "Embed 1".into(),
            mode: Some("embedding".into()),
        }],
        leaving: false,
    }
}

#[test]
fn a_service_litellm_knows_is_one_row_and_an_address_one_for_each_model() {
    let [all] = &source(Kind::Openrouter).wanted()[..] else {
        panic!("one row")
    };
    assert_eq!(all.name, "openrouter/*");
    assert_eq!(all.route["litellm_params"]["model"], "openrouter/*");
    let key = &all.route["litellm_params"]["litellm_credential_name"];
    assert_eq!(key, "daedalus-source-openrouter");
    let [one] = &source(Kind::Compatible).wanted()[..] else {
        panic!("one row")
    };
    assert_eq!(one.name, "home-lab/team/embed-1");
    let params = &one.route["litellm_params"];
    assert_eq!(params["model"], "openai/team/embed-1");
    assert_eq!(params["api_base"], "https://lab.example/v1");
    assert_eq!(one.route["model_info"]["mode"], "embedding");
    // The id says what is in the row, and nothing else moves it.
    let mut other = source(Kind::Compatible);
    other.name = "Renamed".into();
    assert_eq!(other.wanted()[0].id, one.id);
    other.base = Some("https://two.example/v1".into());
    assert_ne!(other.wanted()[0].id, one.id);
    other.on = false;
    assert_eq!(other.wanted(), vec![]);
}

#[test]
fn a_name_becomes_a_plain_word() {
    for (name, id) in [
        ("My GPU box", "my-gpu-box"),
        ("  --Llama.cpp (2)  ", "llama-cpp-2"),
        ("日本", ""),
    ] {
        assert_eq!(slug(name), id, "{name}");
    }
    assert!(slug(&"a b".repeat(40)).len() <= 32);
}

#[test]
fn trying_a_source_asks_a_chat_model() {
    let mut s = source(Kind::Compatible);
    assert_eq!(trial(&s), None, "only an embedding model");
    s.models.push(Offered {
        id: "talk".into(),
        name: "Talk".into(),
        mode: None,
    });
    assert_eq!(trial(&s).as_deref(), Some("talk"));
    assert_eq!(asked(&s, "talk")["model_info"]["mode"], "chat");
}

/// The listing LiteLLM gives of a row for all of a service's models.
fn listing(all: &Want) -> Value {
    let one = |m: &str| {
        let mut row = all.route.clone();
        row["model_name"] = json!(format!("openrouter/{m}"));
        row["model_info"]["db_model"] = json!(true);
        row
    };
    json!({"data": [one("a/b"), one("c/d")]})
}

struct Watched(Value);
impl Gateway for Watched {
    fn probe(&mut self, _: &Value) -> Result<(), String> {
        unreachable!()
    }
    fn info(&mut self) -> Result<Vec<Row>, String> {
        inventory(&self.0)
    }
    fn add(&mut self, _: &Value) -> Result<(), String> {
        unreachable!("nothing to add")
    }
    fn remove(&mut self, _: &str) -> Result<(), String> {
        unreachable!("the computers' sync removed a source's row")
    }
}

#[test]
fn a_row_listed_many_times_is_one_and_the_computers_sync_leaves_it() {
    let all = &source(Kind::Openrouter).wanted()[0];
    let body = listing(all);
    let rows = inventory(&body).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (&*rows[0].model_name, owner(&rows[0])),
        ("openrouter/*", Some("openrouter"))
    );
    let did = reconcile(&mut Watched(body), &[], &|_| None, &BTreeSet::new(), 5).unwrap();
    assert_eq!(
        did,
        Summary {
            at: 5,
            ..Summary::default()
        }
    );
}
