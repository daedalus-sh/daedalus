use super::*;
use serde_json::json;
fn body(values: serde_json::Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"status":"success","data":{"resultType":"matrix","result":[{"metric":{},"values":values}]}})).unwrap()
}
#[test]
fn fixed_request() {
    let q = Daily::now(WINDOW).unwrap();
    assert_eq!(Daily::decode(q.encode(), WINDOW + 1), Some(q));
    assert!(Daily::decode(q.encode(), WINDOW + 31).is_none());
    assert!(Daily::decode(q.encode(), WINDOW - 3).is_none());
    assert!(Daily::decode([0; 16], WINDOW).is_none());
    assert!(q.path().ends_with("start=0&end=1209600&step=86400"));
}
#[test]
fn range_and_gaps() {
    let q = Daily::now(WINDOW).unwrap();
    let read = |v| q.reply(&q.project(&body(v))?);
    let all: Vec<_> = (0..=14).map(|i| json!([i * DAY, "2.5"])).collect();
    assert_eq!(read(json!(all)).unwrap().len(), 15);
    let p = read(json!([[0, "0"], [DAY * 2, "NaN"], [WINDOW, "2.5"]])).unwrap();
    assert_eq!(
        p.iter().map(|v| v.requests).collect::<Vec<_>>(),
        [Some(0.), None, Some(2.5)]
    );
    assert_eq!(
        q.project(br#"{"status":"success","data":{"resultType":"matrix","result":[]}}"#)
            .unwrap(),
        b"[]"
    );
    for v in [
        json!([[0, "1"], [0, "1"]]),
        json!([[1, "2"]]),
        json!([[DAY, "1"], [0, "1"]]),
        json!([[0, "1e999"]]),
        json!([[0, "-1"]]),
        json!([[0, "bad"]]),
        json!([[WINDOW + DAY, "0"]]),
    ] {
        assert!(read(v).is_none());
    }
    assert!(q.project(&vec![0; MAX_BODY + 1]).is_none());
    assert!(q
        .reply(br#"[{"at":0,"requests":1,"secret":"x"}]"#)
        .is_none());
}
#[test]
fn refuse_uncertain_results() {
    let q = Daily::now(WINDOW).unwrap();
    let good: serde_json::Value = serde_json::from_slice(&body(json!([]))).unwrap();
    for (key, val) in [
        ("/status", json!("error")),
        ("/data/resultType", json!("vector")),
        ("/data/result/0/metric", json!({"host":"private"})),
        (
            "/data/result",
            json!([good["data"]["result"][0], good["data"]["result"][0]]),
        ),
    ] {
        let mut bad = good.clone();
        *bad.pointer_mut(key).unwrap() = val;
        assert!(q.project(&serde_json::to_vec(&bad).unwrap()).is_none());
    }
}
