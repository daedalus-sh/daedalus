//! One configuration result for both independent fills of an authorized
//! inbound tab. The tunnel reports the configuration error and the ingress
//! fill lists its names. Never carry a result across requests or bindings.
use super::{read, Path, Read, Result, Value};
use std::{cell::RefCell, collections::HashMap, future::Future, path::PathBuf};

tokio::task_local! {
    static INGRESS: RefCell<HashMap<PathBuf, Option<Value>>>;
}

/// Both the served and the comparison paths visit their inputs serially.
/// Neither creates a reader until a selected input actually needs one.
pub(in crate::service::web::daily) async fn with_snapshot<F: Future>(work: F) -> F::Output {
    INGRESS.scope(RefCell::default(), work).await
}

pub(super) async fn ingress(socket: &Path) -> Result<Value> {
    sample(socket, read(socket, Read::Ingress)).await
}

async fn sample(socket: &Path, fetch: impl Future<Output = Result<Value>>) -> Result<Value> {
    let seen = INGRESS.try_with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(result) = cache.get(socket) {
            return Some(result.clone());
        }
        // Reserve before yielding. A socket error or cancelled fill must
        // not prompt the other consumer to read a different configuration.
        cache.insert(socket.to_owned(), None);
        None
    });
    match seen {
        Err(_) => return fetch.await, // An individual diagnostic outside a tab.
        Ok(Some(answer)) => {
            return answer.ok_or_else(|| anyhow::anyhow!("ingress sample unavailable"))
        }
        Ok(None) => (),
    }
    let reply = fetch.await?;
    INGRESS.with(|cache| {
        cache
            .borrow_mut()
            .insert(socket.to_owned(), Some(reply.clone()));
    });
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::super::{published, set_tunnel};
    use super::*;
    use serde_json::json;
    use std::cell::Cell;

    #[tokio::test]
    async fn both_consumers_see_one_configuration_and_each_tab_starts_fresh() {
        let socket = Path::new("/synthetic");
        let calls = Cell::new(0);
        let fetch = || async {
            calls.set(calls.get() + 1);
            Ok(if calls.get() == 1 {
                json!({"status":403,"value":null})
            } else {
                json!({"value":{"result":{"config":{"ingress":[{"hostname":"a.invalid"}]}}}})
            })
        };
        for n in 1..=2 {
            with_snapshot(async {
                let config = sample(socket, fetch()).await.unwrap();
                let mut data = json!({});
                set_tunnel(&mut data, &json!({"value":{}}), &config, Value::Null, 0.);
                let names = published(&sample(socket, fetch()).await.unwrap());
                assert_eq!(calls.get(), n);
                assert_eq!(data["tunnel"]["cfError"].is_null(), n == 2);
                assert_eq!(names.as_array().unwrap().is_empty(), n == 1);
            })
            .await;
        }
    }

    #[tokio::test]
    async fn errors_and_cancellation_do_not_retry_or_cross_bindings() {
        let socket = Path::new("/first");
        with_snapshot(async {
            assert!(sample(socket, async { anyhow::bail!("fixture") })
                .await
                .is_err());
            assert!(sample(socket, async { panic!("retry") }).await.is_err());
            let other = Path::new("/other");
            assert!(sample(other, async { Ok(Value::Null) }).await.is_ok());
        })
        .await;
        with_snapshot(async {
            let waiting = sample(socket, std::future::pending());
            tokio::select! {
                biased;
                _=waiting => panic!(),
                _=std::future::ready(()) => (),
            }
            assert!(sample(socket, async { panic!("retry") }).await.is_err());
        })
        .await;
    }

    // A real pair of fills against a disposable local reader. The tunnel
    // socket fails before a release feed can be requested. A second config
    // read would receive a refusal instead of the first list of names.
    #[cfg(unix)]
    #[tokio::test]
    async fn independent_dispatch_and_tunnel_failure_keep_the_first_config() {
        use super::super::super::{configured, fill_direct};
        use daedalus_queries::cloudflare::Outcome;
        use rand_core::{OsRng, RngCore};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for (tunnel, ingress) in [(true, true), (true, false), (false, true)] {
            let socket = std::env::temp_dir().join(format!("cf-{}.sock", OsRng.next_u64()));
            let server = tokio::net::UnixListener::bind(&socket).unwrap();
            let inputs = configured(|tag| match tag {
                "INBOUND_TUNNEL" if tunnel => Some(socket.clone()),
                "INBOUND_INGRESS" if ingress => Some(socket.clone()),
                _ => None,
            });
            let mut data = json!({"tunnel":{"published":"original","cfError":"original"}});
            let mut requests = vec![];
            let serve = async {
                loop {
                    let (mut client, _) = server.accept().await.unwrap();
                    let mut frame = [0; 16];
                    client.read_exact(&mut frame).await.unwrap();
                    let kind = Read::decode(frame).unwrap();
                    let repeated = requests.contains(&kind);
                    requests.push(kind);
                    if kind == Read::Ingress {
                        let result = if repeated {
                            Outcome::Status(403)
                        } else {
                            Outcome::Answer(br#"{"result":{"config":{"ingress":[{"hostname":"first.invalid"}]}}}"#.to_vec())
                        };
                        client.write_all(&kind.project(result)).await.unwrap();
                    }
                }
            };
            tokio::select! {
                _=serve=>unreachable!(),
                result=fill_direct(&mut data,inputs)=>result.unwrap(),
            }
            std::fs::remove_file(socket).unwrap();
            assert_eq!(requests.iter().filter(|r| **r == Read::Ingress).count(), 1);
            assert_eq!(
                requests.iter().filter(|r| **r == Read::Tunnel).count(),
                usize::from(tunnel)
            );
            assert_eq!(data["tunnel"]["cfError"], "original");
            if ingress {
                assert_eq!(data["tunnel"]["published"][0]["hostname"], "first.invalid");
            } else {
                assert_eq!(data["tunnel"]["published"], "original");
            }
        }
    }
}
