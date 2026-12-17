//! The copy read as the crate's records (projection.rs): `to_jsonb` images
//! as PostgreSQL writes them become what lib/repo reads.

use daedalus_deploy::projection::{history, registry};
use serde_json::json;

const APP: &str = "6f0d1c1e-0000-4000-8000-000000000001";

fn app(name: &str, id: &str) -> String {
    json!({
        "id": id, "name": name, "stage": "lab", "awaiting_image": false,
        "managed_in_nix": false, "source_mode": "registry", "image": null,
        "hostname": null, "postgres": true, "object_storage": false, "litellm": false,
        "prometheus": false, "mail": false, "deploy_enable": true, "auth_mode": "none",
        "auth_health_path": null, "auth_isolated": false, "auth_allowed_groups": ["admins"],
        "auth_bypass_rule": null, "egress_container": null, "egress_host_port": null,
        "limit_cpus": 1.5, "limit_memory_mb": 512, "limit_pids": null, "description": "",
        "notes": {"b": "2", "aa": "1"}, "github_repo_id": 42, "build_strategy": "auto",
        "build_publish": "live", "railpack_env": {}, "build_on_box": true,
        "created_at": "2026-12-01T10:00:00.123456+00:00",
        "updated_at": "2026-12-02T10:00:00.987654+00:00"
    })
    .to_string()
}

#[test]
fn the_registry_reads_as_list_apps_does() {
    let apps = [app("app-db", "b"), app("appb", APP), app("a1", "c")];
    let env = [
        json!({"id": "e2", "app_id": APP, "key": "B", "value": "2", "note": null, "position": 1})
            .to_string(),
        json!({"id": "e1", "app_id": APP, "key": "A", "value": "1", "note": "n", "position": 0})
            .to_string(),
    ];
    let tasks = [
        json!({"id": "t1", "app_id": APP, "task_id": "nightly", "schedule": "daily",
        "command": ["run", "x"], "timeout_sec": 900, "position": 0})
        .to_string(),
    ];
    let out = registry(&apps, &env, &tasks).unwrap();
    let names: Vec<&str> = out.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["a1", "app-db", "appb"]);
    let a = &out[2];
    assert_eq!(a.updated_at, "2026-12-02T10:00:00.987Z");
    assert_eq!(
        a.env_vars
            .iter()
            .map(|e| e.key.as_str())
            .collect::<Vec<_>>(),
        ["A", "B"]
    );
    assert_eq!(a.tasks[0].command, ["run", "x"]);
    assert_eq!(
        a.auth_allowed_groups.as_deref(),
        Some(&["admins".to_string()][..])
    );
    assert_eq!(
        a.limit_cpus.as_ref().map(|n| n.to_string()).as_deref(),
        Some("1.5")
    );
    assert_eq!(a.notes.value(), json!({"b": "2", "aa": "1"}));
    assert!(out[0].env_vars.is_empty());
}

#[test]
fn builds_read_as_to_build_row_does() {
    let apps = registry(&[app("appb", APP)], &[], &[]).unwrap();
    let build = |id: &str, app_id: &str| {
        json!({
            "id": id, "app_id": app_id, "lane": "main", "pr_number": null, "sha": "abc",
            "strategy": "auto", "resolved_strategy": null, "publish": "live",
            "requested_by": "webhook", "actor": null, "delivery_id": "d1", "state": "queued",
            "phase": null, "error": null, "started_at": null, "detected": null,
            "warnings": null, "checks": null, "timings": null, "facts": null,
            "check_run_id": null, "deployment_id": null, "reported": false, "digest": null,
            "image_ref": null, "size_bytes": null,
            "created_at": "2026-12-03T00:00:00.000999+00:00",
            "updated_at": "2026-12-03T00:00:01+00:00"
        })
        .to_string()
    };
    let rows = history(&[build("b1", APP), build("b2", "gone")], &apps).unwrap();
    assert_eq!(
        rows.len(),
        1,
        "a build of an unregistered app is not joined"
    );
    let r = &rows[0];
    assert_eq!((r.app.as_str(), r.phase.as_str()), ("appb", ""));
    assert!(r.timings.is_empty());
    assert_eq!(r.created_at, 1_796_256_000_000);
    assert_eq!(r.updated_at, 1_796_256_001_000);
    assert_eq!(r.started_at, None);
}

#[test]
fn a_malformed_image_names_its_column_and_no_value() {
    let bad = app("x", APP).replace("\"stage\":\"lab\"", "\"stage\":7");
    let e = registry(&[bad], &[], &[]).unwrap_err().to_string();
    assert_eq!(e, "projection: apps.stage is not as declared");
}
