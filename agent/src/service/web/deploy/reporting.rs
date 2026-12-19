//! GitHub reporting, in the Rust generation only. The scheduler's poll
//! and an operator retry serialize here. No transaction spans a socket call.
use super::{files, github, reader};
use anyhow::{ensure, Context, Result};
use daedalus_deploy::{
    apps::{self, App},
    builds::{self, BuildState},
    deployments::{self, DeploymentsHost, ImageInfo},
    exporter::FAMILY,
    ledger::Ledger,
    queue::BuildRow,
    report::{self as text, Delivery, DeployLike},
};
use daedalus_queries::reporting::{Action, Ask, Probe, Reply, Target, FRAME};
use daedalus_store::ownership::{Executor, Fence};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    env,
    io::{Read, Write},
    os::unix::net::UnixStream,
    sync::{LazyLock, Mutex},
    time::Duration,
};

pub(super) use reader::forget_icon;
const FAILURES: &str = "builds.reportFailures";
const BACKOFF: [i64; 3] = [30_000, 120_000, 600_000];

#[derive(Default)]
struct Memo {
    last_tick: i64,
    blocked: i64,
    progress: HashMap<String, (i64, BuildState, String)>,
    ingested: HashMap<String, i64>,
}
static MEMO: LazyLock<Mutex<Memo>> = LazyLock::new(Default::default);
fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn open() -> Result<Ledger> {
    let epoch = env::var("DAEDALUS_DEPLOY_EPOCH")?;
    let writer = env::var("DAEDALUS_DEPLOY_WRITER_GENERATION")?;
    let generation: i64 = writer.parse()?;
    ensure!(
        env::var("DAEDALUS_DEPLOY_GENERATION")? == "rust"
            && !epoch.is_empty()
            && epoch.len() <= 256
            && !epoch.chars().any(char::is_control)
            && generation > 0
            && writer == generation.to_string(),
        "inactive generation"
    );
    let path = files::path("DAEDALUS_CONTROLLER_STORE").context("no store")?;
    Ledger::open_owned(
        &path,
        Fence {
            family: FAMILY,
            epoch: &epoch,
            generation,
            executor: Executor::Rust,
        },
    )
}

pub(super) fn reporter_socket() -> Option<UnixStream> {
    let path = files::path("DAEDALUS_DEPLOY_REPORTER")?;
    let uid = env::var("DAEDALUS_DEPLOY_REPORTER_UID")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|u| *u != 0 && Some(*u) != crate::os::own_uid())?;
    let s = UnixStream::connect(path).ok()?;
    let wait = Some(Duration::from_secs(16));
    if crate::os::peer_uid(&s) != Some(uid)
        || s.set_read_timeout(wait).is_err()
        || s.set_write_timeout(wait).is_err()
    {
        return None;
    }
    Some(s)
}

fn ask(a: &Ask) -> Reply {
    let Some(mut s) = reporter_socket() else {
        return Reply::Unavailable;
    };
    let data = serde_json::to_vec(a).unwrap_or_default();
    if !a.valid() || data.is_empty() || data.len() > FRAME {
        return Reply::Refused(422);
    }
    if s.write_all(&data).is_err() || s.shutdown(std::net::Shutdown::Write).is_err() {
        return Reply::Unknown;
    }
    let mut reply = Vec::new();
    if s.take(1025).read_to_end(&mut reply).is_err() || reply.len() > 1024 {
        return Reply::Unknown;
    }
    serde_json::from_slice(&reply).unwrap_or(Reply::Unknown)
}

fn ready(f: &Value, at: i64) -> bool {
    let attempts = f["attempts"].as_u64().unwrap_or(0);
    let delay = BACKOFF
        .get(attempts.saturating_sub(1) as usize)
        .copied()
        .unwrap_or(0);
    f["gaveUp"] != true
        && f["at"]
            .as_str()
            .and_then(builds::parse_time)
            .is_none_or(|t| at.saturating_sub(t) >= delay)
}
fn failures(db: &Ledger) -> Result<Value> {
    Ok(db.owned_setting(FAILURES)?.unwrap_or_else(|| json!({})))
}
fn record(
    db: &mut Ledger,
    id: &str,
    error: Option<(&str, &str, Option<u16>)>,
    at: i64,
) -> Result<()> {
    let mut all = failures(db)?;
    let map = all.as_object_mut().context("invalid report failures")?;
    if let Some((step, kind, status)) = error {
        let attempts = map
            .get(id)
            .and_then(|f| f["attempts"].as_u64())
            .unwrap_or(0)
            .saturating_add(1);
        if attempts == 1 {
            tracing::warn!(step, kind, status, "deploy report failed")
        }
        map.insert(id.into(),json!({"step":step,"kind":kind,"status":status,"attempts":attempts,"gaveUp":attempts>3,"at":builds::iso(at)}));
        while map.len() > 50 {
            let oldest = map
                .iter()
                .min_by_key(|(_, f)| f["at"].as_str())
                .context("empty failures")?
                .0
                .clone();
            map.remove(&oldest);
        }
    } else if map.remove(id).is_none() {
        return Ok(());
    }
    let keep = !map.is_empty();
    db.write_owned_setting(FAILURES, keep.then_some(&all), at)
}

#[derive(Serialize, Deserialize)]
struct Intent {
    target: Target,
    probe: Probe,
    state: BuildState,
    updated: i64,
    done: bool,
    step: String,
}
fn identify() -> String {
    let mut b = [0; 16];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
    hex::encode(b)
}
fn step(i: &Intent) -> &'static str {
    match i.probe {
        Probe::Check { .. } => "check-run",
        Probe::Deployment => "deployment",
        Probe::Status { .. } => "deployment-status",
    }
}
fn settle(
    db: &mut Ledger,
    m: &mut Memo,
    key: &str,
    i: &Intent,
    reply: Reply,
    at: i64,
) -> Result<bool> {
    let id = &i.target.build;
    if let Reply::Posted(remote) = reply {
        ensure!(remote > 0, "invalid report receipt");
        let check = matches!(i.probe, Probe::Check { .. }).then_some(remote);
        let deploy = matches!(i.probe, Probe::Deployment).then_some(remote);
        db.finish_report(
            id,
            key,
            &i.step,
            check,
            deploy,
            i.done.then_some((i.state.word(), i.updated)),
        )?;
        if i.done {
            m.progress.remove(id);
        }
        record(db, id, None, at)?;
        return Ok(true);
    }
    // A lost reply is not a refusal. Its durable intent stays pending,
    // and every retry, including a manual retry, may only look it up.
    if reply != Reply::Unknown {
        let outcome = if i.step == "waiting" {
            "waiting-declined"
        } else {
            "refused"
        };
        db.finish_report(id, key, outcome, None, None, None)?
    }
    if let Reply::Blocked(seconds) = reply {
        m.blocked = at.saturating_add((seconds.min(86400) * 1000) as i64);
        return Ok(false);
    }
    let (kind, code) = match reply {
        Reply::Refused(n) => (
            match n {
                401 => "unauthorized",
                403 => "forbidden",
                404 => "not-found",
                409 => "conflict",
                422 => "invalid",
                202 => "not-created",
                500.. => "server",
                _ => "unexpected",
            },
            Some(n),
        ),
        Reply::Unknown => ("unconfirmed", None),
        _ => ("unreachable", None),
    };
    if reply != Reply::Unknown
        && (matches!(i.probe, Probe::Check { id: Some(_), .. }) && i.state.is_active()
            || i.step == "waiting")
    {
        tracing::warn!(kind, "deploy progress update failed");
    } else {
        record(db, id, Some((step(i), kind, code)), at)?
    }
    Ok(false)
}

fn send(
    db: &mut Ledger,
    m: &mut Memo,
    row: &BuildRow,
    t: &Target,
    a: Action,
    name: &str,
    done: bool,
) -> Result<bool> {
    let intent = Intent {
        target: t.clone(),
        probe: a.probe(),
        state: row.state,
        updated: row.updated_at,
        step: name.into(),
        done,
    };
    let key = identify();
    db.begin_report(row, &key, &serde_json::to_string(&intent)?, now())?;
    settle(db, m, &key, &intent, ask(&Ask::Send(t.clone(), a)), now())
}
fn reconcile(db: &mut Ledger, m: &mut Memo, id: &str, key: &str, raw: &str) -> Result<()> {
    let i: Intent = serde_json::from_str(raw)?;
    ensure!(i.target.build == id, "wrong report target");
    let answer = ask(&Ask::Find(i.target.clone(), i.probe.clone()));
    if let Reply::Blocked(seconds) = answer {
        m.blocked = now() + (seconds.min(86400) * 1000) as i64;
        return Ok(());
    }
    let reply = if matches!(answer, Reply::Posted(_)) {
        answer
    } else {
        Reply::Unknown
    };
    settle(db, m, key, &i, reply, now())?;
    Ok(())
}

struct Journal;
impl DeploymentsHost for Journal {
    fn journal(&mut self, app: &str) -> Option<String> {
        files::journal(app)
    }
    fn image_info(&mut self, app: &str, digest: &str) -> ImageInfo {
        reader::image_info(app, digest).info
    }
    fn mint_id(&mut self) -> String {
        let mut b = [0; 16];
        rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
        b[6] = (b[6] & 15) | 64;
        b[8] = (b[8] & 63) | 128;
        let h = hex::encode(b);
        format!(
            "{}-{}-{}-{}-{}",
            &h[..8],
            &h[8..12],
            &h[12..16],
            &h[16..20],
            &h[20..]
        )
    }
}

fn follow(
    db: &mut Ledger,
    m: &mut Memo,
    row: &BuildRow,
    app: &App,
    deployment: i64,
    log: Option<String>,
    at: i64,
) -> Result<Option<Action>> {
    if at - m.ingested.get(&row.app_id).copied().unwrap_or(0) >= 15_000 {
        m.ingested.insert(row.app_id.clone(), at);
        if deployments::ingest(db, &mut Journal, &row.app_id, &row.app).is_err() {
            tracing::warn!("deploy report ingest failed")
        }
    }
    let list: Vec<_> = db
        .list_deployments(&row.app_id, 25)?
        .into_iter()
        .map(|d| DeployLike {
            digest: d.digest,
            revision: d.revision,
            result: d.result,
            http_code: d.http_code,
            started_at: d.started_at,
        })
        .collect();
    let (state, description, environment) = if let Some(d) = text::match_deploy(
        &list,
        row.digest.as_deref(),
        &row.sha,
        row.started_at,
        row.created_at,
    ) {
        let s = text::deploy_status(d);
        let url = matches!(app.stage.as_str(), "lab" | "live").then(|| {
            format!(
                "https://{}",
                apps::effective_hostname(&super::site(), &app.name, app.hostname.as_deref())
            )
        });
        (s.state, s.description, url)
    } else if let Some(newer) = db.latest_live_success(row)?.filter(|n| {
        n.created_at > row.created_at
            && n.digest.as_ref().is_some_and(|digest| {
                list.iter().any(|d| {
                    d.started_at >= row.started_at.unwrap_or(row.created_at) && d.digest == *digest
                })
            })
    }) {
        (
            "inactive".into(),
            format!(
                "Build {} deployed before this one did.",
                text::sha7(&newer.sha)
            ),
            None,
        )
    } else if at.saturating_sub(row.updated_at) >= 1_800_000 {
        (
            "error".into(),
            "No deploy landed within 30 minutes of the build.".into(),
            None,
        )
    } else {
        return Ok(None);
    };
    Ok(Some(Action::Status {
        deployment,
        state,
        description: text::clamp_chars(&description, 140),
        log,
        environment,
    }))
}

fn stamp(ms: i64) -> String {
    builds::iso(ms.div_euclid(1000) * 1000).replace(".000Z", "Z")
}
fn check(r: &BuildRow, host: &str, delivery: Option<Delivery>, details: Option<String>) -> Action {
    let end = r.state.is_terminal().then(|| stamp(r.updated_at));
    let conclusion = text::conclusion(r.state).map(|v| json!(v).as_str().unwrap().to_owned());
    let log = if end.is_some() {
        super::log_tail(files::path("DAEDALUS_DEPLOY_BUILD_LOGS").as_deref(), &r.id).value()["text"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    } else {
        String::new()
    };
    let title = daedalus_redact::redact(&text::title_text(r, host, delivery));
    let summary = daedalus_redact::redact(&text::summary(r, delivery));
    let output = text::check_run_output(&text::clamp_chars(&title, 200), &summary, &log);
    Action::Check {
        id: r.check_run_id,
        start: stamp(r.started_at.unwrap_or(r.created_at)),
        end,
        conclusion,
        details,
        title: output.title,
        summary: output.summary,
        text: (!output.text.trim().is_empty()).then(|| text::fence_log(&output.text)),
    }
}
fn process(db: &mut Ledger, m: &mut Memo, id: &str) -> Result<()> {
    let at = now();
    if at < m.blocked || !ready(&failures(db)?[id], at) {
        return Ok(());
    }
    if let Some((_, key, intent)) = db.report_pending()?.into_iter().find(|x| x.0 == id) {
        return reconcile(db, m, id, &key, &intent);
    }
    let Some(mut r) = db.get_build(id)? else {
        return Ok(());
    };
    if r.state == BuildState::Queued || r.reported {
        return Ok(());
    }
    if matches!(r.state, BuildState::Cancelled | BuildState::Superseded)
        && r.started_at.is_none()
        && r.check_run_id.is_none()
    {
        db.mark_reported(id, None, None, Some(true))?;
        return record(db, id, None, at);
    }
    if r.state.is_active()
        && r.check_run_id.is_some()
        && m.progress.get(id).is_some_and(|(last, state, phase)| {
            at - *last < 10_000 || *state == r.state && *phase == r.phase
        })
    {
        return Ok(());
    }
    let Some(site) = github::committed_site() else {
        return Ok(());
    };
    let Some(github) = site.app else {
        return Ok(());
    };
    let Some(app) = db
        .owned_apps()?
        .into_iter()
        .find(|a| a.name == r.app && a.id == r.app_id)
    else {
        return Ok(());
    };
    let Some(repository) = app.github_repo_id else {
        return Ok(());
    };
    let t = Target {
        repository,
        app: github.id,
        sha: r.sha.clone(),
        build: id.to_owned(),
    };
    let identity = files::path("DAEDALUS_CONTROLLER_SITE")
        .and_then(|p| files::text(&p.join("site.json")))
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or_default();
    let host = identity["identity"]["hostname"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("the box");
    let plane = if !site.control_plane.is_empty() && !site.base_domain.is_empty() {
        Some(format!("{}.{}", site.control_plane, site.base_domain))
    } else {
        env::var("DAEDALUS_CONTROL_PLANE_HOST")
            .ok()
            .filter(|s| !s.is_empty())
    };
    let url = text::build_url(plane.as_deref(), &r.app, id);
    if r.state.is_active() {
        m.progress
            .insert(id.to_owned(), (at, r.state, r.phase.clone()));
        send(db, m, &r, &t, check(&r, host, None, url), "progress", false)?;
        return Ok(());
    }
    m.progress.remove(id);
    if let Some(deployment) = r.deployment_id.filter(|_| r.state == BuildState::Succeeded) {
        if needs_waiting(db, id)? {
            return wait_for_deploy(db, m, &r, &t, deployment, url);
        }
        if let Some(action) = follow(db, m, &r, &app, deployment, url, at)? {
            send(db, m, &r, &t, action, "status", true)?;
        }
        return Ok(());
    }
    let delivery = (r.state == BuildState::Succeeded).then(|| {
        text::delivery_of(
            r.publish,
            Some(&text::AppFacts {
                deploy_enable: app.deploy_enable,
                source_mode: app.source_mode.clone(),
                image: app.image.clone(),
            }),
        )
    });
    let deploy = delivery == Some(Delivery::Deploy);
    let completion = format!("completed:{}:{}", r.state.word(), r.updated_at);
    if !db.report_sent(id, &completion)? {
        if !send(
            db,
            m,
            &r,
            &t,
            check(&r, host, delivery, url.clone()),
            &completion,
            !deploy,
        )? || !deploy
        {
            return Ok(());
        }
        r = db.get_build(id)?.context("missing completed build")?;
    }
    if !deploy {
        db.mark_reported(id, None, None, Some(true))?;
        return Ok(());
    }
    if !send(
        db,
        m,
        &r,
        &t,
        Action::Deployment {
            description: text::clamp_chars(&format!("Built on {host}"), 140),
        },
        "deployment",
        false,
    )? {
        return Ok(());
    }
    r = db.get_build(id)?.context("missing deployment")?;
    let deployment = r.deployment_id.context("no deployment id")?;
    wait_for_deploy(db, m, &r, &t, deployment, url)
}

// A crash after the Deployment receipt, or a successful read after a lost
// receipt, resumes with the initial status. Never reopen a Deployment
// imported from Node, which has no local creation receipt.
fn needs_waiting(db: &Ledger, id: &str) -> Result<bool> {
    Ok(db.report_sent(id, "deployment")?
        && !db.report_sent(id, "waiting")?
        && !db.report_sent(id, "waiting-declined")?)
}

fn wait_for_deploy(
    db: &mut Ledger,
    m: &mut Memo,
    r: &BuildRow,
    t: &Target,
    deployment: i64,
    url: Option<String>,
) -> Result<()> {
    let waiting = Action::Status {
        deployment,
        state: "in_progress".into(),
        description: "Waiting for the deploy timer to pull the new image.".into(),
        log: url,
        environment: None,
    };
    send(db, m, r, t, waiting, "waiting", false)?;
    Ok(())
}

fn tick(db: &mut Ledger, m: &mut Memo, at: i64) -> Result<()> {
    if at - m.last_tick < 5000 || at < m.blocked {
        return Ok(());
    }
    m.last_tick = at;
    let mut seen = std::collections::HashSet::new();
    // Resolve unanswered writes even if their rows have aged past the
    // ordinary final-report window.
    for (id, _, _) in db.report_pending()? {
        process(db, m, &id)?;
        seen.insert(id);
    }
    for r in db.active_builds()? {
        if seen.insert(r.id.clone()) {
            process(db, m, &r.id)?
        }
    }
    let mut budget = 5;
    let failed = failures(db)?;
    for r in db.unreported(at - 86_400_000)? {
        if budget == 0 || now() < m.blocked {
            break;
        }
        if seen.insert(r.id.clone()) && ready(&failed[&r.id], at) {
            budget -= 1;
            process(db, m, &r.id)?;
        }
    }
    Ok(())
}

pub(super) fn report(row: &BuildRow) {
    if files::path("DAEDALUS_DEPLOY_REPORTER").is_none() {
        return;
    }
    let mut m = MEMO.lock().unwrap_or_else(|p| p.into_inner());
    if open()
        .and_then(|mut db| process(&mut db, &mut m, &row.id))
        .is_err()
    {
        tracing::warn!("deploy report deferred")
    }
}
pub(super) fn report_tick() {
    if files::path("DAEDALUS_DEPLOY_REPORTER").is_none() {
        return;
    }
    let mut m = MEMO.lock().unwrap_or_else(|p| p.into_inner());
    if open()
        .and_then(|mut db| tick(&mut db, &mut m, now()))
        .is_err()
    {
        tracing::warn!("deploy report tick deferred")
    }
}
pub(super) fn retry_report(id: &str) -> Result<()> {
    ensure!(
        files::path("DAEDALUS_DEPLOY_REPORTER").is_some(),
        "reporter disabled"
    );
    let mut m = MEMO.lock().unwrap_or_else(|p| p.into_inner());
    let mut db = open()?;
    record(&mut db, id, None, now())?;
    process(&mut db, &mut m, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_deploy::{icons::IconHost, queue::queued_row};
    fn fixture() -> BuildRow {
        queued_row(&serde_json::from_value(json!({"id":"b1","appId":"id-demo","app":"demo","lane":"main","prNumber":null,"sha":"a".repeat(40),"strategy":"auto","publish":"live","requestedBy":"webhook","at":0})).unwrap())
    }
    #[test]
    fn backoff_survives_a_restart() {
        for (n, delay) in BACKOFF.iter().enumerate() {
            let f = json!({"at":builds::iso(500),"attempts":n+1,"gaveUp":false});
            assert!(!ready(&f, 499 + delay));
            assert!(ready(&f, 500 + delay));
        }
        assert!(!ready(&json!({"gaveUp":true}), i64::MAX));
    }
    #[test]
    fn stale_fetch_cannot_refill_the_cache() {
        let mut stale = reader::Reader::new();
        stale.remember("fixture-demo", None);
        assert!(stale.remembered("fixture-demo").is_some());
        forget_icon("fixture-demo");
        stale.remember("fixture-demo", None);
        assert!(reader::Reader::new().remembered("fixture-demo").is_none());
    }
    #[test]
    fn terminal_checks_include_detection_and_only_public_summary() {
        let mut r = fixture();
        r.state = BuildState::Succeeded;
        r.detected = json!({"info":{"detectedProviders":["node"],"resolvedPackages":{"node":{"resolvedVersion":"22","source":"default"}}},"plan":{"secrets":["HIDDEN_FIXTURE"]}});
        let Action::Check {
            summary,
            conclusion,
            end,
            ..
        } = check(&r, "box", Some(Delivery::Candidate), None)
        else {
            panic!()
        };
        assert!(summary.contains("- Detected: node"));
        assert!(summary.contains("**Tools**"));
        assert!(!summary.contains("HIDDEN_FIXTURE"));
        assert_eq!(conclusion.as_deref(), Some("success"));
        assert_eq!(end.as_deref(), Some("1970-01-01T00:00:00Z"));
    }
    #[test]
    fn recovered_deployment_resumes_with_its_first_status_exactly_once() {
        let mut r = fixture();
        r.state = BuildState::Succeeded;
        let mut db = Ledger::in_memory().unwrap();
        db.import_row(&r).unwrap();
        assert!(!needs_waiting(&db, &r.id).unwrap());
        db.begin_report(&r, "first", "{}", 0).unwrap();
        db.finish_report(&r.id, "first", "deployment", None, Some(18), None)
            .unwrap();
        assert!(needs_waiting(&db, &r.id).unwrap());
        let saved = db.get_build(&r.id).unwrap().unwrap();
        db.begin_report(&saved, "next", "{}", 1).unwrap();
        db.finish_report(&r.id, "next", "waiting", None, None, None)
            .unwrap();
        assert!(!needs_waiting(&db, &r.id).unwrap());
    }

    #[test]
    fn pending_reports_exclude_duplicate_writes_and_save_receipts_atomically() {
        let mut r = fixture();
        r.state = BuildState::Succeeded;
        let mut db = Ledger::in_memory().unwrap();
        db.import_row(&r).unwrap();
        db.begin_report(&r, "a", "{}", 0).unwrap();
        assert!(db.begin_report(&r, "b", "{}", 1).is_err());
        assert!(db
            .finish_report("b1", "wrong", "complete", Some(42), None, None)
            .is_err());
        assert_eq!(db.report_pending().unwrap().len(), 1);
        assert!(db.get_build("b1").unwrap().unwrap().check_run_id.is_none());
        db.finish_report("b1", "a", "complete", Some(42), None, Some(("failed", 0)))
            .unwrap();
        assert!(db.report_pending().unwrap().is_empty());
        assert!(db.report_sent("b1", "complete").unwrap());
        let current = db.get_build("b1").unwrap().unwrap();
        assert_eq!(current.check_run_id, Some(42));
        assert!(!current.reported);
        assert!(db.begin_report(&r, "duplicate", "{}", 2).is_err());
        db.begin_report(&current, "b", "{}", 3).unwrap();
        db.finish_report("b1", "b", "status", None, Some(7), Some(("succeeded", 0)))
            .unwrap();
        assert!(db.get_build("b1").unwrap().unwrap().reported);
        assert!(db.unreported(0).unwrap().is_empty());
    }
}
