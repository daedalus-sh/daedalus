//! The native app's views (`/api/v1/*`, `app/src/host/api/v1/views.ts`)
//! whose inputs the controller fills, as a tab's (`inputs.rs`): each view is
//! named as a tab (`api`, then the view), its inputs are specs like any
//! tab's, and the same catalog, sockets and comparison carry them.
//!
//! At `rust` the controller names the inputs in `x-controller-inputs` beside
//! `x-controller-view`, a nonce only it mints (the inbound header allow-list
//! drops both); the app leaves each input at its failed-read value and
//! echoes the nonce, and the controller fills the reply. At `both` the app
//! computes the input and a copy of its reply is filled and compared.
//!
//! Today one view: `/api/v1/claude`, each machine's Claude Code release gap
//! (`api.claude.feeds`, the same read as System › Claude's).
use super::*;

pub(in crate::service::web) const VIEW: &str = "x-controller-view";

/// The views with inputs: the path, and the module and tab their specs name.
const VIEWS: &[(&str, &str, &str)] = &[("/api/v1/claude", "api", "claude")];

pub(in crate::service::web) struct View {
    nonce: String,
    inputs: Vec<inputs::Enabled>,
    compared: Vec<compare::Compared>,
    start: std::time::Instant,
}

impl View {
    /// The view a phone's GET names, if any of its inputs is not `node`.
    pub(in crate::service::web) fn new(
        all: &Inputs,
        method: &hyper::Method,
        path: &str,
        headers: &hyper::HeaderMap,
    ) -> Option<Self> {
        if method != hyper::Method::GET || headers.contains_key("x-reader-token") {
            return None;
        }
        let &(_, module, tab) = VIEWS.iter().find(|(p, _, _)| *p == path)?;
        let inputs = inputs::select(&all.tab, &json!({"module": module, "tab": tab}));
        let compared = compare::select_view(&all.compare, module, tab);
        if inputs.is_empty() && compared.is_empty() {
            return None;
        }
        let mut random = [0; 16];
        OsRng.fill_bytes(&mut random);
        Some(Self {
            nonce: format!("view-{:032x}", u128::from_le_bytes(random)),
            inputs,
            compared,
            start: std::time::Instant::now(),
        })
    }
    /// Name the `rust` inputs to the app; a view with none is asked plainly.
    pub(in crate::service::web) fn attach(&self, request: &mut Request<Body>) -> Result<()> {
        request.headers_mut().remove(VIEW);
        request.headers_mut().remove(inputs::HEADER);
        if !self.inputs.is_empty() {
            request.headers_mut().insert(VIEW, self.nonce.parse()?);
            request
                .headers_mut()
                .insert(inputs::HEADER, inputs::header(&self.inputs).parse()?);
        }
        Ok(())
    }
}

/// Fill the `rust` inputs of a 200 the app answered for this view, then
/// compare the `both` ones off the request's path.
pub(in crate::service::web) async fn compose(
    view: Option<View>,
    mut response: Response<Body>,
) -> Result<Response<Body>> {
    let unique = response.headers().get_all(VIEW).iter().count() == 1;
    let echo = response.headers_mut().remove(VIEW);
    let Some(view) = view.filter(|_| response.status() == StatusCode::OK) else {
        return Ok(response);
    };
    let filled = !view.inputs.is_empty();
    if filled {
        ensure!(
            unique && echo.is_some_and(|v| v == view.nonce.as_str()),
            "missing view authorization"
        );
    }
    let (mut parts, body) = response.into_parts();
    ensure!(
        !parts.headers.contains_key(header::CONTENT_ENCODING),
        "encoded view"
    );
    let bytes = timeout(Duration::from_secs(3), bounded_bytes(body, 2 * 1024 * 1024)).await??;
    let Ok(mut reply) = serde_json::from_slice::<Value>(&bytes) else {
        ensure!(!filled, "invalid view reply");
        return Ok(Response::from_parts(parts, full(bytes)));
    };
    if filled {
        ensure!(
            view.start.elapsed() < Duration::from_secs(8) && reply.is_object(),
            "stale or unrelated view"
        );
        inputs::fill_direct(&mut reply, view.inputs).await?;
    }
    if !view.compared.is_empty() {
        tokio::spawn(compare::view(view.compared, reply.clone()));
    }
    if !filled {
        return Ok(Response::from_parts(parts, full(bytes)));
    }
    parts.headers.remove(header::CONTENT_LENGTH);
    parts.headers.remove(header::ETAG);
    Ok(Response::from_parts(
        parts,
        full(serde_json::to_vec(&reply)?),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(rust: bool) -> Inputs {
        let socket = |key: &str| match key {
            "API_CLAUDE_FEEDS" if rust => Some(PathBuf::from("/nonexistent")),
            "API_CLAUDE_FEEDS_COMPARE" if !rust => Some(PathBuf::from("/nonexistent")),
            _ => None,
        };
        Inputs {
            tab: inputs::configured(socket),
            compare: compare::configured(socket),
            ..Inputs::default()
        }
    }

    #[test]
    fn only_the_view_a_phone_gets() {
        let all = inputs(true);
        let none = hyper::HeaderMap::new();
        let get = hyper::Method::GET;
        assert!(View::new(&all, &get, "/api/v1/claude", &none).is_some());
        assert!(View::new(&all, &hyper::Method::POST, "/api/v1/claude", &none).is_none());
        assert!(View::new(&all, &get, "/api/v1/claude/restart", &none).is_none());
        assert!(View::new(&all, &get, "/api/v1/apps", &none).is_none());
        let mut reader = hyper::HeaderMap::new();
        reader.insert("x-reader-token", "t".parse().unwrap());
        assert!(View::new(&all, &get, "/api/v1/claude", &reader).is_none());
        // Nothing at `rust` or `both`: the app is asked as it always was.
        assert!(View::new(&Inputs::default(), &get, "/api/v1/claude", &none).is_none());
    }

    #[test]
    fn rust_names_the_input_and_both_does_not() {
        let none = hyper::HeaderMap::new();
        let mut request = Request::new(full(""));
        request
            .headers_mut()
            .insert(VIEW, "forged".parse().unwrap());
        View::new(&inputs(true), &hyper::Method::GET, "/api/v1/claude", &none)
            .unwrap()
            .attach(&mut request)
            .unwrap();
        assert_eq!(request.headers()[inputs::HEADER], "api.claude.feeds");
        assert!(request.headers()[VIEW]
            .to_str()
            .unwrap()
            .starts_with("view-"));
        let mut request = Request::new(full(""));
        request
            .headers_mut()
            .insert(VIEW, "forged".parse().unwrap());
        View::new(&inputs(false), &hyper::Method::GET, "/api/v1/claude", &none)
            .unwrap()
            .attach(&mut request)
            .unwrap();
        assert!(!request.headers().contains_key(VIEW));
        assert!(!request.headers().contains_key(inputs::HEADER));
    }

    #[tokio::test]
    async fn a_reply_without_the_nonce_is_refused() {
        let none = hyper::HeaderMap::new();
        let view = View::new(&inputs(true), &hyper::Method::GET, "/api/v1/claude", &none);
        let response = Response::new(full(r#"{"machines":[]}"#));
        assert!(compose(view, response).await.is_err());
        // An error the app answered goes on as it is.
        let view = View::new(&inputs(true), &hyper::Method::GET, "/api/v1/claude", &none);
        let mut response = Response::new(full(r#"{"error":{}}"#));
        *response.status_mut() = StatusCode::UNAUTHORIZED;
        assert_eq!(
            compose(view, response).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
    }
}
