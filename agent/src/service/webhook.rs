//! Dedicated edge socket for 6.8.4. The caller binds a private socket and
//! supplies the controller's single deploy writer. No fallback to Node.
use anyhow::{ensure, Result};
use daedalus_deploy::webhook::{accept::Envelope, Answer};
use daedalus_edge_protocol::webhook::{HELLO, MAX_FRAME, MAX_REPLY, READY};
mod server;
use serde_json::json;
pub use server::wait_scheduler;
pub(super) use server::{build_id, start, wake_scheduler, Server};
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
    sync::Mutex,
    time::timeout,
};

/// Supply a callback that verifies the current deploy fence, calls
/// webhook::accept::accept_and_notify with the owned ledger for fresh
/// installation and scheduler notifications after commit. Keep upstream
/// calls bounded. A timeout must not hand another callback the writer
/// until the first has returned.
async fn serve<F>(
    listener: UnixListener,
    edge_uid: u32,
    callback: F,
    ready: impl Fn() -> Result<()> + Send + Sync + 'static,
) -> Result<()>
where
    F: FnMut(Envelope) -> Result<Answer> + Send + 'static,
{
    let writer = Arc::new(Mutex::new(callback));
    let ready = Arc::new(ready);
    loop {
        let (s, _) = listener.accept().await?;
        // One request at a time. Even if the peer disappears mid-commit,
        // the blocking task retains its exclusive writer guard.
        let _ = timeout(
            Duration::from_secs(12),
            exchange(s, edge_uid, writer.clone(), ready.clone()),
        )
        .await;
    }
}

async fn exchange<F>(
    mut s: UnixStream,
    uid: u32,
    writer: Arc<Mutex<F>>,
    ready: Arc<impl Fn() -> Result<()> + Send + Sync + 'static>,
) -> Result<()>
where
    F: FnMut(Envelope) -> Result<Answer> + Send + 'static,
{
    ensure!(s.peer_cred()?.uid() == uid, "untrusted webhook peer");
    let mut hello = [0; 8];
    s.read_exact(&mut hello).await?;
    ensure!(&hello == HELLO, "unsupported webhook version");
    // A probe is meaningful after startup too. Do not acknowledge a
    // paused writer or an old generation waiting to be replaced.
    tokio::task::spawn_blocking(move || ready()).await??;
    s.write_all(READY).await?;
    let mut header = [0; 4];
    if s.read(&mut header[..1]).await? == 0 {
        return Ok(());
    } // probe
    s.read_exact(&mut header[1..]).await?;
    let len = u32::from_be_bytes(header) as usize;
    ensure!((1..=MAX_FRAME).contains(&len), "bad webhook length");
    let mut raw = vec![0; len];
    s.read_exact(&mut raw).await?;
    ensure!(s.read(&mut [0]).await? == 0, "extra webhook data");
    let envelope: Envelope = serde_json::from_slice(&raw)?;
    ensure!(envelope.valid(), "invalid webhook");
    let mut guard = writer.lock_owned().await;
    let result = tokio::task::spawn_blocking(move || guard(envelope)).await?;
    let reply = match result {
        Ok(answer)
            if matches!(answer.status, 200 | 400 | 409 | 500 | 503) && answer.body.is_object() =>
        {
            json!({"status":answer.status,"body":answer.body})
        }
        _ => json!({"status":500,"body":{"error":"delivery could not be processed"}}),
    };
    let data = serde_json::to_vec(&reply)?;
    ensure!(data.len() <= MAX_REPLY, "oversize webhook reply");
    s.write_u32(data.len() as u32).await?;
    s.write_all(&data).await?;
    s.shutdown().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::sync::atomic::{AtomicUsize, Ordering};
    fn frame() -> Vec<u8> {
        serde_json::to_vec(&json!({"delivery":{"version":1,"event":"ping","id":"00000000-0000-0000-0000-000000000001"},"bodySha256":vec![0u8;32]})).unwrap()
    }

    #[tokio::test]
    async fn a_paused_writer_cannot_pass_the_readiness_probe() {
        let (server, mut client) = UnixStream::pair().unwrap();
        let uid = server.peer_cred().unwrap().uid();
        let writer = Arc::new(Mutex::new(|_: Envelope| -> Result<Answer> {
            panic!("unexpected callback")
        }));
        let task = tokio::spawn(exchange(
            server,
            uid,
            writer,
            Arc::new(|| anyhow::bail!("paused")),
        ));
        client.write_all(HELLO).await.unwrap();
        assert!(task.await.unwrap().is_err());
        assert_eq!(client.read(&mut [0]).await.unwrap(), 0);
    }
    #[tokio::test]
    async fn one_frame_only_after_peer_and_version_checks() {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let writer = Arc::new(Mutex::new(move |_: Envelope| {
            count.fetch_add(1, Ordering::Relaxed);
            Ok(Answer {
                status: 200,
                body: json!({"status":"pong"}),
                outcome: "pong".into(),
                wake: false,
                installation_changed: false,
            })
        }));
        for case in [
            "uid",
            "version",
            "probe",
            "too_big",
            "extra",
            "short",
            "unknown",
            "inner_version",
            "ok",
        ] {
            let (server, mut client) = UnixStream::pair().unwrap();
            let uid = server.peer_cred().unwrap().uid() ^ u32::from(case == "uid");
            let task = tokio::spawn(exchange(server, uid, writer.clone(), Arc::new(|| Ok(()))));
            if case != "uid" {
                let mut hello = *HELLO;
                if case == "version" {
                    hello[5] += 1
                }
                client.write_all(&hello).await.unwrap();
                if case != "version" {
                    let mut ready = [0; 8];
                    client.read_exact(&mut ready).await.unwrap();
                    assert_eq!(&ready, READY);
                    if case != "probe" {
                        let mut data: Value = serde_json::from_slice(&frame()).unwrap();
                        if case == "unknown" {
                            data["raw"] = json!(true)
                        }
                        if case == "inner_version" {
                            data["delivery"]["version"] = json!(2)
                        }
                        let buf = serde_json::to_vec(&data).unwrap();
                        let len = match case {
                            "too_big" => MAX_FRAME + 1,
                            "extra" => buf.len() - 1,
                            "short" => buf.len() + 1,
                            _ => buf.len(),
                        };
                        client.write_u32(len as u32).await.unwrap();
                        if case != "too_big" {
                            client.write_all(&buf).await.unwrap()
                        }
                    }
                    client.shutdown().await.unwrap();
                    if case == "ok" {
                        let n = client.read_u32().await.unwrap();
                        let mut buf = vec![0; n as usize];
                        client.read_exact(&mut buf).await.unwrap();
                        let v: Value = serde_json::from_slice(&buf).unwrap();
                        assert_eq!(v["status"], 200);
                        assert!(v.get("outcome").is_none());
                    }
                }
            }
            assert_eq!(task.await.unwrap().is_ok(), matches!(case, "ok" | "probe"));
            assert_eq!(calls.load(Ordering::Relaxed), usize::from(case == "ok"));
        }
    }
}
