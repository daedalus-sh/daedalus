//! Byte relay for a single private HTTP service. It has no service
//! discovery, secret, path mapping, or choice of upstream. The controller
//! checks the authority and origin. Legacy verifies the ingress proof.
use std::{io, sync::Arc, time::Duration};
use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, UnixStream},
    sync::Semaphore,
    time::timeout,
};
const SOCKET: &str = "/run/web/web.sock";

pub fn run() -> io::Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(serve())
}

async fn serve() -> io::Result<()> {
    let listener = TcpListener::bind(("0.0.0.0", 8080)).await?;
    let slots = Arc::new(Semaphore::new(64));
    loop {
        let (mut client, _) = listener.accept().await?;
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            continue;
        };
        tokio::spawn(async move {
            let _slot = slot;
            let _ = timeout(Duration::from_secs(3600), async {
                let mut upstream = UnixStream::connect(SOCKET).await?;
                copy_bidirectional(&mut client, &mut upstream).await
            })
            .await;
        });
    }
}
