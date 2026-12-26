//! What the controller answers in the app's place: the bootstrap and the
//! reader channel's token. The phone API's half is `phone/door.rs`.
use super::*;
use crate::controller::admission::{admits, Caller};
use daedalus_controller_core::operations::{all, Action};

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

/// `GET /operations/bootstrap`: the page's revision, the operations it may
/// call, and for a device every operation this box has: its screens may be
/// newer than the box, and one missing here means "update". Every one is authorized again when it is called; this list only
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
    let device = match web.device(headers).await {
        Ok(device) => device,
        Err(status) => return Ok(refuse(status)),
    };
    let caller = if by_reader {
        Caller::Reader
    } else if let Some(device) = &device {
        device.caller
    } else {
        let person = gate.person(headers).await?;
        person.map_or(Caller::Stranger, |(_, role)| Caller::Person(role))
    };
    let offered: Vec<_> = all()
        .filter(|a| a.browser.is_some() && operations::handler(a.id).is_some())
        .collect();
    let ids = |may: &dyn Fn(&Action) -> bool| -> Vec<&str> {
        offered.iter().filter(|a| may(a)).map(|a| a.id).collect()
    };
    let mut value = serde_json::json!({
        "version": 1,
        "revision": web.revision,
        "allowed": ids(&|a| admits(a, caller)),
    });
    if let Some(device) = &device {
        value["offers"] = ids(&|_| true).into();
        // Whose answers these are: an app drops what it kept when this changes.
        value["as"] = format!("{} {:?}", device.person, device.caller).into();
    }
    if super::own_home::here() {
        value["ownHome"] = true.into();
    }
    if let Some(begins) = super::own_home::begins(&web.handlers).await {
        value["begins"] = begins.into();
    }
    if !by_reader {
        value["signedIn"] = (!matches!(caller, Caller::Stranger)).into();
    }
    let mut response = said(StatusCode::OK, &value);
    // "0": the logs are here, and the reader's key does not open them.
    if device.is_none()
        && env::var_os("DAEDALUS_VIEWER_SOCKET").is_some_and(|s| Path::new(&s).is_absolute())
    {
        response.headers_mut().insert(
            "x-log-viewer",
            header::HeaderValue::from_static(if by_reader { "0" } else { "1" }),
        );
    }
    Ok(response)
}

fn said(status: StatusCode, value: &serde_json::Value) -> Response<Body> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CACHE_CONTROL, "no-store")
        .body(full(value.to_string()))
        .unwrap_or_else(|_| refuse(StatusCode::INTERNAL_SERVER_ERROR))
}
