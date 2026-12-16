//! Only capacities cross the authorized handoff. Mount paths stay in the reader.
use super::*;
pub(super) fn pending(disk: &Value) -> bool {
    ["usedBytes", "freeBytes"]
        .iter()
        .all(|key| disk.get(*key) == Some(&Value::Null))
}
pub(super) fn capacity(disk: &mut Value, p: &Projection) {
    let free = p.scalar("free");
    let used = p
        .scalar("capacity")
        .zip(free)
        .and_then(|(size, avail)| (size >= avail).then_some(size - avail));
    disk["usedBytes"] = json!(used);
    disk["freeBytes"] = json!(free);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unavailable_is_not_zero() {
        let mut disk = json!({"usedBytes":null,"freeBytes":null});
        assert!(pending(&disk));
        capacity(&mut disk, &Projection::default());
        assert!(disk["freeBytes"].is_null());
        let q = Summary::storage(
            Daily::now(1800000000).unwrap(),
            daedalus_queries::StorageRoot::Books,
        );
        let p = q
            .reply(br#"[{"field":"free","value":0},{"field":"capacity","value":5}]"#)
            .unwrap();
        capacity(&mut disk, &p);
        assert_eq!(disk["usedBytes"], 5.);
        assert_eq!(disk["freeBytes"], 0.);
        assert!(!pending(&disk));
    }
}
