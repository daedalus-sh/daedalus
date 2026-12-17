//! Replays fixtures/detect.json (lib/build-detect.ts `detectionFromStatus`,
//! over values shaped as Postgres jsonb returns them) against
//! daedalus_deploy::detect, bytes included.

use daedalus_deploy::detect;
use daedalus_deploy::ojson::OJson;
use serde_json::Value;

#[test]
fn every_recorded_detection_replays() {
    let lines: Vec<&str> = include_str!("../fixtures/detect.json")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .collect();
    for line in &lines {
        // The ledger keeps `detected` as serde_json does, keys sorted bytewise.
        let x: Value = serde_json::from_str(line).unwrap();
        let want: OJson = serde_json::from_str(line).unwrap();
        let want =
            serde_json::to_string(want.get("output").unwrap().get("value").unwrap()).unwrap();
        let got =
            serde_json::to_string(&detect::detection_from_status(&x["input"]["args"])).unwrap();
        assert_eq!(got, want, "{}", x["case"]);
    }
    assert_eq!(lines.len(), 9);
}
