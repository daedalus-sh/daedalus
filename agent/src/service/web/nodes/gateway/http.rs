//! A single LiteLLM exchange. No redirects or retries. Require Hyper's
//! end-of-body even for writes, including the final chunk of chunked replies.
use super::{Http, Value};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::{Request, Uri};
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

impl Http {
    /// Reconcile runs on a blocking worker. One deadline covers DNS, TLS,
    /// request and reply. Dropping the runtime cancels the connection too.
    pub(super) fn call(&self, path: &str, body: Option<&Value>) -> Result<Value, String> {
        self.send(if body.is_some() { "POST" } else { "GET" }, path, body)
    }

    pub(super) fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "gateway runtime unavailable")?;
        let result = runtime
            .block_on(async {
                tokio::time::timeout(self.timeout, self.exchange(method, path, body))
                    .await
                    .map_err(|_| "gateway timed out")?
            })
            .map_err(|error| format!("{path}: {error}"));
        // A pending OS resolver must not extend the deadline on runtime drop.
        runtime.shutdown_background();
        result
    }

    async fn exchange(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, String> {
        let invalid = "invalid gateway URL";
        let uri = format!("{}{path}", self.base)
            .parse::<Uri>()
            .map_err(|_| invalid)?;
        let tls = match uri.scheme_str() {
            Some("https") => true,
            Some("http") => false,
            _ => return Err(invalid.into()),
        };
        let authority = uri.authority().ok_or(invalid)?;
        // Never substitute the default port for a malformed explicit port.
        if authority.as_str().contains('@')
            || (authority.as_str() != authority.host() && uri.port_u16().is_none())
            || self.base.contains(['?', '#'])
        {
            return Err(invalid.into());
        }
        let host = authority.host();
        let host = host
            .strip_prefix('[')
            .and_then(|v| v.strip_suffix(']'))
            .unwrap_or(host);
        let port = uri.port_u16().unwrap_or(if tls { 443 } else { 80 });
        let payload = match body {
            Some(value) => serde_json::to_vec(value).map_err(|_| "invalid gateway body")?,
            None => Vec::new(),
        };
        let mut authorization =
            hyper::header::HeaderValue::from_str(&format!("Bearer {}", self.key))
                .map_err(|_| "invalid gateway authorization")?;
        authorization.set_sensitive(true);
        let request = Request::builder()
            .method(method)
            .uri(uri.path_and_query().ok_or(invalid)?.as_str())
            .header("Host", authority.as_str())
            .header("Authorization", authorization)
            .header("Content-Type", "application/json")
            .header("Accept-Encoding", "identity")
            .header("Connection", "close")
            .body(Full::new(Bytes::from(payload)))
            .map_err(|_| "invalid gateway request")?;
        let stream = TcpStream::connect((host, port))
            .await
            .map_err(|_| "gateway unavailable")?;
        if !tls {
            return send(stream, request).await;
        }
        // The same Mozilla root set as ureq's default Linux TLS connector.
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|_| "gateway TLS unavailable")?
        .with_root_certificates(rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        })
        .with_no_client_auth();
        let server = ServerName::try_from(host.to_owned()).map_err(|_| invalid)?;
        let stream = TlsConnector::from(Arc::new(config))
            .connect(server, stream)
            .await
            .map_err(|_| "gateway TLS failed")?;
        send(stream, request).await
    }
}

async fn send<T: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    stream: T,
    request: Request<Full<Bytes>>,
) -> Result<Value, String> {
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .map_err(|_| "gateway connection failed")?;
    tokio::spawn(connection);
    let response = sender
        .send_request(request)
        .await
        .map_err(|_| "gateway request failed")?;
    let status = response.status();
    let mut body = response.into_body();
    let mut bytes = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| "incomplete gateway reply")?;
        if status.is_success() {
            if let Some(data) = frame.data_ref() {
                bytes.extend_from_slice(data);
            }
        }
    }
    if !status.is_success() {
        return Err(format!("gateway returned {}", status.as_u16()));
    }
    Ok(serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}
