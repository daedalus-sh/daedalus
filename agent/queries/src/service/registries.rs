//! System › Registry's two tabs (`app/src/lib/apps/registries.ts`): zot's
//! catalog, split into the apps built here and the pull-through cache, and
//! the Verdaccio package mirror's counts. Their versions and the metrics are
//! other inputs'.
use super::projection::{text, Projection};
use serde_json::{json, Value};

/// Repositories kept, at most: a projection is capped anyway.
const REPOS: usize = 4096;

/// Images (`loadImages`): `/v2/_catalog`'s repositories, the `cache/*`
/// entries apart. Any JSON answer is reachable, as Node's `catalog !== null`.
pub fn zot(catalog: Option<&[u8]>) -> Option<Value> {
    let mut p = Projection::default();
    let repos = p.read("catalog", catalog, |v| {
        (!v.is_null()).then(|| {
            v["repositories"]
                .as_array()
                .map(|list| list.iter().filter_map(text).take(REPOS).collect())
                .unwrap_or_else(Vec::<String>::new)
        })
    });
    let reachable = repos.is_some();
    let (cached, built): (Vec<String>, Vec<String>) = repos
        .unwrap_or_default()
        .into_iter()
        .partition(|r| r.starts_with("cache/"));
    p.finish(json!({"repositories":built,"cachedRepos":cached,"reachable":reachable}))
}

/// Packages (`loadPackages`): the cached-packages plugin's stats, each a
/// number or `null`.
pub fn verdaccio(stats: Option<&[u8]>) -> Option<Value> {
    let mut p = Projection::default();
    let stats = p.read("stats", stats, |v| (!v.is_null()).then(|| v.clone()));
    let n = |key: &str| {
        stats
            .as_ref()
            .and_then(|s| s.get(key))
            .filter(|v| v.is_number())
            .cloned()
            .unwrap_or(Value::Null)
    };
    p.finish(json!({
        "published": n("published"),
        "cached": n("cached"),
        "versions": n("cachedVersions"),
        "withTarball": n("cachedWithTarball"),
        "multiVersion": n("multiVersion"),
        "reachable": stats.is_some(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_cache_is_apart_and_silence_is_unreachable() {
        let out = zot(Some(br#"{"repositories":["iris","cache/iris","argus",7]}"#)).unwrap();
        assert_eq!(
            out["data"],
            json!({"repositories":["iris","argus"],"cachedRepos":["cache/iris"],"reachable":true})
        );
        let empty = zot(Some(b"{}")).unwrap();
        assert_eq!(empty["data"]["reachable"], true);
        assert_eq!(empty["data"]["repositories"], json!([]));
        let none = zot(None).unwrap();
        assert_eq!(none["data"]["reachable"], false);
        assert_eq!(none["unavailable"], json!(["catalog"]));
    }
    #[test]
    fn packages_are_numbers_or_null() {
        let out = verdaccio(Some(
            br#"{"published":3,"cached":120,"cachedVersions":"x","cachedWithTarball":90,"multiVersion":4}"#,
        ))
        .unwrap();
        assert_eq!(
            out["data"],
            json!({"published":3,"cached":120,"versions":null,"withTarball":90,"multiVersion":4,"reachable":true})
        );
        let none = verdaccio(None).unwrap();
        assert_eq!(none["data"]["reachable"], false);
        assert_eq!(none["data"]["published"], Value::Null);
    }
}
