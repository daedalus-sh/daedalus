//! What the controller answers in the app's place once its own sign-in is the
//! only one (`DAEDALUS_WEB_SIGNIN=only`): the bootstrap, the reader channel's
//! token and the retired join doors. The phone API's half is `phone/door.rs`.
//! With these, no request of any kind has the app left to go to.
use super::*;

/// The reader token's env file (`READER_TOKEN=…`), the one the shotter's
/// browser is handed (nix `modules/shotter`).
const TOKEN: &str = "DAEDALUS_READER_TOKEN_FILE";

/// Whether a request carries the reader token: the networkless browser's
/// credential, which names no person, reads and never writes. Held as a file,
/// asked on every request; no file, no reader.
pub(super) fn reader(headers: &hyper::HeaderMap) -> bool {
    let mut all = headers.get_all("x-reader-token").iter();
    let token = all.next().and_then(|v| v.to_str().ok()).unwrap_or_default();
    all.next().is_none() && !token.is_empty() && mcp::gate::held(TOKEN, "READER_TOKEN=", token)
}

/// Whether an operation is a reader's: a read whose policy is a session's.
/// An administrator's read (a revealed variable) is a person's alone.
fn reads(a: &daedalus_controller_core::operations::Adapter) -> bool {
    use daedalus_controller_core::operations::{Mode, Policy};
    a.mode == Mode::Read && matches!(a.policy, Policy::Session | Policy::SignIn)
}

/// Whether a reader may ask for `id` at all.
pub(super) fn readable(catalog: &Catalog, id: &str) -> bool {
    catalog.browser().any(|(row, a)| row == id && reads(a))
}

/// `GET /operations/bootstrap`: the page's revision and the operations it may
/// call. Every one is authorized again when it is called; this list only
/// spares the page asking for what it would be refused.
pub(super) async fn bootstrap(
    web: &Web,
    gate: &access::Gate,
    headers: &hyper::HeaderMap,
    by_reader: bool,
) -> anyhow::Result<Response<Body>> {
    if by_reader && !reader(headers) {
        return Ok(refuse(StatusCode::FORBIDDEN));
    }
    let person = if by_reader {
        None
    } else {
        gate.person(headers).await?
    };
    let live = web.dispatch.live();
    let allowed: Vec<&str> = live
        .catalog
        .browser()
        .filter(|(id, a)| {
            if by_reader {
                return reads(a);
            }
            let Some(access) = live.catalog.access(id) else {
                return false;
            };
            access == Access::SignIn
                || person
                    .as_ref()
                    .is_some_and(|(_, role)| daedalus_people::permits(*role, access))
        })
        .filter(|(id, _)| operations::handler(id).is_some())
        .map(|(id, _)| id)
        .collect();
    let mut value = serde_json::json!({
        "version": 1,
        "revision": web.revision,
        "allowed": allowed,
    });
    if !by_reader {
        value["signedIn"] = person.is_some().into();
    }
    let mut response = said(StatusCode::OK, &value);
    if !by_reader
        && env::var_os("DAEDALUS_VIEWER_SOCKET").is_some_and(|s| Path::new(&s).is_absolute())
    {
        response
            .headers_mut()
            .insert("x-log-viewer", header::HeaderValue::from_static("1"));
    }
    Ok(response)
}

/// `POST /api/node/pair` and `POST /api/agent/enroll`: the joins from before
/// the invitations. A machine or a phone joins through
/// `/api/agent/enroll/{challenge,redeem}` now (access/enrollment.rs), and an
/// old client hears what the app told it, in the same words.
pub(super) async fn paused(body: Incoming) -> Response<Body> {
    let (status, why) = match Limited::new(body, 4096).collect().await {
        Err(e) if e.is::<http_body_util::LengthLimitError>() => {
            (StatusCode::PAYLOAD_TOO_LARGE, "the body is too large")
        }
        Err(_) => (StatusCode::BAD_REQUEST, "the body could not be read"),
        Ok(b) => {
            let text = String::from_utf8_lossy(&b.to_bytes()).into_owned();
            let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
            if serde_json::from_str::<serde::de::IgnoredAny>(text).is_ok() {
                (StatusCode::SERVICE_UNAVAILABLE, "Enrollment is paused")
            } else {
                (StatusCode::BAD_REQUEST, "the body is not JSON")
            }
        }
    };
    said(status, &serde_json::json!({ "error": why }))
}

fn said(status: StatusCode, value: &serde_json::Value) -> Response<Body> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CACHE_CONTROL, "no-store")
        .body(full(value.to_string()))
        .unwrap_or_else(|_| refuse(StatusCode::INTERNAL_SERVER_ERROR))
}
