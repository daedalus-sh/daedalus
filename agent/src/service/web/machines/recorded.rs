//! The recorded replies (fixtures/{machines,frames}.json and each integration's own) beside this
//! code's: the fields each source answers for itself, left out when a test
//! compares the two.

use super::*;

/// Fields of a reply that describe the source that answered rather than
/// the data, so each side's is its own (spec 4: volatile fields, listed
/// with their reason):
///
/// - a game's `*.history` `storage` (2026-12-17): the size and row count of
///   its tables. Node reads PostgreSQL's (`pg_total_relation_size`,
///   `n_live_tup`, an estimate); the controller its store's copy. Every
///   other byte is compared; the two lists must name the same tables.
///
/// True when `rust` is Node's reply byte for byte apart from those fields.
pub(crate) fn own_fields(id: &str, rust: &[u8], legacy: &[u8]) -> bool {
    if !id.ends_with(".history") {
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
