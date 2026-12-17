//! Validate Age of Empires operation batches and replay one complete, ordered League game from a single enrolled node.
//! Frame numbers are global to the game. Deltas refer only to the previous
//! body for their (kind, key). Never feed a filtered SQL result into this.
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

const MAX_BODY: usize = 1 << 20;
const MAX_KEYS: usize = 128;
const MAX_GAME: usize = 16 << 20;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Sequence,
    Limit,
    Invalid,
    MissingBase,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Step {
    Key(String),
    Index(usize),
}
type Path = Vec<Step>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delta {
    set: Vec<(Path, Value)>,
    del: Vec<Path>,
}

fn parent<'a>(mut at: &'a mut Value, path: &[Step]) -> Result<&'a mut Value, Error> {
    for step in path {
        at = match step {
            Step::Key(k) => at.get_mut(k),
            Step::Index(n) => at.get_mut(*n),
        }
        .ok_or(Error::Invalid)?;
    }
    Ok(at)
}

impl Delta {
    fn apply(self, mut body: Value) -> Result<Value, Error> {
        for (path, value) in self.set {
            let Some((last, rest)) = path.split_last() else {
                body = value;
                continue;
            };
            let target = parent(&mut body, rest)?;
            match last {
                Step::Key(k) => {
                    target
                        .as_object_mut()
                        .ok_or(Error::Invalid)?
                        .insert(k.clone(), value);
                }
                Step::Index(n) => *target.get_mut(*n).ok_or(Error::Invalid)? = value,
            }
        }
        for path in self.del {
            let Some((Step::Key(k), rest)) = path.split_last() else {
                return Err(Error::Invalid);
            };
            parent(&mut body, rest)?
                .as_object_mut()
                .and_then(|o| o.remove(k))
                .ok_or(Error::Invalid)?;
        }
        Ok(body)
    }
}

struct Base {
    body: Value,
    bytes: usize,
}

#[derive(Default)]
pub struct LeagueReplay {
    next: u64,
    bytes: usize,
    bases: BTreeMap<(String, String), Base>,
}

// Bound nested growth across successive shallow patches before committing
// a frame. The JSON parser already limits the depth of each incoming row.
fn check_depth(value: &Value, depth: usize) -> Result<(), Error> {
    if depth > 96 {
        return Err(Error::Limit);
    }
    match value {
        Value::Array(a) => a.iter().try_for_each(|v| check_depth(v, depth + 1)),
        Value::Object(o) => o.values().try_for_each(|v| check_depth(v, depth + 1)),
        _ => Ok(()),
    }
}

impl LeagueReplay {
    /// Invalid rows leave both the cursor and all prior bases unchanged.
    pub fn push(
        &mut self,
        n: u64,
        kind: &str,
        key: &str,
        full: bool,
        json: &[u8],
    ) -> Result<&Value, Error> {
        if n != self.next {
            return Err(Error::Sequence);
        }
        if json.len() > MAX_BODY || kind.len() > 64 || key.len() > 4096 {
            return Err(Error::Limit);
        }
        let stream = (kind.to_owned(), key.to_owned());
        let prev = self.bases.get(&stream);
        if prev.is_none() && self.bases.len() >= MAX_KEYS {
            return Err(Error::Limit);
        }
        let body = if full {
            serde_json::from_slice(json).map_err(|_| Error::Invalid)?
        } else {
            let base = prev.ok_or(Error::MissingBase)?;
            let patch: Delta = serde_json::from_slice(json).map_err(|_| Error::Invalid)?;
            patch.apply(base.body.clone())?
        };
        check_depth(&body, 0)?;
        let bytes = serde_json::to_vec(&body).map_err(|_| Error::Invalid)?.len();
        let total = self.bytes - prev.map_or(0, |b| b.bytes) + bytes;
        if bytes > MAX_BODY || total > MAX_GAME {
            return Err(Error::Limit);
        }
        self.bases.insert(stream.clone(), Base { body, bytes });
        self.next += 1;
        self.bytes = total;
        Ok(&self.bases[&stream].body)
    }
}

/// Validate before replacing any stored recording. The node hides other
/// players' actions in ranked games without renumbering surviving actions.
/// A zero first index means a complete replay starts here.
pub fn aoe_batch(body: &Value) -> Result<&[Value], Error> {
    fn index(value: &Value) -> Result<i32, Error> {
        let n = value.as_f64().ok_or(Error::Invalid)?;
        if n.fract() != 0.0 || !(0.0..i32::MAX as f64).contains(&n) {
            return Err(Error::Invalid);
        }
        Ok(n as i32)
    }
    let first = index(&body["first"])?;
    let ops = body["ops"].as_array().ok_or(Error::Invalid)?;
    if ops.is_empty() || index(&ops[0]["i"])? != first {
        return Err(Error::Invalid);
    }
    let mut prior = -1;
    for op in ops {
        let i = index(&op["i"])?;
        if i <= prior {
            return Err(Error::Invalid);
        }
        prior = i;
    }
    Ok(ops)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn ranked_operations_can_skip_but_never_rewind() {
        for (first, indices, valid) in [
            (0, json!([0, 2]), true),
            (6, json!([6, 9, 10]), true),
            (0, json!([]), false),
            (0, json!([1]), false),
            (0, json!([0, 0]), false),
            (0, json!([0, 2, 1]), false),
            (0, json!([0, 0.5]), false),
            (0, json!([0, i32::MAX]), false),
            (-1, json!([-1]), false),
        ] {
            let ops: Vec<_> = indices
                .as_array()
                .unwrap()
                .iter()
                .map(|i| json!({"i": i}))
                .collect();
            assert_eq!(aoe_batch(&json!({"first": first,"ops":ops})).is_ok(), valid);
        }
    }

    #[test]
    fn interleaved_keys_and_failed_rows_do_not_change_the_base() {
        let mut r = LeagueReplay::default();
        let base = br#"{"a":[{"n":1}],"gone":true}"#;
        let patch = br#"{"set":[[["a",0,"n"],2],[["extra"],null]],"del":[["gone"]]}"#;
        assert_eq!(
            r.push(0, "live", "x", false, patch),
            Err(Error::MissingBase)
        );
        r.push(0, "live", "x", true, base).unwrap();
        r.push(1, "other", "x", true, b"null").unwrap();
        for n in [1, 3] {
            assert_eq!(r.push(n, "live", "x", false, patch), Err(Error::Sequence));
        }
        for bad in [
            r#"{"set":[[["a"],[]],[["a",1],2]],"del":[]}"#,
            r#"{"set":[],"del":[["a",0]]}"#,
            r#"{"set":[[["a","0"],0]],"del":[]}"#,
        ] {
            assert_eq!(
                r.push(2, "live", "x", false, bad.as_bytes()),
                Err(Error::Invalid)
            );
        }
        assert_eq!(
            r.push(2, "live", "x", false, patch).unwrap(),
            &json!({"a":[{"n":2}],"extra":null})
        );
        assert_eq!(
            r.push(3, "live", "x", false, br#"{"set":[[[],false]],"del":[]}"#)
                .unwrap(),
            &json!(false)
        );
    }

    #[test]
    fn bounded_across_frames() {
        let mut r = LeagueReplay::default();
        assert_eq!(
            r.push(0, "live", "x", true, &vec![b' '; MAX_BODY + 1]),
            Err(Error::Limit)
        );
        for i in 0..MAX_KEYS {
            r.push(i as u64, "live", &i.to_string(), true, b"{}")
                .unwrap();
        }
        assert_eq!(
            r.push(MAX_KEYS as u64, "live", "extra", true, b"{}"),
            Err(Error::Limit)
        );
        r.push(MAX_KEYS as u64, "live", "0", true, b"null").unwrap();
    }
}
