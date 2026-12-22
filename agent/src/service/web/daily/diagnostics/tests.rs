use super::*;
#[test]
fn summary_keeps_ties_and_only_removes_whole_reset_windows() {
    let now = chrono::Utc.with_ymd_and_hms(2026, 12, 16, 4, 6, 0).unwrap();
    assert_eq!(offsets(now, "04:00", 24).unwrap(), vec![0]);
    assert_eq!(offsets(now, "04:00", 25).unwrap(), vec![0, 86400]);
    assert!(offsets(now, "23:60", 1).is_none());
    assert_eq!(
        top(vec![
            (3, "a".into()),
            (2, "2026-12-16T04:00Z b deadbeef1234".into()),
            (1, "b 0123456789ab".into())
        ]),
        vec!["b <id>", "a"]
    );
}
#[cfg(unix)]
#[tokio::test]
async fn direct_tool_needs_same_principal_before_and_after_query() {
    use daedalus_queries::loki::diagnostics::INPUT;
    let input = || Input::Search {
        container: "app".into(),
        text: "".into(),
        hours: 24,
        limit: 50,
    };
    assert!(direct(input()).await.is_err());
    // The store's confirmation (mcp/gate.rs) on both sides of the read:
    // the same principal, a changed one, a revoked one.
    for (after, refused) in [(Some("a"), false), (Some("b"), true), (None, true)] {
        let socket = env::temp_dir().join(format!("native-log-{}", OsRng.next_u64()));
        let reader = UnixListener::bind(&socket).unwrap();
        let p = own(
            answering(vec![Some("a".repeat(64)), after.map(|w| w.repeat(64))]),
            Some(socket.clone()),
            None,
        );
        let local = tokio::spawn(MCP.scope(p, direct(input())));
        let read = async {
            let (mut stream, _) = reader.accept().await.unwrap();
            let mut header = [0; 16];
            let mut payload = [0; INPUT];
            stream.read_exact(&mut header).await.unwrap();
            stream.read_exact(&mut payload).await.unwrap();
            let (time, id, _) =
                Query::decode(header, &payload, Local::now().timestamp() as u64).unwrap();
            let reply = Reply::Search(vec![(time.as_of() * 1000, "sample".into())]);
            stream
                .write_all(&serde_json::to_vec(&(time.as_of(), id, reply)).unwrap())
                .await
                .unwrap();
        };
        let (answer, ()) = timeout(Duration::from_secs(4), async { tokio::join!(local, read) })
            .await
            .unwrap();
        std::fs::remove_file(socket).unwrap();
        let answer = answer.unwrap();
        if refused {
            assert!(answer.is_err());
        } else {
            let value = answer.unwrap();
            assert_eq!(value["notice"], NOTICE);
            assert_eq!(value["content"][0]["line"], "sample");
        }
    }
}
