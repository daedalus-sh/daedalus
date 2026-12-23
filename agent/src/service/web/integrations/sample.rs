//! The box's half of the sample integration (crate::integrations::sample).
use super::*;
use serde_json::json;
use std::sync::Mutex;

pub(crate) const ROWS: Table = Table::Kept("sample_rows", &["key"]);
pub(crate) const DETAIL: Table = Table::Kept("sample_detail", &["key", "n"]);
/// A row of `DETAIL`.
pub(crate) const DETAIL_ROW: &str = r#"{"key":"k","n":1}"#;

/// The last body heard.
static HEARD: Mutex<Option<Value>> = Mutex::new(None);

pub(crate) fn heard() -> Option<Value> {
    HEARD.lock().unwrap().clone()
}

pub(crate) const PART: Part = Part {
    check: |b| match b["key"].is_string() {
        true => Ok(()),
        false => Err("a sample names its key".into()),
    },
    heard: |_, b, _| *HEARD.lock().unwrap() = Some(b.clone()),
    forget: || *HEARD.lock().unwrap() = None,
    keeper: || Box::new(Rows),
    tables: &[ROWS, DETAIL],
    operations: &[
        ("sample.now", |_, _| {
            Box::pin(async { super::super::operations::output(&heard()) })
        }),
        // A request with an answer, by the key the client gives.
        ("sample.key", |_, asked| {
            Box::pin(async move {
                let key = asked["key"].as_str().ok_or(OpError::Invalid)?;
                let held = heard().filter(|b| b["key"] == key);
                super::super::operations::output(&held.map(|b| b["n"].clone()))
            })
        }),
    ],
    writes: &[(
        "sample.name",
        WriteOp {
            check: |v| Ok(json!({"key": v["key"].as_str().ok_or("a key")?})),
            run: |t, v| t.write(vec![Write::put(ROWS, row(&v.to_string()))]),
        },
    )],
    door: Some(Door {
        path: "/mcp/sample",
        server: r#"{"serverInfo":{"name":"sample","version":"1"}}"#,
        tools: &[],
    }),
    page: Some(Page {
        category: "gaming",
        tab: "sample",
        read: |_, _| {
            Box::pin(async { super::super::operations::output(&json!({"last": heard()})) })
        },
    }),
};

fn row(text: &str) -> J {
    parse(text).expect("a row")
}

struct Rows;
impl Keeper for Rows {
    fn keep(&mut self, t: &mut dyn Tables, _: &str, body: &J, _: f64) -> Result<()> {
        let J::Obj(fields) = body else { return Ok(()) };
        let key = at(fields, "key").cloned().unwrap_or(J::Null);
        let key = J::Obj(vec![
            (s16("key"), key),
            (s16("updated_at"), jsonb::now()),
            (s16("kept"), J::Num(1.0)),
        ]);
        t.write(vec![
            Write::put(ROWS, key),
            Write::put(DETAIL, body.clone()),
        ])
    }
}
