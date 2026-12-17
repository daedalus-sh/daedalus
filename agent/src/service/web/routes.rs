//! Only named resources cross the temporary legacy channel. No path
//! normalization by the receiving server can expand this allow-list.
use daedalus_controller_core::operations::{Catalog, Endpoint, Mode, Policy};
use hyper::Method;
#[derive(Debug, PartialEq)]
pub(super) enum Route<'a> {
    Operation(&'a str),
    Bootstrap,
    Viewer,
    Dispatch,
    Reader(&'a str),
    Resource,
    Page,
    Missing,
}
pub(super) fn route<'a>(catalog: &Catalog, method: &Method, path: &'a str) -> Route<'a> {
    use Route::*;
    if !path.starts_with('/')
        || path.contains("//")
        || path.contains(['\\', '%', '#'])
        || path.split('/').any(|p| p == "." || p == "..")
    {
        return Missing;
    }
    if let Some(id) = path.strip_prefix("/operations/") {
        if method == Method::GET && id == "bootstrap" {
            return Bootstrap;
        }
        // Either owner: who serves a routed operation is decided in
        // `Web::handle`, after the same authorization in both cases.
        if method == Method::GET
            && catalog.lookup(&Endpoint::Browser, id).is_some_and(|a| {
                a.mode == Mode::Read && matches!(a.policy, Policy::Session | Policy::SignIn)
            })
        {
            return Reader(id);
        }
        if method == Method::POST && catalog.lookup(&Endpoint::Browser, id).is_some() {
            return Operation(id);
        }
        return Missing;
    }
    if path == "/api/log-viewer" && method == Method::POST {
        return Viewer;
    }
    if path == "/api/dispatch" && method == Method::GET {
        return Dispatch;
    }
    let parts: Vec<_> = path[1..].split('/').collect();
    let valid = match parts.as_slice() {
        ["api", "agent", "enroll"] | ["api", "node", "pair"] | ["api", "github", "webhook"] => {
            method == Method::POST
        }
        ["api", "app-icon" | "deploy-shot", name] if !name.is_empty() => method == Method::GET,
        ["api", "shot-run", run, file] if !run.is_empty() && !file.is_empty() => {
            method == Method::GET
        }
        ["api", "auth", action, ..] if !action.is_empty() => method == Method::GET,
        ["api", "grafana-embed" | "profile-picture" | "healthz"]
        | ["settings", "github", "callback"] => method == Method::GET,
        ["api", "v1", first, ..] if !first.is_empty() => {
            matches!(*method, Method::GET | Method::POST)
        }
        ["mcp"] | ["mcp", "aoe" | "league"] => {
            matches!(*method, Method::GET | Method::POST | Method::DELETE)
        }
        ["api" | "mcp" | "operations" | "_serverFn", ..] => false,
        _ if matches!(*method, Method::GET | Method::HEAD) => return Page,
        _ => false,
    };
    if valid {
        Resource
    } else {
        Missing
    }
}
