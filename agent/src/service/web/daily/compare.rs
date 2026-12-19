//! `both` for a tab input (`site/dispatch.json`): the app computes the input
//! as for `node` and its reply goes to the browser unchanged; the controller
//! then reads the same input through its own reader, off the request's path,
//! and logs one verdict, `match`, `mismatch` or `rust-failed`, with the
//! input's id. Never the tab, the input or either value.
//!
//! The two reads are separate samples of a live source a moment apart, so a
//! value that moves between them (a counter, an age) is a `mismatch` the
//! reader did not cause: an input joins `SPECS` with the fields it fills, and
//! a verdict is read against how fast those fields move.
//!
//! `SPECS` and `controller-core/catalog/compared-inputs.json` list the same
//! ids (a test holds them equal); the evaluation and the controller's start
//! refuse `both` for any other input.
//!
//! The inputs of `inputs.rs` are compared by filling a copy of the app's
//! reply (`inputs::compare`); this table holds the others.
use super::*;
use std::{future::Future, pin::Pin};

type Run = for<'a> fn(
    &'static str,
    &'a Value,
    PathBuf,
) -> Pin<Box<dyn Future<Output = Verdict> + Send + 'a>>;

/// A comparison's word, and for a mismatch where the two sides part: JSON
/// pointers, never a value.
pub(super) struct Verdict {
    pub(super) word: &'static str,
    pub(super) at: Option<String>,
}

impl From<&'static str> for Verdict {
    fn from(word: &'static str) -> Self {
        Verdict { word, at: None }
    }
}

struct Spec {
    id: &'static str,
    module: &'static str,
    tab: &'static str,
    /// `DAEDALUS_<socket>_COMPARE_SOCKET`.
    socket: &'static str,
    run: Run,
}

const SPECS: &[Spec] = &[Spec {
    id: "monitoring.metrics.targets",
    module: "monitoring",
    tab: "metrics",
    socket: "MONITOR_TARGETS",
    run: |_, node, path| Box::pin(async { targets::compare(node, path).await.into() }),
}];

/// Every compared input: this table's and `inputs.rs`'s.
fn all() -> impl Iterator<Item = Spec> {
    let own = SPECS.iter().map(|s| Spec { ..*s });
    let generic = inputs::SPECS
        .iter()
        .chain(inputs::modules::SPECS)
        .chain(inputs::releases::SPECS)
        .map(|s| Spec {
            id: s.id,
            module: s.module,
            tab: s.tab,
            socket: s.tag,
            run: |id, node, path| Box::pin(inputs::compare(id, node, path)),
        });
    own.chain(generic)
}

#[derive(Clone)]
pub(in super::super) struct Compared {
    id: &'static str,
    module: &'static str,
    tab: &'static str,
    run: Run,
    path: PathBuf,
}

pub(super) fn configured(socket: impl Fn(&str) -> Option<PathBuf>) -> Vec<Compared> {
    all()
        .filter_map(|spec| {
            let path = socket(&format!("{}_COMPARE", spec.socket))?;
            // A disabled reader has nothing to compare.
            (path != Path::new("disabled")).then_some(Compared {
                id: spec.id,
                module: spec.module,
                tab: spec.tab,
                run: spec.run,
                path,
            })
        })
        .collect()
}

/// The compared inputs of the tab this request reads, if any.
pub(in super::super) fn select(all: &[Compared], msg: &Envelope) -> Vec<Compared> {
    // A direct operation whose reply is one tab is that tab's (`inputs::DIRECT`).
    let direct = inputs::direct_tab(&msg.id, &msg.input);
    if msg.id != TAB && direct.is_none() {
        return vec![];
    }
    all.iter()
        .filter(|c| match direct {
            Some(tab) => tab == (c.module, c.tab),
            None => msg.input == json!({"module":c.module,"tab":c.tab}),
        })
        .cloned()
        .collect()
}
/// Node's tab reply, after any `rust` inputs were filled, goes on as it is.
/// On a 200 that is the tab asked for, each compared input runs once, after
/// the reply is in hand.
pub(in super::super) async fn compose(
    selected: Vec<Compared>,
    request_id: String,
    response: Response<Body>,
) -> Result<Response<Body>> {
    if selected.is_empty() || response.status() != StatusCode::OK {
        return Ok(response);
    }
    let (parts, body) = response.into_parts();
    let bytes = timeout(Duration::from_secs(3), bounded_bytes(body, 2 * 1024 * 1024)).await??;
    if let Ok(reply) = serde_json::from_slice::<Value>(&bytes) {
        tokio::spawn(inputs::with_snapshot(run(selected, request_id, reply)));
    }
    Ok(Response::from_parts(parts, full(bytes)))
}

async fn run(selected: Vec<Compared>, request_id: String, reply: Value) {
    for spec in selected {
        let value = &reply["value"];
        // A direct operation's reply is the tab's data itself.
        let whole = inputs::is_direct(spec.module, spec.tab);
        let data = if whole { value } else { &value["data"] };
        if reply["version"] != 1
            || reply["requestId"] != request_id.as_str()
            || (!whole
                && (value["kind"] != spec.module
                    || value["off"] == true
                    || data["tab"] != spec.tab))
        {
            continue;
        }
        judge(spec, data).await;
    }
}

/// One compared input of a reply: its verdict, recorded and logged by id.
async fn judge(spec: Compared, data: &Value) {
    let Verdict { word: verdict, at } = timeout(
        Duration::from_secs(10),
        (spec.run)(spec.id, data, spec.path),
    )
    .await
    .unwrap_or_else(|_| "rust-failed".into());
    crate::service::comparisons::record(spec.id, verdict);
    if verdict == "match" {
        tracing::info!(input = spec.id, verdict, "dispatch comparison");
    } else if let Some(at) = at {
        // Where, never what, as an operation's mismatch says it.
        tracing::warn!(input = spec.id, verdict, at = %at, "dispatch comparison");
    } else {
        tracing::warn!(input = spec.id, verdict, "dispatch comparison");
    }
}

/// The compared inputs of a native-app view (`views.rs`), named as a tab.
pub(super) fn select_view(all: &[Compared], module: &str, tab: &str) -> Vec<Compared> {
    all.iter()
        .filter(|c| c.module == module && c.tab == tab)
        .cloned()
        .collect()
}

/// A view's reply is its data itself: each compared input judges it once.
pub(super) async fn view(selected: Vec<Compared>, reply: Value) {
    inputs::with_snapshot(async {
        for spec in selected {
            judge(spec, &reply).await;
        }
    })
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn specs_are_the_catalog() {
        let ids: Vec<String> =
            serde_json::from_str(daedalus_controller_core::operations::COMPARED_INPUTS).unwrap();
        let mut specs: Vec<_> = all().map(|s| s.id.to_owned()).collect();
        let mut ids = ids;
        specs.sort();
        ids.sort();
        assert_eq!(specs, ids);
    }
    #[test]
    fn selection_is_exact() {
        let all = configured(|key| (key == "MONITOR_TARGETS_COMPARE").then(|| "/s".into()));
        assert_eq!(all.len(), 1);
        assert!(configured(|_| Some("disabled".into())).is_empty());
        let msg = |id: &str, input: Value| Envelope {
            id: id.into(),
            version: 1,
            revision: "r".into(),
            request_id: "q".into(),
            input,
        };
        let tab = json!({"module":"monitoring","tab":"metrics"});
        assert_eq!(select(&all, &msg(TAB, tab.clone())).len(), 1);
        assert!(select(&all, &msg("other.read", tab)).is_empty());
        assert!(select(&all, &msg(TAB, json!({"module":"monitoring","tab":"logs"}))).is_empty());
        assert!(select(
            &all,
            &msg(TAB, json!({"module":"monitoring","tab":"metrics","x":1}))
        )
        .is_empty());
    }
}
