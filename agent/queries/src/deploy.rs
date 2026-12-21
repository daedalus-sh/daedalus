//! The deploy reader's reads (wave 6.8.2): what the deploy platform's pages
//! ask of GitHub, Vercel, the box's registry and the apps' icon paths, which
//! the controller reaches only through the sealed `daedalus-deploy-reader`
//! container (`agent/edge/src/deploy.rs`). The controller names a source and
//! a path; this module decides whether the reader may send it, and the
//! reader sends nothing else:
//!
//! - GitHub: `api.github.com`, the read-only installation grant the host
//!   mints for the reader (`host/deploy-grant.sh`), never the primary token.
//!   Only the paths the platform reads (`github_path`). `/users/<login>` goes
//!   anonymous, as Node sends it.
//! - Vercel: `api.vercel.com`, the box's Vercel token, read-only use: the
//!   reads `offbox.rs` makes, with their query keys (`vercel_path`).
//! - The registry: the box's zot, anonymous (its access control gives
//!   anonymous pull-only): a manifest or a blob of an app's repository.
//! - Icons: `http://app-<name>:3000` on the apps network, or an off-box
//!   site's public `https://<host>`, one path at a time (the page, then what
//!   it declares, then the fallbacks), capped.
//!
//! First-image checks use HEAD. Other reads use GET. The request crosses the socket as one JSON line of at
//! most [`FRAME`] bytes; the reply as one JSON object of at most [`REPLY`]:
//! `{"status": <HTTP status>|null, "error": "no-token"|"timeout"|
//! "unreachable"|"invalid-path"|"quota"|"malformed"|null, "retryAfterMs":
//! <ms>|null, "digest": <docker-content-digest>|null, "json": <a JSON
//! answer>|null, "bytes": <base64 of an icon's body>|null}`.
pub mod candidate;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const GITHUB: &str = "api.github.com";
pub const VERCEL: &str = "api.vercel.com";
/// One request frame, at most.
pub const FRAME: usize = 2048;
/// One reply crossing the socket, at most.
pub const REPLY: usize = 4 * 1024 * 1024;
/// One JSON answer from GitHub, Vercel or the registry, at most.
pub const BODY: usize = 3 * 1024 * 1024;
/// One icon or page, at most (icons.rs `MAX_PROBED_BYTES` for the icon; a
/// page is read for its declared icons).
pub const ICON_BODY: usize = 256 * 1024;

/// What the controller asks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "kebab-case")]
pub enum Ask {
    /// A GitHub read with the reader's grant for one installation: the
    /// owner's when `installation` is None, else that installation's (the
    /// card's one grant per installation).
    Github {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        installation: Option<i64>,
    },
    /// The App's installations as the host's minter last saw them, with no
    /// token: the owner's file, the others, and the accounts refused a grant.
    Installations,
    /// A GitHub read sent with no credential at all.
    GithubAnonymous {
        path: String,
    },
    /// App creation uses the two fixed public owner lookup deadlines.
    GithubOwner {
        path: String,
        retry: bool,
    },
    Vercel {
        path: String,
    },
    /// Settings › Integrations › Vercel › Replace token: the candidate,
    /// checked with its own GETs (candidate.rs) and never kept.
    VercelCandidate {
        token: candidate::Candidate,
    },
    /// Status only. Never follow redirects or read a blob for image discovery.
    ManifestHead {
        path: String,
    },
    /// `/v2/<repo>/manifests/<reference>` or `/v2/<repo>/blobs/<digest>`.
    Registry {
        path: String,
    },
    /// One icon path of one app (`app` set) or one off-box site (`host`).
    Icon {
        app: Option<String>,
        host: Option<String>,
        path: String,
    },
}

impl Ask {
    /// Whether the reader may send this read at all.
    pub fn allowed(&self) -> bool {
        match self {
            Ask::Github { path, installation } => {
                github_path(path) && installation.is_none_or(|i| i > 0)
            }
            Ask::Installations => true,
            Ask::GithubAnonymous { path } | Ask::GithubOwner { path, .. } => anonymous_path(path),
            Ask::Vercel { path } => vercel_path(path),
            Ask::VercelCandidate { token } => candidate::shape_error(&token.0).is_none(),
            Ask::ManifestHead { path } => manifest_head(path),
            Ask::Registry { path } => registry_path(path),
            Ask::Icon { app, host, path } => {
                icon_path(path)
                    && match (app, host) {
                        (Some(a), None) => app_name(a),
                        (None, Some(h)) => public_host(h),
                        _ => false,
                    }
            }
        }
    }

    pub fn frame(&self) -> Vec<u8> {
        let mut f = serde_json::to_vec(self).expect("an ask serializes");
        f.push(b'\n');
        f
    }

    /// The frame as read, None for anything not an allowed ask.
    pub fn decode(frame: &[u8]) -> Option<Ask> {
        let line = frame.strip_suffix(b"\n")?;
        if line.len() >= FRAME || line.contains(&b'\n') {
            return None;
        }
        let ask: Ask = serde_json::from_slice(line).ok()?;
        ask.allowed().then_some(ask)
    }
}

/// The reply, as the reader writes it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub status: Option<u16>,
    pub error: Option<String>,
    pub retry_after_ms: Option<i64>,
    pub digest: Option<String>,
    pub json: Option<Value>,
    pub bytes: Option<String>,
}

impl Answer {
    pub fn failed(error: &str) -> Self {
        Answer {
            error: Some(error.into()),
            ..Default::default()
        }
    }

    /// A page or icon: its status and body.
    pub fn raw(status: u16, body: &[u8]) -> Self {
        use base64::Engine as _;
        Answer {
            status: Some(status),
            bytes: Some(base64::engine::general_purpose::STANDARD.encode(body)),
            ..Default::default()
        }
    }

    /// The body of [`Answer::raw`].
    pub fn body(&self) -> Option<Vec<u8>> {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD
            .decode(self.bytes.as_deref()?)
            .ok()
    }
}

fn split(path: &str) -> Option<(&str, Option<&str>)> {
    if !path.starts_with('/') || path.len() > 1024 {
        return None;
    }
    if !path
        .bytes()
        .all(|b| b.is_ascii_graphic() && !b"#\\\"'<>`{}|^".contains(&b))
    {
        return None;
    }
    Some(match path.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (path, None),
    })
}

/// One path segment as a URL carries it: unreserved characters and
/// percent-escapes, never `.` or `..` alone, and no escape that spells one
/// (`%2e`) or a backslash. An escaped `/` stays one segment: a branch name
/// crosses that way (`encodeURIComponent`).
fn segment(s: &str) -> bool {
    if s.is_empty() || s == "." || s == ".." || s.len() > 200 {
        return false;
    }
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => {
                let Some(hex) = s.get(i + 1..i + 3) else {
                    return false;
                };
                let Ok(v) = u8::from_str_radix(hex, 16) else {
                    return false;
                };
                if matches!(v, b'.' | b'\\') || v < 0x20 {
                    return false;
                }
                i += 3;
            }
            c if c.is_ascii_alphanumeric() || b"-._~+@:=,!$&*;".contains(&c) => i += 1,
            _ => return false,
        }
    }
    true
}

fn number(s: &str) -> bool {
    !s.is_empty() && s.len() <= 19 && s.bytes().all(|b| b.is_ascii_digit())
}

/// Each `k=v` of a query: the key one of `keys`, the value `ok`.
/// A query key and the check its value must pass.
type Key = (&'static str, fn(&str) -> bool);

fn query(q: Option<&str>, keys: &[Key]) -> bool {
    let Some(q) = q else { return true };
    let mut seen = Vec::new();
    q.split('&').all(|kv| {
        let Some((k, v)) = kv.split_once('=') else {
            return false;
        };
        if seen.contains(&k) {
            return false;
        }
        seen.push(k);
        keys.iter().any(|(key, ok)| *key == k && ok(v))
    })
}

/// A GitHub login or repository name segment.
fn gh_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
}

fn github_pages_env(v: &str) -> bool {
    v == "github-pages"
}

/// The GitHub reads the deploy platform makes (`offbox.rs`, `sweep.rs`,
/// `create.rs`, `actions.rs`, the builder tab, the build commit).
pub fn github_path(path: &str) -> bool {
    let Some((p, q)) = split(path) else {
        return false;
    };
    let parts: Vec<&str> = p[1..].split('/').collect();
    let per_page: Key = ("per_page", number);
    match parts.as_slice() {
        ["rate_limit"] => q.is_none(),
        ["installation", "repositories"] => query(q, &[per_page, ("page", number)]),
        ["repositories", id] => number(id) && q.is_none(),
        ["repos", o, n, rest @ ..] if gh_name(o) && gh_name(n) => match rest {
            [] | ["pages"] | ["pages", "builds", "latest"] => q.is_none(),
            ["pages", "builds"] => query(q, &[per_page]),
            ["deployments"] => query(q, &[("environment", github_pages_env), per_page]),
            ["deployments", id, "statuses"] => number(id) && query(q, &[per_page]),
            // sweep.ts joins a branch's segments with `/`; actions.ts escapes them.
            ["commits", r @ ..] => !r.is_empty() && r.iter().all(|s| segment(s)) && q.is_none(),
            ["contents", file @ ..] => {
                !file.is_empty() && file.iter().all(|s| segment(s)) && q.is_none()
            }
            _ => false,
        },
        _ => false,
    }
}

/// What goes to GitHub with no credential: a user's public profile.
pub fn anonymous_path(path: &str) -> bool {
    matches!(split(path), Some((p, None)) if p.strip_prefix("/users/").is_some_and(gh_name))
}

fn vercel_value(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 200
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._%".contains(&b))
}

/// The Vercel reads `offbox.rs` makes, with the query keys it sends.
pub fn vercel_path(path: &str) -> bool {
    let Some((p, q)) = split(path) else {
        return false;
    };
    let keys: [Key; 9] = [
        ("teamId", vercel_value),
        ("limit", number),
        ("projectId", vercel_value),
        ("from", number),
        ("until", number),
        ("since", number),
        ("startTimestamp", number),
        ("endTimestamp", number),
        ("target", vercel_value),
    ];
    let parts: Vec<&str> = p[1..].split('/').collect();
    let shape = match parts.as_slice() {
        ["v2", "user"] | ["v2", "teams"] | ["v10", "projects"] | ["v6", "deployments"] => true,
        // The token describing itself (Settings › Integrations: its expiry).
        ["v5", "user", "tokens", "current"] => true,
        ["v2", "teams", id] | ["v9", "projects", id] | ["v6", "domains", id, "config"] => {
            segment(id)
        }
        ["v9", "projects", id, "domains"] => segment(id),
        _ => false,
    };
    shape && query(q, &keys)
}

fn digest(s: &str) -> bool {
    s.strip_prefix("sha256:")
        .is_some_and(|h| h.len() == 64 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

/// An app name as the registry holds it (builds.rs `is_app_name`).
pub fn app_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 63
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

/// A tag: what OCI allows.
fn tag(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

/// The exact repository and reference pulled by a new app. HEAD may name
/// a nested image. The GET and blob allowlist remains limited to app names.
fn manifest_head(path: &str) -> bool {
    let Some((p, None)) = split(path) else {
        return false;
    };
    let Some((repo, reference)) = p
        .strip_prefix("/v2/")
        .and_then(|p| p.rsplit_once("/manifests/"))
    else {
        return false;
    };
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    repo.split(['/', '.', '_', '-']).all(|s| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    }) && reference.len() <= 128
        && reference.bytes().next().is_some_and(word)
        && reference.bytes().all(|b| word(b) || b".:-".contains(&b))
}

/// An app's image: `/v2/<app>/manifests/<tag|digest>` or
/// `/v2/<app>/blobs/<digest>`, no query.
pub fn registry_path(path: &str) -> bool {
    let Some((p, None)) = split(path) else {
        return false;
    };
    let parts: Vec<&str> = p[1..].split('/').collect();
    match parts.as_slice() {
        ["v2", repo, "manifests", r] => app_name(repo) && (tag(r) || digest(r)),
        ["v2", repo, "blobs", d] => app_name(repo) && digest(d),
        _ => false,
    }
}

/// An off-box site's public hostname: DNS labels, at least two, no port.
pub fn public_host(h: &str) -> bool {
    let labels: Vec<&str> = h.split('.').collect();
    h.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        && !labels.last().unwrap().bytes().all(|b| b.is_ascii_digit())
}

/// The page itself, or one icon path: absolute, no query or fragment, no
/// dot segments.
pub fn icon_path(path: &str) -> bool {
    path == "/" || matches!(split(path), Some((p, None)) if p[1..].split('/').all(segment))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_paths_are_the_platform_s_reads_and_nothing_else() {
        for ok in [
            "/rate_limit",
            "/installation/repositories?per_page=100&page=2",
            "/repositories/4242",
            "/repos/octo/iris",
            "/repos/octo/iris/pages",
            "/repos/octo/iris/pages/builds/latest",
            "/repos/octo/iris/pages/builds?per_page=8",
            "/repos/octo/iris/deployments?environment=github-pages&per_page=1",
            "/repos/octo/iris/deployments/555/statuses?per_page=1",
            "/repos/octo/iris/commits/main",
            "/repos/octo/iris/commits/release%2Fv1",
            "/repos/octo/iris/commits/release/v1",
            "/repos/octo/iris/contents/railpack.json",
            "/repos/octo/iris/contents/app/Dockerfile",
        ] {
            assert!(github_path(ok), "{ok}");
        }
        for no in [
            "/user",
            "/app",
            "/rate_limit?x=1",
            "/installation/repositories?per_page=1&per_page=2",
            "/repos/octo/iris/actions/runs",
            "/repos/octo/iris/check-runs",
            "/repos/octo/iris/deployments?environment=production",
            "/repos/octo/iris/contents/../secrets",
            "/repos/octo/iris/contents/%2e%2e/x",
            "/repos/octo/iris/commits/a/../c",
            "/repos/octo/iris/commits/%2E%2E",
            "/repos/../iris",
            "/repos/octo/iris/hooks",
            "repos/octo/iris",
            "/repos/octo/iris#x",
            "/users/octo",
        ] {
            assert!(!github_path(no), "{no}");
        }
        assert!(anonymous_path("/users/octo-cat"));
        assert!(!anonymous_path("/users/octo/repos"));
        assert!(!anonymous_path("/rate_limit"));
    }

    #[test]
    fn vercel_paths_are_offbox_s_reads_and_their_keys() {
        for ok in [
            "/v2/user",
            "/v2/teams?limit=50",
            "/v2/teams/team_abc",
            "/v10/projects?limit=1",
            "/v10/projects?limit=100&teamId=team_abc&from=1700000000000",
            "/v9/projects/my-site?teamId=team_abc",
            "/v9/projects/prj_1/domains",
            "/v6/domains/example.com/config",
            "/v6/deployments?projectId=prj_1&limit=1&target=production",
            "/v5/user/tokens/current",
        ] {
            assert!(vercel_path(ok), "{ok}");
        }
        for no in [
            "/v13/deployments",
            "/v9/projects/prj_1/env",
            "/v2/user?token=x",
            "/v1/integrations",
            "/v9/projects/..",
        ] {
            assert!(!vercel_path(no), "{no}");
        }
    }

    #[test]
    fn registry_and_icon_reads_name_one_app_s_image_or_one_path() {
        let d = format!("sha256:{}", "a".repeat(64));
        let head = |path: &str| Ask::ManifestHead { path: path.into() }.allowed();
        assert!(head("/v2/iris/manifests/latest"));
        assert!(head("/v2/team/image_v2/manifests/_release"));
        assert!(!head("/v2/team/../iris/manifests/latest"));
        assert!(!head("/v2/team//iris/manifests/latest"));
        assert!(!head(&format!("/v2/iris/blobs/{d}")));
        assert!(!head("/v2/iris/manifests/latest?x=1"));
        assert!(registry_path("/v2/iris/manifests/latest"));
        assert!(registry_path(&format!("/v2/iris/manifests/{d}")));
        assert!(registry_path(&format!("/v2/iris/blobs/{d}")));
        assert!(!registry_path("/v2/_catalog"));
        assert!(!registry_path("/v2/cache/iris/manifests/buildkit"));
        assert!(!registry_path("/v2/iris/blobs/uploads/"));
        assert!(!registry_path("/v2/iris/manifests/latest?x=1"));
        assert!(icon_path("/"));
        assert!(icon_path("/icon.svg"));
        assert!(icon_path("/static/brand/icon-192.png"));
        assert!(!icon_path("/../etc/passwd"));
        assert!(!icon_path("/icon.svg?v=2"));
        assert!(!icon_path("//evil.example/x"));
        assert!(public_host("site.example.com"));
        for no in [
            "localhost",
            "10.0.0.1",
            "a.b:80",
            "Upper.example",
            "-a.example",
        ] {
            assert!(!public_host(no), "{no}");
        }
    }

    #[test]
    fn a_frame_is_one_allowed_ask_on_one_line() {
        let ask = Ask::Icon {
            app: Some("iris".into()),
            host: None,
            path: "/icon.svg".into(),
        };
        assert_eq!(Ask::decode(&ask.frame()), Some(ask));
        let both = Ask::Icon {
            app: Some("iris".into()),
            host: Some("iris.example.com".into()),
            path: "/".into(),
        };
        assert_eq!(Ask::decode(&both.frame()), None);
        let wide = Ask::Github {
            installation: None,
            path: "/repos/o/n/hooks".into(),
        };
        assert_eq!(Ask::decode(&wide.frame()), None);
        assert_eq!(
            Ask::decode(br#"{"source":"github","path":"/rate_limit"}"#),
            None
        );
        let mut long = br#"{"source":"github","path":"/repos/o/n/contents/"#.to_vec();
        long.extend(std::iter::repeat_n(b'a', FRAME));
        long.extend(b"\"}\n");
        assert_eq!(Ask::decode(&long), None);
    }
}
