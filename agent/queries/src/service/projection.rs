//! A failed endpoint must neither erase its siblings nor look like an empty
//! inventory. Keep the reason local and return only the endpoint's fixed ID.
use serde::de::{Deserializer, MapAccess, Visitor};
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

/// A JSON object read in the order a browser iterates it: integer keys
/// ascending, then the rest as sent. Anything other than an object reads as
/// empty, as `Object.values` of a missing bucket does.
pub(super) struct Ordered<T>(pub(super) Vec<(String, T)>);
impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for Ordered<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V<T>(std::marker::PhantomData<T>);
        macro_rules! empty {
            ($($f:ident: $t:ty),*) => {$(
                fn $f<E: serde::de::Error>(self, _: $t) -> Result<Ordered<T>, E> {
                    Ok(Ordered(vec![]))
                }
            )*};
        }
        impl<'de, T: serde::Deserialize<'de>> Visitor<'de> for V<T> {
            type Value = Ordered<T>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("any JSON value")
            }
            empty!(visit_bool: bool, visit_i64: i64, visit_u64: u64, visit_f64: f64, visit_str: &str);
            fn visit_unit<E: serde::de::Error>(self) -> Result<Ordered<T>, E> {
                Ok(Ordered(vec![]))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut s: A,
            ) -> Result<Ordered<T>, A::Error> {
                while s.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                Ok(Ordered(vec![]))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Ordered<T>, A::Error> {
                let mut out: Vec<(String, T)> = vec![];
                while let Some((k, v)) = m.next_entry::<String, T>()? {
                    if out.len() >= 1024 {
                        return Err(serde::de::Error::custom("too many entries"));
                    }
                    // A repeated key keeps its first position and its last value.
                    match out.iter_mut().find(|(o, _)| *o == k) {
                        Some(slot) => slot.1 = v,
                        None => out.push((k, v)),
                    }
                }
                let index = |k: &str| {
                    (k == "0" || (!k.starts_with('0') && k.bytes().all(|b| b.is_ascii_digit())))
                        .then(|| k.parse::<u32>().ok().filter(|n| *n < u32::MAX))
                        .flatten()
                };
                out.sort_by_key(|(k, _)| index(k).map_or((1, 0), |n| (0, n)));
                Ok(Ordered(out))
            }
        }
        d.deserialize_any(V(std::marker::PhantomData))
    }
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
