//! Private Unix listener. The host provides a dedicated mode-0700 directory.
use std::{future::Future, io, time::Duration};
use tokio::{net::UnixStream, time::timeout};

pub fn listen<F, Fut>(socket: &str, capacity: usize, budget: Duration, serve: F) -> io::Result<()>
where
    F: Fn(UnixStream) -> Fut,
    Fut: Future<Output = io::Result<()>> + Send + 'static,
{
    use std::{
        fs,
        os::unix::fs::{FileTypeExt, PermissionsExt},
        sync::Arc,
    };
    use tokio::{net::UnixListener, sync::Semaphore};
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
        if let Ok(meta)=fs::symlink_metadata(socket) {
            if !meta.file_type().is_socket() || !matches!(UnixStream::connect(socket).await,Err(e) if e.kind()==io::ErrorKind::ConnectionRefused) {
                return Err(io::Error::from(io::ErrorKind::AddrInUse));
            }
            fs::remove_file(socket)?;
        }
        let listener=UnixListener::bind(socket)?;
        fs::set_permissions(socket,fs::Permissions::from_mode(0o600))?;
        let slots=Arc::new(Semaphore::new(capacity));
        loop {
            // A failed accept (EMFILE, ENFILE, a peer gone) is passing: wait and go on.
            let client=match listener.accept().await {Ok((client,_))=>client,Err(error)=>{
                eprintln!("{socket}: accept failed: {error}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }};
            let Ok(slot)=slots.clone().try_acquire_owned() else {continue};
            let request=serve(client);
            tokio::spawn(async move {
                let _slot=slot;
                let _=timeout(budget,request).await;
            });
        }
    })
}
