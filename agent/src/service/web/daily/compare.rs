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
use super::*;
use std::{future::Future, pin::Pin};

type Run =
    for<'a> fn(&'a Value, PathBuf) -> Pin<Box<dyn Future<Output = &'static str> + Send + 'a>>;

pub(super) struct Spec {
    id: &'static str,
    module: &'static str,
    tab: &'static str,
    /// `DAEDALUS_<socket>_COMPARE_SOCKET`.
    socket: &'static str,
    run: Run,
}

const SPECS: &[Spec] = &[
    Spec {
        id: "database.garage.version",
        module: "database",
        tab: "garage",
        socket: "GARAGE_VERSION",
        run: |node, path| Box::pin(inputs::compare("database.garage.version", node, path)),
    },
    Spec {
        id: "database.postgres.version",
        module: "database",
        tab: "postgres",
        socket: "POSTGRES_VERSION",
        run: |node, path| Box::pin(inputs::compare("database.postgres.version", node, path)),
    },
    Spec {
        id: "monitoring.metrics.targets",
        module: "monitoring",
        tab: "metrics",
        socket: "MONITOR_TARGETS",
        run: |node, path| Box::pin(targets::compare(node, path)),
    },
];

#[derive(Clone)]
pub(in super::super) struct Compared(&'static Spec, PathBuf);

pub(super) fn configured(socket: impl Fn(&str) -> Option<PathBuf>) -> Vec<Compared> {
    SPECS
        .iter()
        .filter_map(|spec| {
            let path = socket(&format!("{}_COMPARE", spec.socket))?;
            // A disabled reader has nothing to compare.
            (path != Path::new("disabled")).then_some(Compared(spec, path))
        })
        .collect()
}

/// The compared inputs of the tab this request reads, if any.
pub(in super::super) fn select(all: &[Compared], msg: &Envelope) -> Vec<Compared> {
    if msg.id != TAB {
        return vec![];
    }
    all.iter()
        .filter(|Compared(spec, _)| msg.input == json!({"module":spec.module,"tab":spec.tab}))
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
        tokio::spawn(run(selected, request_id, reply));
    }
    Ok(Response::from_parts(parts, full(bytes)))
}

async fn run(selected: Vec<Compared>, request_id: String, reply: Value) {
    for Compared(spec, path) in selected {
        let value = &reply["value"];
        let data = &value["data"];
        if reply["version"] != 1
            || reply["requestId"] != request_id.as_str()
            || value["kind"] != spec.module
            || value["off"] == true
            || data["tab"] != spec.tab
        {
            continue;
        }
        let verdict = timeout(Duration::from_secs(10), (spec.run)(data, path))
            .await
            .unwrap_or("rust-failed");
        crate::service::comparisons::record(spec.id, verdict);
        if verdict == "match" {
            tracing::info!(input = spec.id, verdict, "dispatch comparison");
        } else {
            tracing::warn!(input = spec.id, verdict, "dispatch comparison");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn specs_are_the_catalog() {
        let ids: Vec<String> =
            serde_json::from_str(daedalus_controller_core::operations::COMPARED_INPUTS).unwrap();
        let mut specs: Vec<_> = SPECS.iter().map(|s| s.id.to_owned()).collect();
        let mut ids = ids;
        specs.sort();
        ids.sort();
        assert_eq!(specs, ids);
    }
    #[test]
    fn generic_inputs_agree_with_their_table() {
        for spec in SPECS {
            if let Some(i) = inputs::SPECS.iter().find(|i| i.id == spec.id) {
                assert_eq!(
                    (i.module, i.tab, i.tag),
                    (spec.module, spec.tab, spec.socket)
                );
            }
        }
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
