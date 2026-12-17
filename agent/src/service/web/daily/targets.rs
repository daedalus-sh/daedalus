//! Monitoring › Metrics' scrape targets: Prometheus's HTTP API, read by the
//! metrics reader with a fixed frame (`daedalus_queries::targets`). The
//! three fields `loadTargets` fills, and a state of their own beside the
//! tab's metric state: an unanswered API is `unavailable`, never "no
//! targets", and a switched-off monitoring module is `disabled`.
use super::*;
use daedalus_queries::targets;

pub(super) async fn populate(
    data: &mut Value,
    prom: Option<PathBuf>,
    path: PathBuf,
    time: Daily,
) -> Result<()> {
    ensure!(
        data["targetsState"] == "pending"
            && data["targetsUp"].is_null()
            && data["targetsDown"].is_null()
            && data["down"] == json!([]),
        "unexpected targets input"
    );
    let disabled = path == Path::new("disabled");
    let metrics = async {
        match prom {
            Some(socket) => paired::Tab::Metrics.populate(data, socket, time).await,
            None => Ok(()),
        }
    };
    let read = async {
        if disabled {
            return None;
        }
        read(path).await
    };
    let (metrics, reply) = tokio::join!(metrics, read);
    metrics?;
    apply(data, disabled, reply);
    Ok(())
}
async fn read(path: PathBuf) -> Option<Value> {
    let bytes = timeout(
        Duration::from_secs(3),
        read_fixed(path, targets::FRAME, targets::REPLY),
    )
    .await
    .ok()?
    .ok()?;
    targets::decode(&bytes)
}
/// The fields this input fills, as `compare` matches them.
const FIELDS: [&str; 3] = ["targetsUp", "targetsDown", "down"];
/// `both`: the reader's own read against what Node put in the same three
/// fields. Only the verdict leaves.
pub(super) async fn compare(node: &Value, path: PathBuf) -> &'static str {
    let Some(reply) = read(path).await else {
        return "rust-failed";
    };
    let mut data = json!({"targetsState":"pending","targetsUp":null,"targetsDown":null,"down":[]});
    apply(&mut data, false, Some(reply));
    if FIELDS.iter().all(|f| data[f] == node[f]) {
        "match"
    } else {
        "mismatch"
    }
}
fn apply(data: &mut Value, disabled: bool, reply: Option<Value>) {
    data["targetsState"] = json!(match (&reply, disabled) {
        (_, true) => "disabled",
        (Some(_), _) => "available",
        (None, _) => "unavailable",
    });
    if let Some(Value::Object(t)) = reply {
        data["targetsUp"] = t["up"].clone();
        data["targetsDown"] = t["down"].clone();
        data["down"] = t["list"].clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pending() -> Value {
        json!({"targetsState":"pending","targetsUp":null,"targetsDown":null,"down":[],"version":"3"})
    }
    #[test]
    fn unavailable_is_not_no_targets() {
        let mut data = pending();
        apply(&mut data, false, None);
        assert_eq!(data["targetsState"], "unavailable");
        assert!(data["targetsUp"].is_null() && data["down"] == json!([]));
        let mut data = pending();
        apply(&mut data, true, None);
        assert_eq!(data["targetsState"], "disabled");
        let mut data = pending();
        apply(&mut data, false, Some(Value::Null));
        assert_eq!(data["targetsState"], "available");
        assert!(data["targetsUp"].is_null());
        assert_eq!(data["version"], "3");
    }

    /// Node's own answers: `fixtures/targets.json` is written by running the
    /// real `loadMetrics` over each recorded reply (`fixtures/targets.sh`).
    /// The reader's projection, through the controller, must give the same
    /// three fields; the one intentional difference (a credential shape in
    /// `lastError` is redacted) is its own case.
    #[test]
    fn every_recorded_reply_matches_node() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/service/web/fixtures");
        let cases: Value =
            serde_json::from_slice(&std::fs::read(dir.join("targets.json")).unwrap()).unwrap();
        let cases = cases.as_array().unwrap();
        assert!(cases.len() >= 8);
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let reply = match &case["body"] {
                // getJson answered null: the API failed.
                Value::Null => None,
                body => targets::project(body.to_string().as_bytes())
                    .and_then(|bytes| targets::decode(&bytes)),
            };
            let mut data = pending();
            apply(&mut data, false, reply);
            let mut got = json!({
                "targetsUp": data["targetsUp"],
                "targetsDown": data["targetsDown"],
                "down": data["down"],
            });
            let want = &case["expected"];
            if name == "credential-in-error" {
                assert_ne!(&got, want);
                assert!(!got.to_string().contains("hunter2hunter2hunter2"));
                got["down"][0]["error"] = want["down"][0]["error"].clone();
            }
            assert_eq!(&got, want, "{name}");
        }
    }
}
