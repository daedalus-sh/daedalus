//! Project model labels, tool descriptions and collection sizes only.
//! Never copy tool code, connections, files or users.
use super::projection::{rows, text, Projection};
use serde_json::{json, Value};

const REFUSED: &str = "Open WebUI refused the admin API. It needs a key from Account → API Keys, in stacks/daedalus/service-keys.sops as OPENWEBUI_KEY.";

fn model(row: &Value) -> Value {
    let id = text(&row["id"]).unwrap_or_else(|| "?".into());
    let name = text(&row["name"]);
    json!({"kind":"model", "name":name.as_ref().unwrap_or(&id), "detail":id, "flag":false})
}

fn collection(row: &Value) -> Option<Value> {
    let files = if row["file_count"].is_null() {
        0
    } else {
        row["file_count"].as_u64()?
    };
    let suffix = if files == 1 { "" } else { "s" };
    Some(json!({
        "kind":"knowledge",
        "name":text(&row["name"]).as_deref().unwrap_or("?"),
        "detail":format!("{files} file{suffix}"),
        "flag":files == 0
    }))
}

fn tool(row: &Value) -> Value {
    json!({
        "kind":"tool",
        "name":text(&row["name"]).as_deref().unwrap_or("?"),
        "detail":text(&row["meta"]["description"]).unwrap_or_default(),
        "flag":false
    })
}

/// Input order matches usage, version/updates, models, knowledge, tools.
/// The published URL, release gap and image freshness come from other bindings.
pub fn project(replies: [Option<&[u8]>; 5]) -> Option<Value> {
    let [usage, version, models, knowledge, tools] = replies;
    let mut p = Projection::default();
    let generating = p.read("usage", usage, |v| {
        let ids = v["model_ids"].as_array()?;
        ids.iter().all(Value::is_string).then_some(ids.len())
    });
    let (version, latest) = p
        .read("version", version, |v| {
            v.is_object()
                .then(|| (text(&v["current"]), text(&v["latest"])))
        })
        .unwrap_or_default();
    let mut reach = p
        .read("models", models, |v| {
            Some(rows(&v["data"])?.iter().map(model).collect::<Vec<_>>())
        })
        .unwrap_or_default();
    let models = reach.len();
    let collections = p
        .read("knowledge", knowledge, |v| {
            rows(&v["items"])?
                .iter()
                .map(collection)
                .collect::<Option<Vec<_>>>()
        })
        .unwrap_or_default();
    let tools = p.read("tools", tools, |v| {
        Some(rows(v)?.iter().map(tool).collect::<Vec<_>>())
    });
    let note = tools.is_none().then_some(REFUSED);
    let tools = tools.unwrap_or_default();
    let counts = json!({"models":models, "tools":tools.len(), "knowledge":collections.len()});
    reach.extend(tools);
    reach.extend(collections);
    p.finish(json!({
        "version":version, "selfLatest":latest, "generating":generating,
        "reach":reach, "counts":counts, "note":note
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_knowledge_does_not_drop_the_tool_list() {
        let tool =
            br#"[{"content":"private","meta":{"description":"Authorization: Bearer private"}}]"#;
        let v = project([
            Some(br#"{"model_ids":["private"]}"#),
            None,
            Some(br#"{"data":[[]]}"#),
            Some(br#"{"items":[{"file_count":-1}]}"#),
            Some(tool),
        ])
        .unwrap();
        assert_eq!(v["unavailable"], json!(["version", "models", "knowledge"]));
        assert_eq!(v["data"]["generating"], 1);
        assert_eq!(v["data"]["counts"]["tools"], 1);
        assert!(v["data"]["note"].is_null());
        assert!(!v.to_string().contains("private"));
    }
}
