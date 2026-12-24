use super::*;

#[test]
fn it_answers_the_watchs_question_alone() {
    let is = |m: &hyper::Method, p| endpoint(m, p);
    assert!(is(&hyper::Method::GET, "/api/v1/overview"));
    assert!(!is(&hyper::Method::POST, "/api/v1/overview"));
    assert!(!is(&hyper::Method::GET, "/api/v1/me"));
    assert!(!is(&hyper::Method::GET, "/api/v1/overview/"));
}

#[test]
fn a_token_is_read_from_one_bearer_header() {
    let of = |values: &[&str]| {
        let mut h = hyper::HeaderMap::new();
        for v in values {
            h.append(header::AUTHORIZATION, v.parse().unwrap());
        }
        presented(&h)
    };
    let token = format!("ddevice_{}", "a".repeat(43));
    let digest: [u8; 32] = Sha256::digest(token.as_bytes()).into();
    assert_eq!(of(&[&format!("Bearer {token}")]), Some(digest));
    assert_eq!(of(&[&format!("bearer   {token}")]), Some(digest));
    for wrong in [
        String::new(),
        token.clone(),
        format!("Bearer{token}"),
        format!("Basic {token}"),
        format!("Bearer {token}a"),
        format!("Bearer dnode_{}", "a".repeat(43)),
        format!("Bearer ddevice_{}!", "a".repeat(42)),
    ] {
        assert_eq!(of(&[&wrong]), None, "{wrong}");
    }
    let twice = format!("Bearer {token}");
    assert_eq!(of(&[&twice, &twice]), None);
}

#[test]
fn each_part_says_what_the_watch_reads_and_no_more() {
    let named = json!({"failedUnits": [
        {"unit": "scrub.service", "description": "ZFS scrub", "subState": "failed"}]});
    let mut vitals = json!({"cpuPct": 7.5, "containers": {"total": 80, "down": ["gatus"]},
        "failedUnits": 1});
    assert_eq!(
        host_of(&vitals, &named).unwrap(),
        json!({"containers": {"down": ["gatus"]}, "failedUnits": [{"unit": "scrub.service"}]})
    );
    // The names are older than the count.
    vitals["failedUnits"] = json!(0);
    assert_eq!(host_of(&vitals, &named).unwrap()["failedUnits"], json!([]));

    let health = json!({"probes": [], "failing": ["argus"], "unavailable": false});
    assert_eq!(health_of(&health).unwrap(), json!({"failing": ["argus"]}));
    let unread = json!({"probes": [], "failing": [], "unavailable": true});
    assert_eq!(health_of(&unread), None);

    let storage = json!({"pools": [{"name": "rpool", "health": "ONLINE", "capacityPct": 41}],
        "disks": [{"model": "x", "passed": true}, {"model": "y"}], "scrub": null});
    assert_eq!(
        storage_of(&storage).unwrap(),
        json!({"pools": [{"name": "rpool", "health": "ONLINE"}], "disks": [{"passed": true}, {}]})
    );
    assert!(part(storage_of(&json!({"pools": []})))["unavailable"].is_string());
}
