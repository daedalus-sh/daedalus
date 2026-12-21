//! Browser operations whose app handler has nothing left to do but answer
//! (stream G, 2026-12-21): the T3 Code restart's stale-tab refusal, the login
//! page's shell, Settings › Sign-in's issuer test, a module page's probe
//! dots, and the two registry tabs' skeletons. Each answers the app's bytes:
//!
//! - `t3code.restart_t3_code` (server/t3code.ts `restartT3CodeFn`): always the
//!   refusal an old tab gets; the restart itself is the named action.
//! - `shell.login_shell` (server/shell.ts `fetchLoginShell`): the stored
//!   theme (`preferences.theme`, apply/carry.rs) or the default, and the
//!   box's identity (`site.get`'s). Built, not registered: a sign-in
//!   operation stays with the app (dispatch.nix `signIn`, controller-core
//!   `Catalog::assign`) until that rule changes.
//! - `settings.test_oidc_issuer` (core/settings/sign-in.ts `testIssuer`): the
//!   issuer's discovery document, read with the app's `getJson` (lib/http.ts):
//!   the same attempt ladder, no redirect followed, a non-2xx answer final, a
//!   failed connection or a body that is no JSON tried again.
//! - `modules.probe_health` (server/modules.ts `fetchProbeHealth`): each named
//!   probe's verdict from `loadHealth` (lib/dashboard/health.ts), the metrics
//!   reader's `health` summary that the MCP `health` tool reads too.
//! - `registry.images_tab`, `registry.packages_tab` (lib/apps/registries.ts):
//!   the skeleton the app answers, every metric pending; the controller fills
//!   it (`daily::DEPLOY_COMPOSED`, `direct`'s registry targets) as it filled
//!   Node's.
use super::super::daily::read_fixed;
use super::super::operations::{ignored, Context, OpError};
use super::super::reports::{self, J};
use super::{default_theme, identity, raw_j, raw_text, theme_choice, Boxed};
use daedalus_queries::{summary::Summary, summary::LIMIT, Daily};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn jstr(s: &str) -> J {
    J::Str(s.encode_utf16().collect())
}
fn jobj(fields: Vec<(&str, J)>) -> J {
    J::Obj(
        fields
            .into_iter()
            .map(|(k, v)| (k.encode_utf16().collect(), v))
            .collect(),
    )
}
fn not_ok(reason: &str) -> J {
    jobj(vec![("ok", J::Bool(false)), ("reason", jstr(reason))])
}

// ── t3code.restart_t3_code ──────────────────────────────────────────────────

/// `restartT3CodeFn`: an old tab has no preview binding, so it is refused.
pub(in crate::service::web) fn restart_t3_code_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        ignored(input);
        raw_text(RESTART_REFUSED.into())
    })
}
const RESTART_REFUSED: &str =
    r#"{"outcome":"refused","detail":"Reload the page and preview the restart again."}"#;

// ── shell.login_shell ───────────────────────────────────────────────────────

/// `fetchLoginShell`: `{ theme, site }`. The theme is the controller's
/// `preferences.theme` (`{ presetId, scheme }`, carried over first when it
/// never was), the default when there is none, it is no choice, or the store
/// cannot be read: the login page never fails over its colours.
// Not in `operations.rs` HANDLERS: a sign-in operation stays with the app
// (controller-core `Catalog::assign`, dispatch.nix `signIn`), and the catalog
// holds every handled id assignable. Registered once that rule moves it.
#[allow(dead_code)]
pub(in crate::service::web) fn login_shell_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        ignored(input);
        let stored = tokio::task::spawn_blocking(crate::controller::api::apply::theme_preference)
            .await
            .ok()
            .and_then(Result::ok)
            .and_then(|p| p.theme)
            .map(|t| serde_json::json!({"presetId": t.preset_id, "scheme": t.scheme}))
            .filter(theme_choice);
        let theme = stored.unwrap_or_else(default_theme);
        let site = identity(|name| std::env::var(name).ok());
        raw_text(login_shell_text(&theme, &site)?)
    })
}
fn login_shell_text(theme: &Value, site: &impl serde::Serialize) -> Result<String, OpError> {
    let text = |v: &Value| serde_json::to_string(v).map_err(|_| OpError::Failed);
    Ok(format!(
        "{{\"theme\":{{\"presetId\":{},\"scheme\":{}}},\"site\":{}}}",
        text(&theme["presetId"])?,
        text(&theme["scheme"])?,
        serde_json::to_string(site).map_err(|_| OpError::Failed)?
    ))
}

// ── settings.test_oidc_issuer ───────────────────────────────────────────────

/// `lib/http.ts` `ATTEMPT_MS`, and `PATIENT_MS` for a bare container name.
const ATTEMPT_MS: [u64; 4] = [400, 800, 1_500, 2_500];
const PATIENT_MS: [u64; 1] = [8_000];
/// The most of a discovery document read.
const DOCUMENT_LIMIT: u64 = 1024 * 1024;

/// `testOidcIssuerFn`: `{ issuer }` of at most 512 UTF-16 units (an object,
/// other members ignored), or the app's 500. Saves nothing.
pub(in crate::service::web) fn test_oidc_issuer_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let issuer = match input.as_object().and_then(|o| o.get("issuer")) {
            Some(Value::String(s)) if s.encode_utf16().count() <= 512 => s.clone(),
            _ => return Err(OpError::Invalid),
        };
        let base = issuer.trim_end_matches('/').to_owned();
        let url = format!("{base}/.well-known/openid-configuration");
        let document = tokio::task::spawn_blocking(move || get_json(&url))
            .await
            .map_err(|_| OpError::Failed)?;
        raw_j(&issuer_verdict(&base, document.as_ref()))
    })
}

/// `testIssuer`'s answer for the document `getJson` read (None: it read none).
fn issuer_verdict(base: &str, document: Option<&J>) -> J {
    let member = |k: &str| match document {
        Some(J::Obj(fields)) => {
            let key: Vec<u16> = k.encode_utf16().collect();
            fields.iter().find(|(f, _)| *f == key).map(|(_, v)| v)
        }
        _ => None,
    };
    let Some(J::Str(endpoint)) = member("authorization_endpoint") else {
        return not_ok("That address has no OIDC discovery document.");
    };
    let named = match member("issuer") {
        Some(J::Str(s)) => {
            let mut s = s.clone();
            while s.last() == Some(&u16::from(b'/')) {
                s.pop();
            }
            s == base.encode_utf16().collect::<Vec<_>>()
        }
        _ => false,
    };
    if !named {
        return not_ok("That document names a different issuer.");
    }
    jobj(vec![
        ("ok", J::Bool(true)),
        (
            "value",
            jobj(vec![("authorizationEndpoint", J::Str(endpoint.clone()))]),
        ),
    ])
}

/// `attemptsFor`: the patient ladder for a bare name other than
/// `host.containers.internal`, the escalating one for the rest.
fn attempts_for(url: &str) -> &'static [u64] {
    match host_of(url) {
        Some(h) if h != "host.containers.internal" && !h.contains('.') => &PATIENT_MS,
        _ => &ATTEMPT_MS,
    }
}
/// The host of an http(s) URL as WHATWG lowercases it; None when it is none.
fn host_of(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    let host = if host.starts_with('[') {
        host.split_inclusive(']').next()?
    } else {
        host.split(':').next()?
    };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// `getJson` (lib/http.ts `attempt`): each attempt bounded by its budget,
/// body included; a non-2xx answer (a redirect too: none is followed) is no
/// document and is not retried; a failed request or a body that is no JSON
/// is tried again with the next budget. Never throws.
fn get_json(url: &str) -> Option<J> {
    // `fetch` refuses a URL with credentials, and any scheme but these two.
    if host_of(url).is_none() || url.split(['/', '?', '#']).nth(2)?.contains('@') {
        return None;
    }
    let agent = crate::os::tls(ureq::AgentBuilder::new())
        .user_agent(crate::http::USER_AGENT)
        .redirects(0)
        .build();
    for ms in attempts_for(url) {
        let budget = Duration::from_millis(*ms);
        match agent.get(url).timeout(budget).call() {
            Ok(response) if (200..300).contains(&response.status()) => {
                let mut body = Vec::new();
                let read = std::io::Read::read_to_end(
                    &mut std::io::Read::take(response.into_reader(), DOCUMENT_LIMIT + 1),
                    &mut body,
                );
                if read.is_ok() && body.len() as u64 <= DOCUMENT_LIMIT {
                    if let Some(doc) = std::str::from_utf8(&body).ok().and_then(reports::parse) {
                        return Some(doc);
                    }
                }
            }
            Ok(_) | Err(ureq::Error::Status(..)) => return None,
            Err(ureq::Error::Transport(_)) => {}
        }
    }
    None
}

// ── modules.probe_health ────────────────────────────────────────────────────

/// `declaredId` (server/modules.ts): at most 64 characters, a letter or digit
/// then letters, digits, `_` and `-`.
fn declared_id(s: &str) -> bool {
    s.len() <= 64
        && s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

/// `fetchProbeHealth`: `{ probes: [id] }` (other members ignored), each id
/// answered up, down or never seen (null), and null for all when the reader
/// saw no probe. Keys as `Object.fromEntries` sets them: a repeated id keeps
/// its first place, and array-index ids come first.
pub(in crate::service::web) fn probe_health_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let names: Vec<String> = match input.as_object().and_then(|o| o.get("probes")) {
            Some(Value::Array(items)) => items
                .iter()
                .map(|v| match v {
                    Value::String(s) if declared_id(s) => Ok(s.clone()),
                    _ => Err(OpError::Invalid),
                })
                .collect::<Result<_, _>>()?,
            _ => return Err(OpError::Invalid),
        };
        let probes = loaded_probes().await;
        raw_j(&probe_answer(&names, &probes))
    })
}

/// `loadHealth`'s probes: every gatus probe outside `machines` the metrics
/// reader names, empty when it cannot be read (the app's failed vector).
async fn loaded_probes() -> Vec<(String, bool)> {
    let Some(socket) = std::env::var_os("DAEDALUS_METRICS_SOCKET")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    else {
        return Vec::new();
    };
    let Some(now) = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| Daily::now(d.as_secs()))
    else {
        return Vec::new();
    };
    let q = Summary::health(now);
    let Ok(body) = read_fixed(socket, q.encode(), LIMIT).await else {
        return Vec::new();
    };
    let Some(projection) = q.reply(&body) else {
        return Vec::new();
    };
    projection
        .labelled("gatus")
        .filter(|(name, _)| !name.is_empty() && *name != "?")
        .map(|(name, v)| (name.to_owned(), v == Some(1.0)))
        .collect()
}

/// The answer for these ids over these probes. `loadHealth` sorts failing
/// first, then by name, and the map keeps the last row of a name; the sort
/// leaves a repeated name's healthy row last.
fn probe_answer(names: &[String], probes: &[(String, bool)]) -> J {
    let unavailable = probes.is_empty();
    let seen = |name: &str| -> J {
        if unavailable {
            return J::Null;
        }
        let rows: Vec<bool> = probes
            .iter()
            .filter(|(n, _)| n == name)
            .map(|(_, h)| *h)
            .collect();
        match rows.as_slice() {
            [] => J::Null,
            // Sorted, a name's `false` rows come before its `true` ones.
            rows => J::Bool(rows.iter().any(|h| *h)),
        }
    };
    let mut fields: Vec<(Vec<u16>, J)> = Vec::new();
    for name in names {
        let key: Vec<u16> = name.encode_utf16().collect();
        let value = seen(name);
        match fields.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = value,
            None => fields.push((key, value)),
        }
    }
    J::Obj(fields)
}

// ── registry.images_tab, registry.packages_tab ──────────────────────────────

/// `fetchImagesTab` (`loadImages`): no input read, every reading pending.
pub(in crate::service::web) fn images_tab_entry(ctx: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        ignored(input);
        let url = base(ctx.export.as_deref(), "registry").await;
        raw_text(images_skeleton(&url))
    })
}
/// `fetchPackagesTab` (`loadPackages`): the same for Verdaccio.
pub(in crate::service::web) fn packages_tab_entry(ctx: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        ignored(input);
        let url = base(ctx.export.as_deref(), "verdaccio").await;
        raw_text(packages_skeleton(&url))
    })
}
/// `EMPTY_GAP` (lib/dashboard/github.ts).
const EMPTY_GAP: &str = r#"{"installed":null,"latest":null,"behind":[],"releases":[],"note":null}"#;
fn images_skeleton(url: &str) -> String {
    format!(
        concat!(
            r#"{{"repositories":[],"cachedRepos":[],"storageBytes":null,"metricsState":"pending","#,
            r#""byRepo":[],"pulls":[],"pushes":null,"requestsPerHour":null,"errorsPerHour":null,"#,
            r#""version":null,"gap":{},"reachable":false,"url":{}}}"#
        ),
        EMPTY_GAP,
        reports::stringify(Some(&jstr(url)))
    )
}
fn packages_skeleton(url: &str) -> String {
    format!(
        concat!(
            r#"{{"published":null,"cached":null,"versions":null,"withTarball":null,"#,
            r#""multiVersion":null,"requestsPerHour":null,"errorsPerHour":null,"#,
            r#""running":{{"version":null,"source":"unknown","revision":null}},"gap":{},"#,
            r#""metricsState":"pending","reachable":false,"url":{}}}"#
        ),
        EMPTY_GAP,
        reports::stringify(Some(&jstr(url)))
    )
}

/// `ctx.hosts.base(app)` (host/hosts.ts): `https://<its hostname>`, or the
/// bare name when the publishing export names no such web app or does not
/// decode as `publishingFacts` decodes it (then it is the app's `EMPTY`).
pub(in crate::service::web) async fn base(export: Option<&Path>, app: &str) -> String {
    let hostname = match export {
        Some(dir) => {
            super::super::feeds::snapshot(&dir.join("publishing.json"), Some(&[1.0]), |v| {
                web_app_hostnames(v?)
            })
            .await
        }
        None => None,
    }
    .and_then(|apps| apps.into_iter().find(|(name, _)| name == app))
    .map(|(_, host)| host);
    format!("https://{}", hostname.as_deref().unwrap_or(app))
}

/// One web app's hostname as `publishingFacts` gives it, or None: the
/// export missing, not decoding, or naming no such app.
pub(super) async fn web_app_hostname(export: Option<&Path>, app: &str) -> Option<String> {
    let dir = export?;
    super::super::feeds::snapshot(&dir.join("publishing.json"), Some(&[1.0]), |v| {
        web_app_hostnames(v?)
    })
    .await?
    .into_iter()
    .find(|(name, _)| name == app)
    .map(|(_, host)| host)
}

/// `publishingFacts`'s `shape` (host/contract/domains/publishing.ts), whole:
/// a member that does not decode refuses the file. The hostnames by web app.
pub(in crate::service::web) fn web_app_hostnames(v: &Value) -> Option<Vec<(String, String)>> {
    let o = v.as_object()?;
    let optional = |k: &str, check: &dyn Fn(&Value) -> bool| o.get(k).is_none_or(check);
    let strings = |v: &Value| v.as_array().is_some_and(|a| a.iter().all(Value::is_string));
    let record = |v: &Value, check: &dyn Fn(&Value) -> bool| {
        v.as_object().is_some_and(|m| m.values().all(check))
    };
    let opt_in = |w: &serde_json::Map<String, Value>, k: &str, check: &dyn Fn(&Value) -> bool| {
        w.get(k).is_none_or(check)
    };
    let nullable_str = |v: &Value| v.is_null() || v.is_string();
    let web_app = |w: &Value| {
        let Some(w) = w.as_object() else { return false };
        w.get("hostname").is_some_and(Value::is_string)
            && opt_in(w, "port", &|v| v.is_null() || v.is_number())
            && opt_in(w, "serviceName", &nullable_str)
            && opt_in(w, "serviceUrl", &nullable_str)
            && opt_in(w, "exposeRemotely", &Value::is_boolean)
            && opt_in(w, "auth", &|v| matches!(v.as_str(), Some("none" | "oidc")))
            && opt_in(w, "healthPath", &nullable_str)
            && opt_in(w, "isolated", &Value::is_boolean)
    };
    let ingress = |r: &Value| {
        let Some(r) = r.as_object() else { return false };
        r.get("name").is_some_and(Value::is_string)
            && r.get("port").is_some_and(Value::is_number)
            && r.get("proto").is_some_and(Value::is_string)
            && opt_in(r, "note", &Value::is_string)
    };
    let service = |s: &Value| {
        let Some(s) = s.as_object() else { return false };
        s.get("host").is_some_and(Value::is_string) && s.get("port").is_some_and(Value::is_number)
    };
    let web_apps = o.get("webApps")?;
    let fits = record(web_apps, &web_app)
        && optional("takenHostnames", &strings)
        && optional("reservedLabels", &|v| record(v, &Value::is_string))
        && optional("directIngress", &|v| {
            v.as_array().is_some_and(|a| a.iter().all(ingress))
        })
        && optional("services", &|v| record(v, &service))
        && super::shell::vpn_rows(o.get("vpnEgress")).is_some();
    fits.then(|| {
        web_apps
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(name, w)| Some((name.clone(), w["hostname"].as_str()?.to_owned())))
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::super::super::operations::Reply;
    use super::*;
    use serde_json::json;

    fn text(r: Reply) -> String {
        r.unwrap().get().to_owned()
    }
    fn ctx(export: Option<PathBuf>) -> Context {
        Context {
            export,
            zoneinfo: "/etc/zoneinfo".into(),
            labels: None,
            feeds: None,
            bridge_status: None,
            matrix_status: None,
        }
    }

    #[tokio::test]
    async fn an_old_tab_is_refused_its_restart() {
        // server/t3code.ts restartT3CodeFn, whatever it is sent.
        for input in [Value::Null, json!({"binding": "x"})] {
            assert_eq!(
                text(restart_t3_code_entry(&ctx(None), input).await),
                r#"{"outcome":"refused","detail":"Reload the page and preview the restart again."}"#
            );
        }
    }

    #[test]
    fn the_login_shell_is_the_theme_then_the_site() {
        let site = identity(|n| match n {
            "DAEDALUS_DEPLOY_BASE_DOMAIN" => Some("example.org".into()),
            "DAEDALUS_DEPLOY_GITHUB_OWNER" => Some("someone".into()),
            _ => None,
        });
        // DEFAULT_THEME, then readSite()'s Site in its declared order.
        assert_eq!(
            login_shell_text(&default_theme(), &site).unwrap(),
            concat!(
                r#"{"theme":{"presetId":"terracotta","scheme":"dark"},"#,
                r#""site":{"baseDomain":"example.org","owner":"someone","#,
                r#""registryHost":"registry.example.org","grafanaUrl":"https://grafana.example.org"}}"#
            )
        );
        // A stored theme comes back from the controller as `{ presetId, scheme }`.
        assert!(
            login_shell_text(&json!({"presetId": "slate", "scheme": "light"}), &site)
                .unwrap()
                .starts_with(r#"{"theme":{"presetId":"slate","scheme":"light"},"site":"#)
        );
    }

    #[test]
    fn an_issuer_answers_as_test_issuer_does() {
        let doc = |s: &str| reports::parse(s).unwrap();
        let s = |j: J| reports::stringify(Some(&j));
        let none = r#"{"ok":false,"reason":"That address has no OIDC discovery document."}"#;
        let other = r#"{"ok":false,"reason":"That document names a different issuer."}"#;
        assert_eq!(s(issuer_verdict("https://id.example.org", None)), none);
        for d in [
            "null",
            "[]",
            r#""x""#,
            r#"{"issuer":"https://id.example.org"}"#,
            r#"{"authorization_endpoint":1}"#,
        ] {
            assert_eq!(
                s(issuer_verdict("https://id.example.org", Some(&doc(d)))),
                none,
                "{d}"
            );
        }
        for d in [
            r#"{"authorization_endpoint":"https://id.example.org/authorize"}"#,
            r#"{"authorization_endpoint":"a","issuer":"https://other.example.org"}"#,
            r#"{"authorization_endpoint":"a","issuer":null}"#,
        ] {
            assert_eq!(
                s(issuer_verdict("https://id.example.org", Some(&doc(d)))),
                other,
                "{d}"
            );
        }
        // Trailing slashes are dropped on both sides before they are compared.
        assert_eq!(
            s(issuer_verdict(
                "https://id.example.org",
                Some(&doc(
                    r#"{"issuer":"https://id.example.org//","authorization_endpoint":"https://id.example.org/authorize"}"#
                ))
            )),
            r#"{"ok":true,"value":{"authorizationEndpoint":"https://id.example.org/authorize"}}"#
        );
    }

    #[test]
    fn a_bare_name_gets_the_patient_ladder() {
        assert_eq!(attempts_for("http://pocket-id:1411/x"), &PATIENT_MS);
        assert_eq!(attempts_for("https://id.example.org/x"), &ATTEMPT_MS);
        assert_eq!(
            attempts_for("http://host.containers.internal:1/x"),
            &ATTEMPT_MS
        );
        assert_eq!(attempts_for("not a url"), &ATTEMPT_MS);
        assert_eq!(
            host_of("https://u:p@ID.Example.org:443/a"),
            Some("id.example.org".into())
        );
        assert_eq!(get_json("ftp://example.org/x"), None);
        assert_eq!(get_json("https://user@example.org/x"), None);
    }

    #[tokio::test]
    async fn an_issuer_that_is_no_text_is_the_apps_500() {
        for input in [
            Value::Null,
            json!({}),
            json!({"issuer": 1}),
            json!({"issuer": "x".repeat(513)}),
        ] {
            assert_eq!(
                test_oidc_issuer_entry(&ctx(None), input).await.unwrap_err(),
                OpError::Invalid
            );
        }
    }

    #[test]
    fn probes_answer_in_the_order_object_from_entries_keeps() {
        let names: Vec<String> = ["web", "2", "db", "web", "gone", "1"]
            .map(String::from)
            .to_vec();
        let probes = vec![
            ("db".to_owned(), false),
            ("web".to_owned(), true),
            ("1".to_owned(), true),
            ("2".to_owned(), false),
        ];
        assert_eq!(
            reports::stringify(Some(&probe_answer(&names, &probes))),
            r#"{"1":true,"2":false,"web":true,"db":false,"gone":null}"#
        );
        // No probe seen: the reader failed, and every answer is null.
        assert_eq!(
            reports::stringify(Some(&probe_answer(&names[..2], &[]))),
            r#"{"2":null,"web":null}"#
        );
        // A name seen down and up keeps the row the sort puts last: up.
        let twice = vec![("web".to_owned(), true), ("web".to_owned(), false)];
        assert_eq!(
            reports::stringify(Some(&probe_answer(&names[..1], &twice))),
            r#"{"web":true}"#
        );
    }

    #[tokio::test]
    async fn a_probe_list_is_checked_as_declared_ids() {
        for input in [
            Value::Null,
            json!({"probes": "web"}),
            json!({"probes": ["-web"]}),
            json!({"probes": ["a b"]}),
            json!({"probes": ["x".repeat(65)]}),
            json!({"probes": [1]}),
        ] {
            assert_eq!(
                probe_health_entry(&ctx(None), input).await.unwrap_err(),
                OpError::Invalid
            );
        }
    }

    #[tokio::test]
    async fn the_registry_tabs_are_the_apps_skeletons() {
        let dir = std::env::temp_dir().join(format!("g-doors-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // No export: the bare names.
        assert_eq!(
            text(images_tab_entry(&ctx(None), Value::Null).await),
            concat!(
                r#"{"repositories":[],"cachedRepos":[],"storageBytes":null,"metricsState":"pending","#,
                r#""byRepo":[],"pulls":[],"pushes":null,"requestsPerHour":null,"errorsPerHour":null,"#,
                r#""version":null,"gap":{"installed":null,"latest":null,"behind":[],"releases":[],"note":null},"#,
                r#""reachable":false,"url":"https://registry"}"#
            )
        );
        let publishing = |data: Value| {
            std::fs::write(
                dir.join("publishing.json"),
                serde_json::to_vec(&json!({"daedalusExport": 1, "schemaVersion": 1, "data": data}))
                    .unwrap(),
            )
            .unwrap();
        };
        publishing(json!({
            "webApps": {
                "registry": {"hostname": "registry.example.org", "port": 5000},
                "verdaccio": {"hostname": "verdaccio.example.org", "auth": "oidc"}
            },
            "takenHostnames": ["registry.example.org"],
        }));
        assert_eq!(
            text(packages_tab_entry(&ctx(Some(dir.clone())), json!({"ignored": true})).await),
            concat!(
                r#"{"published":null,"cached":null,"versions":null,"withTarball":null,"#,
                r#""multiVersion":null,"requestsPerHour":null,"errorsPerHour":null,"#,
                r#""running":{"version":null,"source":"unknown","revision":null},"#,
                r#""gap":{"installed":null,"latest":null,"behind":[],"releases":[],"note":null},"#,
                r#""metricsState":"pending","reachable":false,"url":"https://verdaccio.example.org"}"#
            )
        );
        assert!(
            text(images_tab_entry(&ctx(Some(dir.clone())), Value::Null).await)
                .ends_with(r#""url":"https://registry.example.org"}"#)
        );
        // One member that does not decode: publishingFacts' EMPTY.
        publishing(json!({
            "webApps": {"registry": {"hostname": "registry.example.org", "auth": "basic"}}
        }));
        assert!(
            text(images_tab_entry(&ctx(Some(dir.clone())), Value::Null).await)
                .ends_with(r#""url":"https://registry"}"#)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
