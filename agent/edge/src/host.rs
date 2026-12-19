//! The host reader: Pi-hole's FTL on the host's loopback and the LAN
//! router's onboarding page, from the host's own network namespace. It runs
//! as a systemd unit (`nix/stacks/daedalus/controller.nix`) whose firewall
//! (`IPAddressAllow`) lets it reach 127.0.0.1 and the gateway and nothing
//! else. The address of each is fixed: FTL's here, the gateway's bound by
//! the host (`DAEDALUS_HOST_GATEWAY`). Each request is one fixed frame
//! (`daedalus_queries::host`), and only the controller's uid may ask.
use super::outbound::{self, Credential};
use daedalus_queries::host::{Read, FTL, REPLY};
use std::{io, net::Ipv4Addr, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
};

pub(super) const SOCKET: &str = "/run/daedalus-host-ipc/host.sock";

struct Binding {
    /// The only uid whose connections are answered: the controller's.
    peer: u32,
    /// The LAN router; without one the router read answers `null`.
    gateway: Option<Ipv4Addr>,
}

fn binding() -> io::Result<Binding> {
    let peer = std::env::var("DAEDALUS_HOST_PEER_UID")
        .ok()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| io::Error::other("no DAEDALUS_HOST_PEER_UID"))?;
    // An IPv4 address and nothing else: no name to resolve, no port, no path.
    let gateway = std::env::var("DAEDALUS_HOST_GATEWAY")
        .ok()
        .and_then(|v| v.parse::<Ipv4Addr>().ok())
        .filter(|ip| ip.is_private());
    Ok(Binding { peer, gateway })
}

pub(super) fn daemon() -> io::Result<()> {
    let binding = std::sync::Arc::new(binding()?);
    super::listener::listen(SOCKET, 4, Duration::from_secs(8), move |client| {
        let binding = binding.clone();
        async move { serve(client, &binding, FTL).await }
    })
}

async fn serve(mut client: UnixStream, binding: &Binding, ftl: &str) -> io::Result<()> {
    if client.peer_cred()?.uid() != binding.peer {
        return Ok(());
    }
    let mut frame = [0; 16];
    client.read_exact(&mut frame).await?;
    if frame == daedalus_queries::host::LOOKUPS {
        let reply = lookups(ftl).await;
        return client.write_all(&reply).await;
    }
    let Some(read) = Read::decode(frame) else {
        return Ok(());
    };
    let reply = answer(read, binding, ftl).await;
    if reply.len() > REPLY {
        return client.write_all(b"null").await;
    }
    client.write_all(&reply).await
}

/// General's two fixed lookups share one ephemeral session. No caller can
/// select a host, pass a session or extend it to another request.
async fn lookups(ftl: &str) -> Vec<u8> {
    // Leave both GETs time to answer within the controller's five seconds.
    let sid = tokio::time::timeout(Duration::from_millis(750), outbound::ftl_session(ftl))
        .await
        .ok()
        .flatten();
    let sid = sid.as_deref();
    let fetch = |read: Read| async move {
        let body = tokio::time::timeout(
            Duration::from_secs(4),
            outbound::get(
                ftl,
                ftl,
                read.path().into(),
                read.limit(),
                sid.map(Credential::Session),
            ),
        )
        .await
        .ok()
        .flatten();
        read.project(body.as_deref())
    };
    let (domains, clients) = tokio::join!(fetch(Read::TopDomains), fetch(Read::TopClients));
    pack_lookups(&domains, &clients)
}

fn pack_lookups(mut domains: &[u8], mut clients: &[u8]) -> Vec<u8> {
    // Keep a healthy sibling even when the other projection is oversized.
    if domains.len() + clients.len() + 3 > REPLY {
        if domains.len() > clients.len() {
            domains = b"null";
        } else {
            clients = b"null";
        }
        if domains.len() + clients.len() + 3 > REPLY {
            return b"[null,null]".to_vec();
        }
    }
    [b"[".as_slice(), domains, b",", clients, b"]"].concat()
}

async fn answer(read: Read, binding: &Binding, ftl: &str) -> Vec<u8> {
    let body = if read == Read::Router {
        match binding.gateway {
            Some(gateway) => {
                let address = format!("{gateway}:80");
                outbound::get(&address, &address, read.path().into(), read.limit(), None)
                    .await
                    .and_then(|page| inflate(&page, read.limit()))
            }
            None => None,
        }
    } else {
        // The reads that carry identities ask with a session, as the app does;
        // FTL answers them without one while the password is blank.
        let sid = if read.session() {
            outbound::ftl_session(ftl).await
        } else {
            None
        };
        outbound::get(
            ftl,
            ftl,
            read.path().into(),
            read.limit(),
            sid.as_deref().map(Credential::Session),
        )
        .await
    };
    read.project(body.as_deref())
}

/// The page as a browser reads it: the router sends it gzip-encoded
/// whether asked or not (`content-encoding: gzip`, no `accept-encoding`
/// sent), which `fetch` inflates. At most `limit` bytes, or none.
fn inflate(page: &[u8], limit: usize) -> Option<hyper::body::Bytes> {
    use std::io::Read as _;
    if !page.starts_with(&[0x1f, 0x8b]) {
        return Some(hyper::body::Bytes::copy_from_slice(page));
    }
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(page)
        .take(limit as u64 + 1)
        .read_to_end(&mut out)
        .ok()?;
    (out.len() <= limit).then(|| out.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    /// Answers one connection with `body`, and gives back its request head.
    async fn upstream(listener: &TcpListener, body: &'static [u8]) -> String {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(socket.read_u8().await.unwrap());
        }
        let head = String::from_utf8(head).unwrap();
        if head.starts_with("POST") {
            let mut rest = [0; 15];
            socket.read_exact(&mut rest).await.unwrap();
            assert_eq!(&rest, br#"{"password":""}"#);
        }
        socket
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        socket.write_all(body).await.unwrap();
        head
    }

    #[tokio::test]
    async fn a_session_read_logs_in_then_sends_only_the_sid() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ftl = listener.local_addr().unwrap().to_string();
        let me = own_uid();
        let binding = Binding {
            peer: me,
            gateway: None,
        };
        let (mut core, reader) = UnixStream::pair().unwrap();
        let job = tokio::spawn({
            let ftl = ftl.clone();
            async move { serve(reader, &binding, &ftl).await }
        });
        core.write_all(&Read::TopClients.frame()).await.unwrap();
        let login = upstream(&listener, br#"{"session":{"sid":"abc+/="}}"#).await;
        assert!(login.starts_with("POST /api/auth HTTP/1.1\r\n"));
        let read = upstream(
            &listener,
            br#"{"clients":[{"ip":"127.0.0.1","name":"localhost","count":9}]}"#,
        )
        .await;
        assert!(read.starts_with("GET /api/stats/top_clients?count=20 HTTP/1.1\r\n"));
        for line in read.lines().skip(1).filter(|l| !l.is_empty()) {
            let name = line.split(':').next().unwrap().to_ascii_lowercase();
            assert!(outbound::SENT.contains(&name.as_str()), "{line}");
        }
        assert!(read.contains("sid: abc+/="));
        let mut reply = Vec::new();
        core.read_to_end(&mut reply).await.unwrap();
        job.await.unwrap().unwrap();
        assert_eq!(reply, br#"{"clients":[{"count":9,"ip":"127.0.0.1"}]}"#);
    }

    #[test]
    fn paired_lookups_bound_even_bad_responses_independently() {
        let large = vec![b' '; REPLY];
        assert_eq!(pack_lookups(&large, b"{}"), b"[null,{}]");
        assert_eq!(pack_lookups(b"{}", &large), b"[{},null]");
        assert_eq!(pack_lookups(&large, &large), b"[null,null]");
        assert_eq!(pack_lookups(&large[..REPLY - 5], b"{}").len(), REPLY);
    }
    #[tokio::test]
    async fn paired_lookups_refuse_wrong_peer_before_login() {
        let binding = Binding {
            peer: own_uid().wrapping_add(1),
            gateway: None,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (mut core, reader) = UnixStream::pair().unwrap();
        core.write_all(&daedalus_queries::host::LOOKUPS)
            .await
            .unwrap();
        tokio::time::timeout(
            Duration::from_secs(1),
            serve(
                reader,
                &binding,
                &listener.local_addr().unwrap().to_string(),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        let mut reply = Vec::new();
        let _ = core.read_to_end(&mut reply).await;
        assert!(reply.is_empty());
    }

    #[tokio::test]
    async fn another_uid_and_an_unknown_frame_get_nothing() {
        let binding = Binding {
            peer: own_uid().wrapping_add(1),
            gateway: None,
        };
        let (mut core, reader) = UnixStream::pair().unwrap();
        core.write_all(&Read::Summary.frame()).await.unwrap();
        serve(reader, &binding, "127.0.0.1:9").await.unwrap();
        // Refused unread: an end of stream or a reset, never an answer.
        let mut reply = Vec::new();
        let _ = core.read_to_end(&mut reply).await;
        assert!(reply.is_empty());

        let binding = Binding {
            peer: own_uid(),
            gateway: None,
        };
        let (mut core, reader) = UnixStream::pair().unwrap();
        core.write_all(b"HOST\nnot a read!").await.unwrap();
        serve(reader, &binding, "127.0.0.1:9").await.unwrap();
        // Refused unread: an end of stream or a reset, never an answer.
        let mut reply = Vec::new();
        let _ = core.read_to_end(&mut reply).await;
        assert!(reply.is_empty());
        // No gateway bound: the router read answers null without dialling.
        let (mut core, reader) = UnixStream::pair().unwrap();
        core.write_all(&Read::Router.frame()).await.unwrap();
        serve(reader, &binding, "127.0.0.1:9").await.unwrap();
        let mut reply = Vec::new();
        core.read_to_end(&mut reply).await.unwrap();
        assert_eq!(reply, b"null");
    }

    #[test]
    fn a_gzip_page_is_inflated_within_its_limit() {
        use std::io::Write as _;
        let page = br#"<meta name="version" content="AXE75v1_1.2.0_2024-01-02 10:11:12" />"#;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(page).unwrap();
        let gz = gz.finish().unwrap();
        assert_eq!(inflate(&gz, 1024).as_deref(), Some(&page[..]));
        assert_eq!(inflate(page, 1024).as_deref(), Some(&page[..]));
        assert_eq!(inflate(&gz, 10), None);
        assert_eq!(
            Read::Router.project(inflate(&gz, 1024).as_deref()),
            br#"["AXE75v1","1.2.0","2024-01-02 10:11:12"]"#
        );
    }

    fn own_uid() -> u32 {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata("/proc/self").unwrap().uid()
    }
}
