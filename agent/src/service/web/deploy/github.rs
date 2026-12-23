//! The reads that are GitHub's beside the copy: `builds.build_commit`
//! (server/builds.ts `fetchBuildCommit`) and `settings.github_app_status`
//! (core/settings/github-app.ts `githubAppStatus`).
//!
//! GitHub as the App comes through the deploy reader (reader.rs), with a
//! grant of its own. Without the reader a commit is null and the status
//! reads the installation as absent (an App made but not installed reads
//! `created`), as Node reads them with no installation file.
//!
//! The committed site is read for its `identity` and `github` sections only;
//! Node decodes the whole document and reads a document it refuses as no
//! site at all. A document only Rust accepts is one Node could not have
//! written.
use std::path::PathBuf;

use daedalus_deploy::github_app::{
    self, Conversion, Credentials, Done, GithubAppHost, JsonReply, Key, SiteGithub, SiteGithubApp,
    Snapshot, Threw, TrustedAccount,
};
use daedalus_deploy::offbox::OffboxHost;
use daedalus_deploy::ojson::OJson;
use serde::Serialize;
use serde_json::Value;

use super::super::operations::{output, Context, OpError};
use super::files;
use super::reads::ordered;
use super::{field, from_copy, raw, site, Boxed};

// ── builds.build_commit ───────────────────────────────────────────────────

/// What a build was made of: its commit's words, and the files it changed.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BuildCommit {
    pub message: String,
    pub author: Option<String>,
    pub authored_at: Option<String>,
    pub html_url: Option<String>,
    /// Lines, over every file; null where GitHub did not count them.
    pub added: Option<u64>,
    pub removed: Option<u64>,
    pub files: Vec<ChangedFile>,
    /// GitHub names the first 300 files of a commit and no more.
    pub more_files: bool,
}
#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChangedFile {
    pub path: String,
    /// Its path before, when it was moved.
    pub was: Option<String>,
    pub change: Change,
    pub added: u64,
    pub removed: u64,
}
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Change {
    Added,
    Changed,
    Moved,
    Removed,
}
const FILES: usize = 300;

/// GitHub's commit, without its patches.
fn read_commit(b: &Value) -> BuildCommit {
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    let files: Vec<ChangedFile> = b["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| {
            Some(ChangedFile {
                path: text(&f["filename"])?,
                was: text(&f["previous_filename"]),
                change: match f["status"].as_str() {
                    Some("added" | "copied") => Change::Added,
                    Some("removed") => Change::Removed,
                    Some("renamed") => Change::Moved,
                    _ => Change::Changed,
                },
                added: f["additions"].as_u64().unwrap_or(0),
                removed: f["deletions"].as_u64().unwrap_or(0),
            })
        })
        .collect();
    BuildCommit {
        message: text(&b["commit"]["message"]).unwrap_or_default(),
        author: text(&b["author"]["login"]).or_else(|| text(&b["commit"]["author"]["name"])),
        authored_at: text(&b["commit"]["author"]["date"]),
        html_url: text(&b["html_url"]),
        added: b["stats"]["additions"].as_u64(),
        removed: b["stats"]["deletions"].as_u64(),
        more_files: files.len() >= FILES,
        files,
    }
}

/// `{ app: appNameField, sha: BUILD_SHA_RE }`; null for an app the registry
/// does not know, one with no pinned repository, or a commit GitHub does not
/// answer for.
pub(in super::super) fn build_commit_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let app = match field(&input, "app") {
            Value::String(s) if daedalus_deploy::builds::is_app_name(s) => s.clone(),
            _ => return Err(OpError::Invalid),
        };
        match field(&input, "sha") {
            Value::String(s) if daedalus_deploy::builds::is_sha(s) => {}
            _ => return Err(OpError::Invalid),
        }
        let key = format!(
            "{app}@{}",
            field(&input, "sha").as_str().unwrap_or_default()
        );
        if let Some(hit) = commits().get(&key) {
            return output(hit);
        }
        let repo = from_copy(move |copy| {
            Ok(copy
                .app(&app)
                .and_then(|a| a.github_repo_id)
                .map_or(OJson::Null, OJson::int))
        })
        .await?;
        let Some(id) = serde_json::from_str::<Value>(repo.get())
            .ok()
            .and_then(|v| v.as_i64())
        else {
            return raw(&OJson::Null);
        };
        let sha = field(&input, "sha").as_str().unwrap_or_default().to_owned();
        let found = tokio::task::spawn_blocking(move || commit(id, &sha))
            .await
            .map_err(|_| OpError::Failed)?;
        if let Some(c) = &found {
            commits().put(key, c.clone());
        }
        output(&found)
    })
}

/// `repoById` then `/repos/<full>/commits/<sha>`, both as the App, through
/// the deploy reader. None where Node answers null.
fn commit(id: i64, sha: &str) -> Option<BuildCommit> {
    let mut host = super::reader::Reader::new();
    let r = host.gh(&format!("/repositories/{id}"), None);
    let body = r.body.filter(|_| r.status == 200)?;
    let full = body["full_name"].as_str()?;
    let (owner, name) = full.split_once('/')?;
    if body["id"].as_i64() != Some(id) || owner.is_empty() || name.is_empty() {
        return None;
    }
    let c = host.gh(&format!("/repos/{full}/commits/{sha}"), None);
    let body = c.body.filter(|_| c.status == 200)?;
    Some(read_commit(&body))
}

/// Node's `COMMITS`: at most 200, the oldest dropped first.
#[derive(Default)]
struct Commits(std::collections::VecDeque<(String, BuildCommit)>);

impl Commits {
    fn get(&self, key: &str) -> Option<&BuildCommit> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    fn put(&mut self, key: String, value: BuildCommit) {
        if self.get(&key).is_some() {
            return;
        }
        if self.0.len() >= 200 {
            self.0.pop_front();
        }
        self.0.push_back((key, value));
    }
}

fn commits() -> std::sync::MutexGuard<'static, Commits> {
    static C: std::sync::LazyLock<std::sync::Mutex<Commits>> =
        std::sync::LazyLock::new(Default::default);
    C.lock().unwrap_or_else(|p| p.into_inner())
}

// ── settings.github_app_status ────────────────────────────────────────────

fn site_file() -> Option<PathBuf> {
    files::path("DAEDALUS_CONTROLLER_SITE").map(|d| d.join("site.json"))
}

/// `readCommittedSite`, the sections the status reads. None when the file is
/// missing or does not decode.
pub(super) fn committed_site() -> Option<SiteGithub> {
    let doc: Value = serde_json::from_str(&files::text(&site_file()?)?).ok()?;
    let identity = doc.get("identity")?.as_object()?;
    let base_domain = identity.get("baseDomain")?.as_str()?.to_owned();
    let control_plane = match identity.get("controlPlane") {
        None => String::new(),
        Some(v) => v.as_str()?.to_owned(),
    };
    let (app, trusted_accounts) = match doc.get("github") {
        None => (None, Vec::new()),
        Some(g) => {
            let g = g.as_object()?;
            let app = match g.get("app") {
                None | Some(Value::Null) => None,
                Some(a) => Some(serde_json::from_value::<SiteGithubApp>(a.clone()).ok()?),
            };
            let trusted = match g.get("trustedAccounts") {
                None => Vec::new(),
                Some(t) => serde_json::from_value::<Vec<TrustedAccount>>(t.clone()).ok()?,
            };
            (app, trusted)
        }
    };
    Some(SiteGithub {
        app,
        trusted_accounts,
        base_domain,
        control_plane,
    })
}

/// What `status` reads: the committed site, the pending Apply from the
/// copy's settings, the installation (unsourced). The writes plan through it
/// too (deploy/writes.rs): a settings write, a delete and a log line are
/// recorded by name; sealing, a secret Apply, GitHub and the finish lock are
/// not sourced here, so a plan that reaches one fails as Node's throw would.
pub(super) struct Status {
    pub(super) site: Option<SiteGithub>,
    pub(super) pending: Option<Value>,
    pub(super) effects: Vec<&'static str>,
}

impl GithubAppHost for Status {
    fn now(&mut self) -> i64 {
        chrono::Utc::now().timestamp_millis()
    }
    fn random_state(&mut self) -> String {
        String::new()
    }
    fn site_owner(&mut self) -> String {
        site().owner
    }
    fn site_base_domain(&mut self) -> String {
        site().base_domain
    }
    fn read(&mut self, key: Key) -> Done<Option<Value>> {
        Ok(match key {
            Key::PendingApply => self.pending.clone(),
            Key::Creation => None,
        })
    }
    fn write(&mut self, _: Key, _: Value) -> Done<()> {
        self.effects.push("settings: write a GitHub App record");
        Ok(())
    }
    fn delete(&mut self, _: Key) -> Done<()> {
        self.effects.push("settings: delete a GitHub App record");
        Ok(())
    }
    fn committed_site(&mut self) -> Done<Option<SiteGithub>> {
        Ok(self.site.clone())
    }
    fn control_plane_hostname(&mut self) -> Done<Option<String>> {
        Err(Threw)
    }
    fn secret_apply_blocker(&mut self) -> Done<Option<String>> {
        Err(Threw)
    }
    fn owner(&mut self, _: &str) -> Done<JsonReply> {
        Err(Threw)
    }
    fn convert(&mut self, _: &str) -> Conversion {
        unreachable!("the status converts nothing")
    }
    fn seal(&mut self, _: &Credentials) -> Done<Result<String, String>> {
        Err(Threw)
    }
    fn secret_apply(
        &mut self,
        _: &str,
        _: &str,
        _: Option<&SiteGithub>,
    ) -> Result<Result<String, String>, Threw> {
        Err(Threw)
    }
    fn installation(&mut self) -> Done<Snapshot> {
        Ok(super::reader::Reader::new().owner_installation())
    }
    fn log(&mut self, _: &str) {
        self.effects.push("journal: the GitHub App line");
    }
    fn take_finish(&mut self, _: &str, _: i64) -> Done<Option<i64>> {
        Err(Threw)
    }
    fn holds_finish(&mut self, _: &str) -> Done<bool> {
        Err(Threw)
    }
    fn release_finish(&mut self, _: &str) -> Done<()> {
        Err(Threw)
    }
    fn sleep(&mut self, _: i64) {}
}

/// `settings.github_app_status`: input ignored.
pub(in super::super) fn github_app_status_entry(_: &Context, _input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let site = tokio::task::spawn_blocking(committed_site)
            .await
            .map_err(|_| OpError::Failed)?;
        from_copy(move |copy| {
            let pending = copy.settings.get("github.app.pendingApply").cloned();
            let status = github_app::status(&mut Status {
                site,
                pending,
                effects: Vec::new(),
            })
            .map_err(|Threw| OpError::Failed)?;
            Ok(ordered(&status))
        })
        .await
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn a_commit_needs_an_app_name_and_a_full_sha() {
        let ctx = Context::configured();
        let sha = "0123456789abcdef0123456789abcdef01234567";
        for input in [
            json!(null),
            json!({"app": "iris"}),
            json!({"app": "Bad Name", "sha": sha}),
            json!({"app": "iris", "sha": "0123456"}),
            json!({"app": "iris", "sha": sha.to_uppercase()}),
        ] {
            assert!(matches!(
                build_commit_entry(&ctx, input).await,
                Err(OpError::Invalid)
            ));
        }
    }

    #[test]
    fn a_commit_says_what_it_changed_and_carries_no_patch() {
        let c = read_commit(&json!({
            "html_url": "https://github.com/octo/notes/commit/x",
            "commit": {"message": "Fix the list\n\nIt was empty.",
                "author": {"name": "Al", "date": "2026-12-01T00:00:00Z"}},
            "author": null,
            "stats": {"additions": 12, "deletions": 3, "total": 15},
            "files": [
                {"filename": "src/list.ts", "status": "modified", "additions": 2, "deletions": 3, "patch": "@@ private"},
                {"filename": "src/new.ts", "status": "added", "additions": 10, "deletions": 0},
                {"filename": "b.ts", "previous_filename": "a.ts", "status": "renamed", "additions": 0, "deletions": 0},
            ],
        }));
        assert_eq!(c.message, "Fix the list\n\nIt was empty.");
        assert_eq!(c.author.as_deref(), Some("Al"));
        assert_eq!(
            (c.added, c.removed, c.more_files),
            (Some(12), Some(3), false)
        );
        let files: Vec<_> = c
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.change, f.added, f.removed))
            .collect();
        assert_eq!(
            files,
            [
                ("src/list.ts", Change::Changed, 2, 3),
                ("src/new.ts", Change::Added, 10, 0),
                ("b.ts", Change::Moved, 0, 0),
            ]
        );
        assert_eq!(c.files[2].was.as_deref(), Some("a.ts"));
        assert!(!serde_json::to_string(&c).unwrap().contains("private"));
        // An answer without files or a login still has its words.
        let c = read_commit(&json!({"commit": {"message": ""}, "author": {"login": "al"}}));
        assert_eq!((c.message.as_str(), c.author.as_deref()), ("", Some("al")));
        assert_eq!((c.added, c.files.len(), c.html_url), (None, 0, None));
    }

    #[test]
    fn with_no_installation_a_made_app_reads_created() {
        let app = json!({"id": 1, "slug": "daedalus-box", "clientId": "c", "htmlUrl": "h", "owner": "o", "ownerId": 7});
        let site = SiteGithub {
            app: Some(serde_json::from_value(app).unwrap()),
            trusted_accounts: Vec::new(),
            base_domain: "example.org".into(),
            control_plane: String::new(),
        };
        let status = github_app::status(&mut Status {
            site: Some(site),
            pending: None,
            effects: Vec::new(),
        })
        .unwrap();
        let out = ordered(&status).compact();
        assert!(out.starts_with(r#"{"state":"created","#), "{out}");
        assert!(out.contains(r#""defaultName":"daedalus-example""#), "{out}");
        assert!(!out.contains(r#""installation":"#), "{out}");
    }
}
