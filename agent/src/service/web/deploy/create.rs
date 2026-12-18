//! The create form's reads (lib/apps/create.ts): `registry.new_app_options`
//! and `registry.app_preflight`.
//!
//! The repositories the picker lists and how a repo would be built are
//! GitHub's, as the App installation; the image's presence is the box's
//! registry's. The picker reads GitHub through the deploy reader (reader.rs);
//! without it the picker lists nothing with GitHub's failure as its reason.
//! The preflight asks the registry and GitHub through it too; without it
//! ([`Unsourced`]) the repo build reads `unknown` and a box-registry image
//! reads `missing`.
use daedalus_deploy::apps::Site;
use daedalus_deploy::create::{self, PreflightHost, RepoFile};
use daedalus_deploy::offbox::{locale_compare, OffboxHost};
use daedalus_deploy::ojson::OJson;
use daedalus_deploy::sweep::describe_gh_failure;
use serde_json::Value;

use super::super::operations::{Context, OpError};
use super::files;
use super::reads::{manifest, Unsourced};
use super::{field, from_copy, site, Boxed};

/// `listInstallationRepos`'s paging (core/github-app.ts).
const PER_PAGE: usize = 100;
const MAX_PAGES: usize = 10;

/// `text`: a non-empty string, else null.
fn text(v: Option<&Value>) -> OJson {
    match v.and_then(Value::as_str) {
        Some(s) if !s.is_empty() => OJson::str(s),
        _ => OJson::Null,
    }
}

/// `listRepos` (host/github-repos.ts): the picker's rows, newest push
/// first; on a refusal no rows and the reason, never half a list.
fn picker_repos(host: &mut dyn OffboxHost) -> OJson {
    let mut rows: Vec<(String, Option<String>, OJson)> = Vec::new();
    let mut total = 0.0_f64;
    for page in 1..=MAX_PAGES {
        let r = host.gh(
            &format!("/installation/repositories?per_page={PER_PAGE}&page={page}"),
            None,
        );
        let body = r.body.as_ref().filter(|_| r.status == 200);
        let Some(body) = body else {
            return OJson::obj(vec![
                ("repos", OJson::Array(Vec::new())),
                ("error", OJson::str(describe_gh_failure(&r))),
            ]);
        };
        let list = body
            .get("repositories")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if let Some(t) = body.get("total_count").and_then(Value::as_f64) {
            total = t;
        }
        for raw in &list {
            // `readRepo`: a row without these is not a repository.
            let Some(o) = raw.as_object() else { continue };
            let s = |k: &str| o.get(k).and_then(Value::as_str);
            let (Some(name), Some(html)) = (s("name"), s("html_url")) else {
                continue;
            };
            if !o.get("id").is_some_and(Value::is_number)
                || s("full_name").is_none()
                || s("default_branch").is_none()
            {
                continue;
            }
            let pushed = s("pushed_at").map(str::to_owned);
            let row = OJson::obj(vec![
                ("name", OJson::str(name)),
                ("description", text(o.get("description"))),
                (
                    "private",
                    OJson::Bool(o.get("private") == Some(&Value::Bool(true))),
                ),
                (
                    "archived",
                    OJson::Bool(o.get("archived") == Some(&Value::Bool(true))),
                ),
                ("language", text(o.get("language"))),
                (
                    "pushedAt",
                    pushed.as_deref().map_or(OJson::Null, OJson::str),
                ),
                ("htmlUrl", OJson::str(html)),
            ]);
            rows.push((name.to_owned(), pushed, row));
        }
        if list.len() < PER_PAGE || rows.len() as f64 >= total {
            break;
        }
    }
    // By name (`listInstallationRepos`), then newest push first (`byPushed`);
    // both sorts are stable, as JavaScript's are.
    rows.sort_by(|a, b| locale_compare(&a.0, &b.0));
    rows.sort_by(|a, b| {
        locale_compare(
            b.1.as_deref().unwrap_or_default(),
            a.1.as_deref().unwrap_or_default(),
        )
    });
    OJson::obj(vec![
        ("error", OJson::Null),
        (
            "repos",
            OJson::Array(rows.into_iter().map(|(_, _, r)| r).collect()),
        ),
    ])
}

/// `registry.new_app_options` (`loadNewAppOptions`): input ignored.
pub(in super::super) fn new_app_options_entry(_: &Context, _input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let (manifest, repos) = tokio::task::spawn_blocking(|| {
            let manifest = manifest()?;
            Ok::<_, OpError>((manifest, picker_repos(&mut super::reader::Reader::new())))
        })
        .await
        .map_err(|_| OpError::Failed)??;
        let (_, reserved) = files::publishing();
        let manifest_names: Vec<String> = manifest.into_iter().map(|m| m.name).collect();
        from_copy(move |copy| {
            let names: Vec<String> = copy.apps.iter().map(|a| a.name.clone()).collect();
            Ok(create::new_app_options(
                &names,
                &manifest_names,
                reserved,
                &repos,
            ))
        })
        .await
    })
}

/// Zot and GitHub through the deploy reader; unsourced without it.
struct Preflight(Site);

impl PreflightHost for Preflight {
    fn site(&mut self) -> Site {
        self.0.clone()
    }
    fn image_digest(&mut self, repo: &str, reference: &str) -> Option<String> {
        if !super::reader::configured() {
            Unsourced::note("registry-image");
            return None;
        }
        super::reader::image_info(repo, reference).digest
    }
    fn repo_file(&mut self, full_name: &str, path: &str) -> RepoFile {
        if !super::reader::configured() {
            Unsourced::note("github-contents");
            return RepoFile::Unknown;
        }
        super::reader::repo_file(full_name, path)
    }
}

/// `registry.app_preflight` (`appPreflight`): `{ name: str, image?:
/// str | null }`, each checked for its type only.
pub(in super::super) fn app_preflight_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        if !input.is_object() {
            return Err(OpError::Invalid);
        }
        let Value::String(name) = field(&input, "name") else {
            return Err(OpError::Invalid);
        };
        let image = match input.get("image") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => return Err(OpError::Invalid),
        };
        let name = name.clone();
        let value = create::preflight(&mut Preflight(site()), &name, image.as_deref());
        super::raw(&value)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_deploy::sweep::GhAnswer;
    use serde_json::json;

    struct Pages(Vec<GhAnswer>);

    impl OffboxHost for Pages {
        fn now(&mut self) -> i64 {
            0
        }
        fn owner_installation(&mut self) -> daedalus_deploy::github_app::Snapshot {
            unreachable!()
        }
        fn other_installations(&mut self) -> Vec<daedalus_deploy::github_app::Installation> {
            Vec::new()
        }
        fn gh(&mut self, _: &str, _: Option<i64>) -> GhAnswer {
            self.0.remove(0)
        }
        fn app_names(&mut self) -> Option<Vec<String>> {
            None
        }
        fn vercel_configured(&mut self) -> bool {
            false
        }
        fn vercel(&mut self, _: &str) -> daedalus_deploy::offbox::Got {
            unreachable!()
        }
    }

    fn page(body: Value) -> GhAnswer {
        GhAnswer {
            status: 200,
            body: Some(body),
            error: None,
            retry_after_ms: None,
        }
    }

    #[test]
    fn the_picker_lists_newest_push_first_in_nodes_keys() {
        let repo = |name: &str, pushed: Value| {
            json!({"id": 1, "name": name, "full_name": format!("o/{name}"), "default_branch": "main",
                   "html_url": format!("https://github.com/o/{name}"), "pushed_at": pushed,
                   "description": "", "language": "Rust", "private": true})
        };
        let list = picker_repos(&mut Pages(vec![page(json!({
            "total_count": 4,
            "repositories": [repo("b", json!("2026-01-01T00:00:00Z")), repo("a", json!(null)),
                             repo("c", json!("2026-02-01T00:00:00Z")), {"name": "broken"}],
        }))]));
        assert_eq!(
            list.compact(),
            r#"{"error":null,"repos":[{"name":"c","description":null,"private":true,"archived":false,"language":"Rust","pushedAt":"2026-02-01T00:00:00Z","htmlUrl":"https://github.com/o/c"},{"name":"b","description":null,"private":true,"archived":false,"language":"Rust","pushedAt":"2026-01-01T00:00:00Z","htmlUrl":"https://github.com/o/b"},{"name":"a","description":null,"private":true,"archived":false,"language":"Rust","pushedAt":null,"htmlUrl":"https://github.com/o/a"}]}"#
        );
    }

    #[test]
    fn a_refusal_lists_nothing_and_says_why() {
        let list = picker_repos(&mut Unsourced);
        assert!(list.compact().starts_with(r#"{"repos":[],"error":""#));
    }

    #[tokio::test]
    async fn the_preflight_checks_types_only() {
        let ctx = Context::configured();
        for input in [
            json!(null),
            json!({}),
            json!({"name": 3}),
            json!({"name": "a", "image": 3}),
        ] {
            assert!(matches!(
                app_preflight_entry(&ctx, input).await,
                Err(OpError::Invalid)
            ));
        }
        // A name the form has not finished is still asked about.
        let reply = app_preflight_entry(&ctx, json!({"name": "My.Repo", "image": null}))
            .await
            .unwrap();
        assert!(reply.get().starts_with(r#"{"effectiveImage":""#));
    }
}
