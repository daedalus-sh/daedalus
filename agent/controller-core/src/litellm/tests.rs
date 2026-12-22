use super::*;

#[derive(Deserialize)]
struct Recorded {
    name: String,
    readings: Vec<Read>,
    policies: BTreeMap<String, Policies>,
    existing: Vec<Held>,
    plan: Value,
}

/// Every case `record.sh` ran through Node's `planRoutes` chooses the same
/// routes here, and skips the same aliases, in the same order.
#[test]
fn chooses_the_routes_node_chooses() {
    let cases: Vec<Recorded> =
        serde_json::from_str(include_str!("recorded.json")).expect("recorded.json");
    assert_eq!(cases.len(), 5);
    for case in cases {
        let policies = |p: &Provider| {
            case.policies
                .get(&format!("{}/{}", p.machine, p.kind))
                .cloned()
        };
        let plan = plan(&case.readings, &policies, &case.existing, &BTreeSet::new());
        assert_eq!(
            serde_json::to_value(&plan).expect("a plan"),
            case.plan,
            "{}",
            case.name
        );
    }
}

/// The placement view (`offers`) names each model as `plan` does: every
/// route a recorded case chooses is an offer under the same alias.
#[test]
fn offers_name_models_as_the_plan_does() {
    let cases: Vec<Recorded> =
        serde_json::from_str(include_str!("recorded.json")).expect("recorded.json");
    for case in cases {
        let policies = |p: &Provider| {
            case.policies
                .get(&format!("{}/{}", p.machine, p.kind))
                .cloned()
        };
        let chosen = plan(&case.readings, &policies, &case.existing, &BTreeSet::new());
        for d in &chosen.desired {
            let read = case
                .readings
                .iter()
                .find(|r| r.provider.machine == d.machine && r.provider.kind == d.kind)
                .expect("the reading of a chosen route");
            let model = d.route["model_info"]["daedalus"]["id"]
                .as_str()
                .expect("an id");
            let alias = d.route["model_name"].as_str().expect("an alias");
            let found = offers(&read.reading, policies(&read.provider).as_ref());
            assert!(
                found
                    .iter()
                    .any(|o| o.model == model && o.alias == alias && o.offer),
                "{}: {alias}",
                case.name
            );
        }
    }
}

#[test]
fn default_alias_drops_the_packaging_words() {
    for (id, alias) in [
        ("Qwen3-30B-A3B-Instruct-2507-GGUF", "qwen3-30b-a3b-2507"),
        ("gemma-4-12b-MTP-GGUF", "gemma-4-12b"),
        ("Gemma-3-12b-it-GGUF", "gemma-3-12b"),
        ("-Edge--Case_", "edge-case"),
        ("Itsy-bitsy", "itsy-bitsy"),
    ] {
        assert_eq!(default_alias(id), alias, "{id}");
    }
}

/// The recorder's gateway in memory (`reconcile.sh`): an add stores the
/// route as LiteLLM answers it back (costs left out, catalog limits added).
struct Fake {
    rows: Vec<Row>,
    n: u32,
    fault: Option<String>,
    log: Vec<String>,
}

impl Gateway for Fake {
    fn info(&mut self) -> Result<Vec<Row>, String> {
        Ok(self.rows.clone())
    }
    fn probe(&mut self, _: &Value) -> Result<(), String> {
        unreachable!("only a bound alias is asked")
    }
    fn add(&mut self, route: &Value) -> Result<(), String> {
        match self.fault.as_deref() {
            Some("refuse") => return Err("refused".into()),
            Some("noop") => return Ok(()),
            _ => {}
        }
        self.n += 1;
        let id = format!("db{}", self.n);
        let mut info = Map::new();
        info.insert("max_input_tokens".into(), 4096.into());
        info.insert("max_output_tokens".into(), 4096.into());
        for (k, v) in route["model_info"].as_object().expect("model_info") {
            if k != "input_cost_per_token" && k != "output_cost_per_token" {
                info.insert(k.clone(), v.clone());
            }
        }
        info.insert("id".into(), id.clone().into());
        info.insert("db_model".into(), true.into());
        let t = &route["model_info"]["daedalus"];
        let s = |v: &Value| v.as_str().expect("a tag field").to_owned();
        self.rows.push(Row {
            id,
            db_model: true,
            model_name: s(&route["model_name"]),
            upstream: s(&route["litellm_params"]["model"]),
            api_base: route["litellm_params"]["api_base"]
                .as_str()
                .map(str::to_owned),
            timeout: route["litellm_params"]["timeout"].as_number().cloned(),
            model_info: info,
            tag: Some(RowTag {
                node: s(&t["node"]),
                kind: s(&t["kind"]),
                id: s(&t["id"]),
                rev: t["rev"].as_str().map(str::to_owned),
            }),
        });
        self.log.push(format!("add {}", s(&route["model_name"])));
        if self.fault.as_deref() == Some("lost") {
            return Err("reply lost".into());
        }
        Ok(())
    }
    fn remove(&mut self, id: &str) -> Result<(), String> {
        let at = self.rows.iter().position(|r| r.id == id);
        let name = at.map_or(id.to_owned(), |i| self.rows[i].model_name.clone());
        self.log.push(format!("remove {name}"));
        if let Some(i) = at {
            self.rows.remove(i);
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct Age {
    row: usize,
    to: String,
}

#[derive(Deserialize)]
struct Step {
    readings: Vec<Read>,
    policies: BTreeMap<String, Policies>,
    fault: Option<String>,
    age: Option<Age>,
    now: i64,
    log: Vec<String>,
    summary: Option<Summary>,
    error: Option<String>,
    rows: Value,
}

#[derive(Deserialize)]
struct Scenario {
    name: String,
    rows: Vec<Row>,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Reconciled {
    scenarios: Vec<Scenario>,
    inventory: Vec<Value>,
}

fn reconciled() -> Reconciled {
    serde_json::from_str(include_str!("reconciled.json")).expect("reconciled.json")
}

/// Every step `reconcile.sh` ran through Node's `reconcile` makes the same
/// calls here, ends the same way and leaves the same rows, revs included.
#[test]
fn reconciles_as_node_does() {
    let r = reconciled();
    assert_eq!(r.scenarios.len(), 6);
    for s in r.scenarios {
        let mut gw = Fake {
            rows: s.rows,
            n: 0,
            fault: None,
            log: vec![],
        };
        for (i, step) in s.steps.into_iter().enumerate() {
            let at = format!("{} step {}", s.name, i + 1);
            if let Some(age) = &step.age {
                let row = &mut gw.rows[age.row];
                match age.to.as_str() {
                    "static" => row.db_model = false,
                    _ => {
                        if let Some(t) = &mut row.tag {
                            t.rev = None;
                        }
                    }
                }
            }
            gw.fault = step.fault.clone();
            gw.log.clear();
            let policies = |p: &Provider| {
                step.policies
                    .get(&format!("{}/{}", p.machine, p.kind))
                    .cloned()
            };
            let got = reconcile(
                &mut gw,
                &step.readings,
                &policies,
                &BTreeSet::new(),
                step.now,
            );
            assert_eq!(gw.log, step.log, "{at}: calls");
            match (got, &step.summary, &step.error) {
                (Ok(sum), Some(want), None) => assert_eq!(&sum, want, "{at}: summary"),
                (Err(e), None, Some(want)) => assert_eq!(&e, want, "{at}: error"),
                (got, _, _) => panic!("{at}: {got:?}"),
            }
            assert_eq!(
                serde_json::to_value(&gw.rows).expect("rows"),
                step.rows,
                "{at}: rows"
            );
        }
    }
}

/// The inventory refuses what Node's `syncInventory` refuses, and reads
/// the rest alike.
#[test]
fn reads_the_inventory_as_node_does() {
    let r = reconciled();
    assert_eq!(r.inventory.len(), 10);
    for case in r.inventory {
        let got = inventory(&case["body"]);
        match (&got, case.get("error")) {
            (Err(e), Some(want)) => assert_eq!(Some(e.as_str()), want.as_str()),
            (Ok(rows), None) => {
                assert_eq!(serde_json::to_value(rows).expect("rows"), case["rows"])
            }
            _ => panic!("{}: {got:?}", case["body"]),
        }
    }
}

/// `nodeReading`: only a connected machine's fresh report of a running
/// provider with a catalog answers; everything else keeps its routes.
#[test]
fn a_node_reading_answers_only_when_fresh_running_and_read() {
    let report = |connected: bool, running: bool, models: Value| {
        json!({
            "connected": connected,
            "received_at": "2026-12-18T00:00:00Z",
            "providers": [{
                "kind": "lemonade",
                "running": running,
                "loaded": [{"id": "Q", "max_context": 32768}],
                "models": models,
            }],
        })
    };
    let catalog = json!([
        {"id": "Q", "labels": ["tool-calling", "vision"], "downloaded": true},
        {"id": "E", "labels": ["embeddings"], "downloaded": false},
    ]);
    let now = 1_000_000.0;
    let fresh = Some(now - 1_000.0);
    let r = node_reading(
        "lemonade",
        Ok(&report(true, true, catalog.clone())),
        now,
        fresh,
    )
    .expect("a reading");
    assert!(r.reachable);
    assert_eq!(r.health.loaded[0].max_context, Some(32768));
    assert_eq!(
        r.models
            .iter()
            .map(|m| (
                m.id.as_str(),
                m.mode.as_str(),
                m.supports_tools,
                m.downloaded
            ))
            .collect::<Vec<_>>(),
        [("Q", "chat", true, true), ("E", "embedding", false, false)]
    );
    for (answer, received) in [
        (report(false, true, catalog.clone()), fresh),
        (report(true, false, catalog.clone()), fresh),
        (report(true, true, Value::Null), fresh),
        (
            report(true, true, catalog.clone()),
            Some(now - STALE_MS - 1.0),
        ),
        (json!({"connected": true, "providers": null}), fresh),
        (json!({"connected": true, "providers": []}), fresh),
    ] {
        let r = node_reading("lemonade", Ok(&answer), now, received).expect("a reading");
        assert!(!r.reachable, "{answer}");
    }
    assert!(
        !node_reading("lemonade", Err("down"), now, None)
            .expect("a reading")
            .reachable
    );
    assert!(node_reading("lemonade", Ok(&json!({"providers": 3})), now, None).is_err());
}
