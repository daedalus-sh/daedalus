//! The reads that are GitHub's beside the copy: `builds.build_commit`
//! (server/builds.ts `fetchBuildCommit`) and `settings.github_app_status`
//! (core/settings/github-app.ts `githubAppStatus`).
//!
//! GitHub as the App installation has no controller reader yet
//! ([`Unsourced`]): a commit is then null, and the status reads the
//! installation as absent (an App made but not installed reads `created`),
//! where Node's sources answered.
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
use serde_json::Value;

use super::super::operations::{Context, OpError};
use super::files;
use super::reads::{ordered, Unsourced};
use super::{field, from_copy, site, Boxed};

// ── builds.build_commit ───────────────────────────────────────────────────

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
        from_copy(move |copy| {
            if copy.app(&app).and_then(|a| a.github_repo_id).is_none() {
                return Ok(OJson::Null);
            }
            // `repoById` and `/commits/<sha>`: GitHub's.
            Unsourced::note("github");
            Ok(OJson::Null)
        })
        .await
    })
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
        Ok(Unsourced.owner_installation())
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
