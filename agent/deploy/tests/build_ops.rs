//! Set build settings and Retry report, around their host effects: the
//! refusals and log lines in Node's words (server/builds.ts
//! `setBuildSettingsFn`, `retryReportFn`).

use daedalus_deploy::actions::{self, BuildSettingsHost, ReportFailure, RetryReportHost};
use daedalus_deploy::queue::{queued_row, BuildRow, EnqueueRequest};
use daedalus_deploy::registry::{BuildSettingsPatch, Ordered};
use serde_json::json;

#[derive(Default)]
struct H {
    apps: Vec<(&'static str, bool, &'static str)>,
    updated: Vec<(String, BuildSettingsPatch)>,
    log: Vec<String>,
    builds: Vec<BuildRow>,
    retried: Vec<String>,
    failure: Option<ReportFailure>,
}

impl BuildSettingsHost for H {
    fn app(&mut self, name: &str) -> Option<(bool, String)> {
        self.apps
            .iter()
            .find(|a| a.0 == name)
            .map(|a| (a.1, a.2.to_owned()))
    }
    fn update(&mut self, app: &str, patch: &BuildSettingsPatch) {
        self.updated.push((app.to_owned(), patch.clone()));
    }
    fn log(&mut self, line: &str) {
        self.log.push(line.to_owned());
    }
}

impl RetryReportHost for H {
    fn build(&mut self, id: &str) -> Option<BuildRow> {
        self.builds.iter().find(|b| b.id == id).cloned()
    }
    fn retry_report(&mut self, id: &str) {
        self.retried.push(id.to_owned());
    }
    fn report_failure(&mut self, _id: &str) -> Option<ReportFailure> {
        self.failure.clone()
    }
    fn log(&mut self, line: &str) {
        self.log.push(line.to_owned());
    }
}

#[test]
fn build_settings_refuse_what_has_no_builds_and_log_the_keys_in_order() {
    let mut h = H {
        apps: vec![
            ("iris", false, "registry"),
            ("daedalus", true, "local"),
            ("dev", false, "local"),
        ],
        ..H::default()
    };
    let input: Ordered =
        serde_json::from_str(r#"{"buildPublish": "candidate", "app": "iris", "buildOnBox": true}"#)
            .unwrap();
    assert_eq!(
        actions::set_build_settings(&mut h, "alice", &input),
        Ok(Ok(()))
    );
    assert_eq!(
        h.log,
        ["[builds] alice set buildPublish, buildOnBox on iris"]
    );
    assert_eq!(h.updated.len(), 1);
    for (app, words) in [
        ("nope", "No app named nope."),
        (
            "daedalus",
            "daedalus runs its working tree; it has no builds to set.",
        ),
        ("dev", "dev runs its working tree; it has no builds to set."),
    ] {
        let input: Ordered =
            serde_json::from_value(json!({ "app": app, "buildOnBox": false })).unwrap();
        assert_eq!(
            actions::set_build_settings(&mut h, "alice", &input),
            Ok(Err(words.to_owned()))
        );
    }
    assert_eq!(h.updated.len(), 1);
    assert_eq!(
        actions::set_build_settings(
            &mut h,
            "alice",
            &serde_json::from_value(json!({ "app": "iris" })).unwrap()
        ),
        Err("nothing to change".into())
    );
}

fn row(id: &str, app: &str, reported: bool) -> BuildRow {
    let req: EnqueueRequest = serde_json::from_value(json!({
        "id": id, "appId": format!("id-{app}"), "app": app, "lane": "main", "prNumber": null,
        "sha": "0123456789abcdef0123456789abcdef01234567", "strategy": "auto", "publish": "live",
        "requestedBy": "webhook", "actor": null, "deliveryId": null, "at": 0
    }))
    .unwrap();
    BuildRow {
        reported,
        ..queued_row(&req)
    }
}

#[test]
fn retry_report_reports_again_and_says_why_github_refused() {
    let mut h = H {
        builds: vec![row("b1", "iris", false), row("b2", "iris", true)],
        ..H::default()
    };
    assert_eq!(
        actions::retry_report(&mut h, "alice", "hermes", "b1"),
        Err("No such build.".into())
    );
    assert_eq!(
        actions::retry_report(&mut h, "alice", "iris", "b9"),
        Err("No such build.".into())
    );
    assert_eq!(actions::retry_report(&mut h, "alice", "iris", "b2"), Ok(()));
    assert!(h.retried.is_empty());
    assert_eq!(actions::retry_report(&mut h, "alice", "iris", "b1"), Ok(()));
    assert_eq!(h.retried, ["b1"]);
    assert_eq!(
        h.log,
        ["[builds] alice retried the GitHub report of iris@0123456 (b1)"]
    );
    h.failure = Some(ReportFailure {
        kind: "http".into(),
        status: Some(422),
    });
    assert_eq!(
        actions::retry_report(&mut h, "alice", "iris", "b1"),
        Err("GitHub refused it again: http (HTTP 422).".into())
    );
    h.failure = Some(ReportFailure {
        kind: "no-token".into(),
        status: None,
    });
    assert_eq!(
        actions::retry_report(&mut h, "alice", "iris", "b1"),
        Err("GitHub refused it again: no-token.".into())
    );
}
