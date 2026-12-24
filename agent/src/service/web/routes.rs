//! Only named resources are served. No path
//! normalization by the receiving server can expand this allow-list.
use crate::controller::admission::{admits, Caller};
use daedalus_controller_core::operations::{find, Action};
use hyper::Method;
#[derive(Debug)]
pub(super) enum Route {
    Operation(&'static Action),
    Bootstrap,
    Viewer,
    Reader(&'static Action),
    Resource,
    Page,
    Missing,
}
pub(super) fn route(method: &Method, path: &str) -> Route {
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
        return match find(id).filter(|a| a.browser.is_some()) {
            Some(action) if method == Method::POST => Operation(action),
            Some(action) if method == Method::GET && admits(action, Caller::Reader) => {
                Reader(action)
            }
            _ => Missing,
        };
    }
    if path == "/api/log-viewer" && method == Method::POST {
        return Viewer;
    }
    let parts: Vec<_> = path[1..].split('/').collect();
    let valid = match parts.as_slice() {
        ["api", "agent", "enroll"] | ["api", "node", "pair"] | ["api", "github", "webhook"] => {
            method == Method::POST
        }
        ["api", "app-icon" | "deploy-shot" | "part-picture", name] if !name.is_empty() => {
            method == Method::GET
        }
        ["api", "shot-run", run, file] if !run.is_empty() && !file.is_empty() => {
            method == Method::GET
        }
        // Auth.js's `/api/auth/*` went with the panel's legacy sign-in (6.4.5).
        ["api", "profile-picture" | "healthz"] | ["settings", "github", "callback"] => {
            method == Method::GET
        }
        ["api", "v1", first, ..] if !first.is_empty() => {
            matches!(*method, Method::GET | Method::POST)
        }
        ["mcp", ..] if super::mcp::endpoint(path) => {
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
