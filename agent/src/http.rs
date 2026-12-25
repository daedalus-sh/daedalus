//! The one HTTPS client. On Windows and macOS it is built on the OS's TLS
//! through native-tls — SChannel, Security.framework — so the machine's own
//! trust store decides whether the box's certificate (Let's Encrypt, today)
//! and GitHub's are believed, and no C crypto library has to be built for a
//! target to check the code for it. On Linux it is rustls with the
//! system's CA bundle, so one static binary runs on every distribution
//! without its OpenSSL (`os::tls`).

use std::io::{Read, Write};
use std::sync::OnceLock;
use std::time::Duration;

use ureq::TlsConnector;

use crate::net::Sock;

/// What every request says it is: this build's version (`crate::VERSION`).
pub const USER_AGENT: &str = concat!("daedalus-agent/", env!("DAEDALUS_VERSION"));

/// A shared agent: one connection pool, one TLS configuration.
pub fn agent() -> ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT
        .get_or_init(|| {
            ureq::AgentBuilder::new()
                .tls_connector(crate::os::tls())
                .user_agent(USER_AGENT)
                .build()
        })
        .clone()
}

/// For a long download: without a limit on the whole, but a silence ends it,
/// so whoever reads can look up and stop.
pub fn downloads() -> ureq::Agent {
    patient().build()
}

/// `downloads`, and never to an address that is not https, wherever a
/// redirect leads.
pub fn https_downloads() -> ureq::Agent {
    patient().https_only(true).build()
}

fn patient() -> ureq::AgentBuilder {
    const SILENCE: Duration = Duration::from_secs(20);
    ureq::AgentBuilder::new()
        .tls_connector(crate::os::tls())
        .user_agent(USER_AGENT)
        .timeout_connect(SILENCE)
        .timeout_read(SILENCE)
}

/// TLS to `host` over a connection already made (net.rs `Dialer`), with the
/// trust every other request has.
pub fn secure(host: &str, sock: Sock) -> Result<Box<dyn ureq::ReadWrite>, String> {
    crate::os::tls()
        .connect(host, Box::new(Carrier(sock)))
        .map_err(|e| e.to_string())
}

/// A `Sock` as the TLS stacks take one.
struct Carrier(Sock);

impl std::fmt::Debug for Carrier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Carrier")
    }
}
impl Read for Carrier {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}
impl Write for Carrier {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}
impl ureq::ReadWrite for Carrier {
    fn socket(&self) -> Option<&std::net::TcpStream> {
        match &self.0 {
            Sock::Tcp(s) => Some(s),
            _ => None,
        }
    }
}
