//! The sources reader (wave 7.10): asks a source of models outside the house
//! what it has, with the key someone just pasted, from a container of its own
//! (`daedalus-sources`, `nix/stacks/daedalus/controller.nix`). What it may
//! send is `daedalus_queries::sources`'s to decide. It holds no credential of
//! any kind and keeps nothing: the key lives for one question, in memory.
//! GET only, no proxy, no redirect, a bounded time and body.
use daedalus_queries::sources::{check, Answer, Ask, Call, Fail, BODY, FRAME, REPLY};
use serde_json::Value;
use std::{
    io::{self, Read as _},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt as _, AsyncWriteExt, BufReader},
    net::UnixStream,
};

pub(super) const SOCKET: &str = "/run/queries/sources.sock";
/// One GET's time, all of it: a list of models is up to a megabyte.
const TIME: Duration = Duration::from_secs(5);
/// A question's two GETs: the page that asks waits fifteen seconds.
const BUDGET: Duration = Duration::from_secs(10);

struct Reader {
    peer: u32,
    agent: ureq::Agent,
    /// What stands for every address in a test.
    origin: Option<String>,
}

impl Reader {
    fn new(peer: u32) -> Self {
        let agent = ureq::AgentBuilder::new()
            .try_proxy_from_env(false)
            .redirects(0)
            .timeout(TIME)
            .max_idle_connections(0)
            .user_agent("daedalus")
            .build();
        Reader {
            peer,
            agent,
            origin: None,
        }
    }

    fn get(&self, call: &Call) -> Result<Value, Fail> {
        let url = match (&self.origin, url::Url::parse(&call.url)) {
            (Some(o), Ok(u)) => format!("{o}{}", &u[url::Position::BeforePath..]),
            _ => call.url.clone(),
        };
        let mut request = self.agent.get(&url).set("Accept", "application/json");
        for (name, value) in &call.headers {
            request = request.set(name, value);
        }
        let answer = match request.call() {
            Ok(r) if (200..300).contains(&r.status()) => r,
            Ok(r) | Err(ureq::Error::Status(_, r)) => return Err(Fail::Status(r.status())),
            Err(ureq::Error::Transport(_)) => return Err(Fail::Silent),
        };
        let mut body = Vec::new();
        answer
            .into_reader()
            .take(BODY as u64 + 1)
            .read_to_end(&mut body)
            .map_err(|_| Fail::Silent)?;
        if body.len() > BODY {
            return Err(Fail::Odd);
        }
        serde_json::from_slice(&body).map_err(|_| Fail::Odd)
    }
}

pub(super) fn daemon() -> io::Result<()> {
    let peer = std::env::var("DAEDALUS_SOURCES_PEER_UID")
        .ok()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| io::Error::other("no DAEDALUS_SOURCES_PEER_UID"))?;
    let reader = Arc::new(Reader::new(peer));
    super::listener::listen(SOCKET, 4, BUDGET, move |client| {
        let reader = reader.clone();
        async move { serve(client, reader).await }
    })
}

async fn serve(client: UnixStream, reader: Arc<Reader>) -> io::Result<()> {
    if client.peer_cred()?.uid() != reader.peer {
        return Ok(());
    }
    let (read, mut write) = client.into_split();
    let mut line = Vec::new();
    BufReader::new(read)
        .take(FRAME as u64 + 1)
        .read_until(b'\n', &mut line)
        .await?;
    let Some(ask) = Ask::decode(&line) else {
        return Ok(());
    };
    let answer: Answer =
        tokio::task::spawn_blocking(move || check(&ask, &mut |call| reader.get(call)))
            .await
            .unwrap_or_else(|_| Err("The question could not be asked.".into()));
    let mut reply = serde_json::to_vec(&answer)?;
    if reply.len() > REPLY {
        let long: Answer = Err("Its list of models is too long to read.".into());
        reply = serde_json::to_vec(&long)?;
    }
    write.write_all(&reply).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_queries::sources::{Key, Kind};
    use std::io::{BufRead as _, Write as _};
    use std::net::TcpListener;

    fn own_uid() -> u32 {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata("/proc/self").unwrap().uid()
    }

    /// A service giving each answer (status, more headers, body) in turn, and
    /// the request heads it got.
    fn service(
        answers: Vec<(u16, &'static str, String)>,
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let heads = std::thread::spawn(move || {
            let one = |(status, more, body): (u16, &str, String)| {
                let (mut socket, _) = listener.accept().unwrap();
                let mut reader = io::BufReader::new(socket.try_clone().unwrap());
                let mut head = String::new();
                while !head.ends_with("\r\n\r\n") {
                    reader.read_line(&mut head).unwrap();
                }
                let _ = write!(
                    socket,
                    "HTTP/1.1 {status} X\r\n{more}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                head
            };
            answers.into_iter().map(one).collect()
        });
        (base, heads)
    }

    async fn exchange(peer: u32, origin: &str, ask: &Ask) -> Vec<u8> {
        let mut reader = Reader::new(peer);
        reader.origin = Some(origin.into());
        let (mut core, server) = UnixStream::pair().unwrap();
        let job = tokio::spawn(serve(server, Arc::new(reader)));
        core.write_all(&ask.frame()).await.unwrap();
        core.shutdown().await.unwrap();
        let mut reply = Vec::new();
        let _ = core.read_to_end(&mut reply).await;
        job.await.unwrap().unwrap();
        reply
    }

    fn openrouter() -> Ask {
        Ask {
            kind: Kind::Openrouter,
            base: None,
            key: Some(Key("sk-or-secret".into())),
        }
    }

    #[tokio::test]
    async fn the_key_goes_to_the_source_and_never_comes_back() {
        let list = r#"{"data":[{"id":"a/b","name":"B"}]}"#;
        let (base, heads) = service(vec![(200, "", "{}".into()), (200, "", list.into())]);
        let reply = exchange(own_uid(), &base, &openrouter()).await;
        let answer: Answer = serde_json::from_slice(&reply).unwrap();
        assert_eq!(answer.unwrap()[0].id, "a/b");
        assert!(!String::from_utf8(reply).unwrap().contains("secret"));
        let heads = heads.join().unwrap();
        assert!(heads[0].starts_with("GET /api/v1/key HTTP"), "{heads:?}");
        assert!(heads[1].starts_with("GET /api/v1/models HTTP"));
        assert!(heads[0].contains("Bearer sk-or-secret"));
    }

    #[tokio::test]
    async fn a_refusal_and_a_redirect_end_there() {
        let (base, heads) = service(vec![(401, "", "sk-or-secret is wrong".into())]);
        let reply = exchange(own_uid(), &base, &openrouter()).await;
        let answer: Answer = serde_json::from_slice(&reply).unwrap();
        assert_eq!(answer, Err("OpenRouter does not accept this key.".into()));
        assert_eq!(heads.join().unwrap().len(), 1);
        let (base, heads) = service(vec![(302, "Location: /elsewhere\r\n", String::new())]);
        let reply = exchange(own_uid(), &base, &openrouter()).await;
        assert!(serde_json::from_slice::<Answer>(&reply).unwrap().is_err());
        assert_eq!(heads.join().unwrap().len(), 1, "never followed");
    }

    #[tokio::test]
    async fn anyone_else_gets_no_answer() {
        let reply = exchange(own_uid() + 1, "http://127.0.0.1:1", &openrouter()).await;
        assert!(reply.is_empty());
    }
}
