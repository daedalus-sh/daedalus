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
        let plan = plan(&case.readings, &policies, &case.existing);
        assert_eq!(
            serde_json::to_value(&plan).expect("a plan"),
            case.plan,
            "{}",
            case.name
        );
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
