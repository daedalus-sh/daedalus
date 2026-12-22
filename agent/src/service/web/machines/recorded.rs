//! The recorded replies (fixtures/{machines,frames,aoe}.json) beside this
//! code's: the fields each source answers for itself, left out when a test
//! compares the two.

use super::*;

/// Fields of a reply that describe the source that answered rather than
/// the data, so each side's is its own (spec 4: volatile fields, listed
/// with their reason):
///
/// - `league.history` `storage` (2026-12-17): the size and row count of the
///   League tables. Node reads PostgreSQL's (`pg_total_relation_size`,
///   `n_live_tup`, an estimate); the controller its store's copy. Every
///   other byte is compared; the two lists must name the same tables.
/// - `aoe.history` `storage` (2026-12-17): the same, for the Age of Empires
///   tables (aoe_clients, aoe_games, aoe_ops).
/// - `league.match` `keys` (2026-12-17): how many frames each key of the
///   game has, and their bytes. Node groups them in PostgreSQL, in no
///   order, and sizes each body as PostgreSQL stores it
///   (`pg_column_size`); the controller sizes its copy's text. Every other
///   byte is compared; the two lists must hold the same keys and counts.
///
/// True when `rust` is Node's reply byte for byte apart from those fields.
pub(in super::super) fn own_fields(id: &str, rust: &[u8], legacy: &[u8]) -> bool {
    if id == "league.match" {
        return frame_keys(rust, legacy);
    }
    if id != "league.history" && id != "aoe.history" {
        return false;
    }
    const TAG: &[u8] = br#","storage":["#;
    let find = |body: &[u8]| body.windows(TAG.len()).rposition(|w| w == TAG);
    let (Some(r), Some(l)) = (find(rust), find(legacy)) else {
        return false;
    };
    if rust[..r] != legacy[..l] {
        return false;
    }
    // The array, then the value's and the envelope's closing braces.
    let tables = |tail: &[u8]| -> Option<Vec<String>> {
        let tail = tail.strip_suffix(b"}}")?;
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        #[allow(dead_code)]
        struct Size {
            table: String,
            bytes: f64,
            rows: f64,
        }
        let mut names: Vec<String> = serde_json::from_slice::<Vec<Size>>(tail)
            .ok()?
            .into_iter()
            .map(|s| s.table)
            .collect();
        names.sort();
        Some(names)
    };
    let at = TAG.len() - 1;
    matches!(
        (tables(&rust[r + at..]), tables(&legacy[l + at..])),
        (Some(a), Some(b)) if a == b
    )
}

/// `league.match` beside Node: the replies equal with `keys` emptied, and
/// the two `keys` lists name the same (kind, key, count)s.
fn frame_keys(rust: &[u8], legacy: &[u8]) -> bool {
    type Keys = Vec<(Vec<u16>, Vec<u16>, u64)>;
    // The reply with its `keys` taken out, and what they held.
    let split = |body: &[u8]| -> Option<(String, Keys)> {
        let text = std::str::from_utf8(body).ok()?;
        let mut envelope = parse(text)?;
        // Only a reply this model writes back as it came is compared.
        if stringify(Some(&envelope)) != text {
            return None;
        }
        let J::Obj(fields) = &mut envelope else {
            return None;
        };
        let (_, J::Obj(value)) = fields.iter_mut().find(|(k, _)| *k == s16("value"))? else {
            return None;
        };
        let (_, J::Arr(items)) = value.iter_mut().find(|(k, _)| *k == s16("keys"))? else {
            return None;
        };
        let mut keys = vec![];
        for item in std::mem::take(items) {
            let J::Obj(m) = item else { return None };
            let names: Vec<String> = m.iter().map(|(k, _)| String::from_utf16_lossy(k)).collect();
            if names != ["kind", "key", "count", "bytes"] {
                return None;
            }
            match (&m[0].1, &m[1].1, &m[2].1, &m[3].1) {
                (J::Str(kind), J::Str(key), J::Num(count), J::Num(_) | J::Null)
                    if count.fract() == 0.0 && *count >= 0.0 =>
                {
                    keys.push((kind.clone(), key.clone(), *count as u64));
                }
                _ => return None,
            }
        }
        keys.sort();
        Some((stringify(Some(&envelope)), keys))
    };
    matches!((split(rust), split(legacy)), (Some(a), Some(b)) if a == b)
}
