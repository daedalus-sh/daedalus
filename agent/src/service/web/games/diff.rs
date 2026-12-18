//! lib/league/diff.ts: a structural diff of two JSON values, for the
//! frames a game keeps between its full bodies. Objects and same-length
//! arrays are walked key by key in JavaScript's property order; anything
//! else that differs is replaced whole. The diff is the object Node stores,
//! `{ set: [[path, value]…], del: [path…] }`.
use super::super::reports::{index_key, stringify, J};

/// `Object.keys(o)`: array-index keys ascending, then the rest as inserted.
pub(super) fn js_keys(fields: &[(Vec<u16>, J)]) -> Vec<&(Vec<u16>, J)> {
    let mut indices: Vec<(u32, &(Vec<u16>, J))> = fields
        .iter()
        .filter_map(|f| index_key(&f.0).map(|n| (n, f)))
        .collect();
    indices.sort_by_key(|(n, _)| *n);
    let mut out: Vec<_> = indices.into_iter().map(|(_, f)| f).collect();
    out.extend(fields.iter().filter(|f| index_key(&f.0).is_none()));
    out
}

fn has<'a>(fields: &'a [(Vec<u16>, J)], key: &[u16]) -> Option<&'a J> {
    fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn same(a: &J, b: &J) -> bool {
    match (a, b) {
        (J::Arr(_) | J::Obj(_), J::Arr(_) | J::Obj(_)) => stringify(Some(a)) == stringify(Some(b)),
        _ => a == b,
    }
}

#[derive(Default)]
pub(super) struct Diff {
    set: Vec<(Vec<J>, J)>,
    del: Vec<Vec<J>>,
}

impl Diff {
    pub(super) fn is_empty(&self) -> bool {
        self.set.is_empty() && self.del.is_empty()
    }
    /// The object Node stores.
    pub(super) fn to_j(&self) -> J {
        let path = |p: &[J]| J::Arr(p.to_vec());
        J::Obj(vec![
            (
                "set".encode_utf16().collect(),
                J::Arr(
                    self.set
                        .iter()
                        .map(|(p, v)| J::Arr(vec![path(p), v.clone()]))
                        .collect(),
                ),
            ),
            (
                "del".encode_utf16().collect(),
                J::Arr(self.del.iter().map(|p| path(p)).collect()),
            ),
        ])
    }
}

pub(super) fn diff(a: &J, b: &J) -> Diff {
    let mut out = Diff::default();
    walk(a, b, &mut vec![], &mut out);
    out
}

fn walk(a: &J, b: &J, path: &mut Vec<J>, out: &mut Diff) {
    match (a, b) {
        (J::Arr(x), J::Arr(y)) if x.len() == y.len() => {
            for (i, (x, y)) in x.iter().zip(y).enumerate() {
                path.push(J::Num(i as f64));
                walk(x, y, path, out);
                path.pop();
            }
        }
        (J::Obj(x), J::Obj(y)) => {
            for (k, _) in js_keys(x) {
                if has(y, k).is_none() {
                    let mut p = path.clone();
                    p.push(J::Str(k.clone()));
                    out.del.push(p);
                }
            }
            for (k, v) in js_keys(y) {
                path.push(J::Str(k.clone()));
                match has(x, k) {
                    None => out.set.push((path.clone(), v.clone())),
                    Some(old) => walk(old, v, path, out),
                }
                path.pop();
            }
        }
        _ => {
            if !same(a, b) {
                out.set.push((path.clone(), b.clone()));
            }
        }
    }
}
