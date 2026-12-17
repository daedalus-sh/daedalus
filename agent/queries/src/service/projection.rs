//! A failed endpoint must neither erase its siblings nor look like an empty
//! inventory. Keep the reason local and return only the endpoint's fixed ID.
use serde_json::{json, Value};

const BODY: usize = 1024 * 1024;
const ROWS: usize = 1024;

#[derive(Default)]
pub(super) struct Projection {
    unavailable: Vec<&'static str>,
}

impl Projection {
    pub(super) fn read<T>(
        &mut self,
        name: &'static str,
        bytes: Option<&[u8]>,
        project: impl FnOnce(&Value) -> Option<T>,
    ) -> Option<T> {
        let result = bytes
            .filter(|b| b.len() <= BODY)
            .and_then(|b| serde_json::from_slice(b).ok())
            .as_ref()
            .and_then(project);
        if result.is_none() {
            self.unavailable.push(name);
        }
        result
    }

    pub(super) fn finish(self, data: Value) -> Option<Value> {
        let result = json!({"data":data, "unavailable":self.unavailable});
        (serde_json::to_vec(&result).ok()?.len() <= 256 * 1024).then_some(result)
    }
}

pub(super) fn rows(v: &Value) -> Option<&[Value]> {
    let list = v.as_array()?;
    (list.len() <= ROWS && list.iter().all(Value::is_object)).then_some(list)
}

// Only projected text is allowed out. Never stringify nested service values.
pub(super) fn text(v: &Value) -> Option<String> {
    v.as_str().map(daedalus_redact::redact)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolate_excess_and_bound_the_reply() {
        let mut p = Projection::default();
        let body = vec![b' '; BODY + 1];
        assert!(p.read("body", Some(&body), |_| Some(true)).is_none());
        assert!(rows(&json!(vec![json!({}); ROWS + 1])).is_none());
        assert!(rows(&json!([[]])).is_none());
        assert!(p.finish(json!({"text": "x".repeat(256 * 1024)})).is_none());
    }
}
