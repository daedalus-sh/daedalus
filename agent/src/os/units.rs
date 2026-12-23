//! Every service of the machine, by one `systemctl show` for the system's
//! manager and one for the operator's: both answer an unprivileged reader.
//! Timers, sockets and watched paths are named on what they start; one of
//! another type is listed only while it is failed, since it runs nothing.
//! A name something refers to and nobody defined is no unit, and is left out.
use super::unit::{Active, Scope, Unit};
use crate::exec;
use std::{collections::HashMap, process::Command, time::Duration};

/// `systemctl` answers in a second; the deadline is for a wedged bus.
const DEADLINE: Duration = Duration::from_secs(15);
const PROPERTIES: &str = "Id,Description,LoadState,ActiveState,SubState,Type,RemainAfterExit,NRestarts,ExecMainStartTimestamp,ExecMainStatus,StateChangeTimestamp,TriggeredBy,Result,FragmentPath,WantedBy,RequiredBy";

fn systemctl(scope: Scope, args: &[&str]) -> Result<String, String> {
    let path = exec::locate("systemctl").ok_or("systemctl is not installed")?;
    let mut cmd = Command::new(path);
    if scope == Scope::User {
        cmd.arg("--user");
    }
    cmd.args(args).env("LC_ALL", "C").env("SYSTEMD_PAGER", "");
    exec::stdout_or(cmd, DEADLINE, exec::Text::Lossy).map_err(|e| format!("systemctl: {e}"))
}

pub fn read() -> Result<Vec<Unit>, String> {
    let mut units = of(Scope::System)?;
    // The operator's manager may not be up: the system's units stand alone.
    match of(Scope::User) {
        Ok(more) => units.extend(more),
        Err(e) => tracing::warn!(error = %e, "the operator's own units were not read"),
    }
    Ok(units)
}

fn of(scope: Scope) -> Result<Vec<Unit>, String> {
    let show = |filter: &str| {
        let args = [
            "show",
            "--all",
            filter,
            "--timestamp=unix",
            "-p",
            PROPERTIES,
        ];
        systemctl(scope, &args)
    };
    let mut units = parse(&show("--type=service")?, scope);
    for unit in parse(&show("--state=failed")?, scope) {
        if !units.iter().any(|u| u.id == unit.id) {
            units.push(unit);
        }
    }
    let timers = systemctl(
        scope,
        &["list-timers", "--all", "--output=json", "--no-pager"],
    )?;
    schedule(&mut units, &timers);
    Ok(units)
}

fn parse(text: &str, scope: Scope) -> Vec<Unit> {
    text.split("\n\n")
        .filter_map(|block| {
            let p: HashMap<&str, &str> = block.lines().filter_map(|l| l.split_once('=')).collect();
            let get = |k: &str| p.get(k).copied().unwrap_or("");
            let at = |k: &str| get(k).strip_prefix('@')?.parse::<i64>().ok();
            let id = get("Id");
            if id.is_empty() || get("LoadState") == "not-found" {
                return None;
            }
            let active = match get("ActiveState") {
                "active" => Active::Active,
                "failed" => Active::Failed,
                "inactive" => Active::Inactive,
                _ => Active::Changing,
            };
            Some(Unit {
                id: id.into(),
                scope,
                description: get("Description").into(),
                active,
                restarting: get("SubState").starts_with("auto-restart"),
                daemon: !matches!(get("Type"), "oneshot" | ""),
                remains: get("RemainAfterExit") == "yes",
                wanted: !get("WantedBy").is_empty() || !get("RequiredBy").is_empty(),
                triggers: get("TriggeredBy")
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect(),
                failure: Some(get("Result"))
                    .filter(|r| !r.is_empty() && *r != "success")
                    .map(str::to_owned),
                exit_status: get("ExecMainStatus").parse().unwrap_or(0),
                restarts: get("NRestarts").parse().unwrap_or(0),
                started_at: at("ExecMainStartTimestamp"),
                changed_at: at("StateChangeTimestamp"),
                next_at: None,
                last_at: None,
                installed: !matches!(get("FragmentPath"), "" | "/dev/null")
                    && !get("FragmentPath").contains("/systemd/transient/"),
            })
        })
        .collect()
}

/// `list-timers`' microseconds; 0 is never.
fn schedule(units: &mut [Unit], timers: &str) {
    #[derive(serde::Deserialize)]
    struct Timer {
        activates: Option<String>,
        next: Option<i64>,
        last: Option<i64>,
    }
    let timers: Vec<Timer> = serde_json::from_str(timers).unwrap_or_default();
    let at = |us: Option<i64>| us.filter(|us| *us > 0).map(|us| us / 1_000_000);
    for timer in timers {
        let name = timer.activates.unwrap_or_default();
        if let Some(unit) = units.iter_mut().find(|u| u.id == name) {
            // A second timer on one unit: the sooner run, the later one.
            unit.next_at = [unit.next_at, at(timer.next)].into_iter().flatten().min();
            unit.last_at = unit.last_at.max(at(timer.last));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOW: &str = include_str!("fixtures/systemctl-show.txt");

    #[test]
    fn reads_what_systemd_says_of_each_unit() {
        let mut units = parse(SHOW, Scope::System);
        schedule(
            &mut units,
            r#"[{"next":1798036359539508,"left":1,"last":1798032759000000,"unit":"backup.timer","activates":"backup.service"},
                {"next":0,"last":0,"unit":"other.timer","activates":"other.service"}]"#,
        );
        let names: Vec<&str> = units.iter().map(|u| u.id.as_str()).collect();
        assert_eq!(
            names,
            [
                "podman-web.service",
                "backup.service",
                "mail@backup.service.service",
                "podman-flaky.service",
                "handmade.service"
            ],
            "a name nobody defined is left out"
        );
        let web = &units[0];
        assert!(web.daemon && web.wanted && web.installed && web.active == Active::Active);
        assert_eq!(web.started_at, Some(1_798_009_894));
        let backup = &units[1];
        assert!(!backup.daemon && !backup.wanted);
        assert_eq!(backup.triggers, ["backup.timer"]);
        assert_eq!(backup.next_at, Some(1_798_036_359));
        assert_eq!(backup.last_at, Some(1_798_032_759));
        assert_eq!(backup.failure.as_deref(), Some("exit-code"));
        assert_eq!(backup.active, Active::Failed);
        assert_eq!(backup.exit_status, 3);
        assert_eq!(units[2].started_at, None);
        assert!(units[3].restarting && units[3].restarts == 12);
        assert_eq!(units[3].active, Active::Changing);
        assert!(!units[4].installed, "made at run time");
    }
}
