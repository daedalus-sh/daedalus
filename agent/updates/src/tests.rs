//! Failure matrices, against the fake host.
//!
//! For each updater: the happy plan, step by step; then a failure injected
//! at every step of it (and a second one in each compensation that follows),
//! with the outcome and the steps after it; then the answer lost at every
//! step, which interrupts the run: nothing more is asked for.
use crate::claude::{self, Pin as ClaudePin};
use crate::engine::{self, EngineUpdate, Watchdog};
use crate::fake::{name, Fake, Script};
use crate::image::{self, ImageUpdate, Target};
use crate::policy::{Pin, PinnedIn, Pins, Site};
use crate::version::{self, VersionUpdate};
use crate::*;
use std::collections::BTreeMap;

// ── harness ───────────────────────────────────────────────────────────────

fn site() -> Site {
    Site {
        engine_override: false,
        flake: "/srv/config".into(),
        hostname: "box".into(),
        lockfile: "/run/daedalus-rebuild.lock".into(),
        workspaces: "/srv/projects".into(),
    }
}

/// `done/complete`, `failed/building`, `died/writing`.
fn sp(o: &Outcome) -> String {
    match o {
        Outcome::Died { phase } => format!("died/{}", phase.as_str()),
        o => format!("{}/{}", o.state(), o.phase()),
    }
}

fn finish<M: Machine>(d: &mut Driver<M>, fake: &mut Fake) -> Outcome {
    loop {
        match d.step(fake) {
            None => {}
            Some(Progress::Finished(o)) => {
                locked(&fake.log);
                return o;
            }
            Some(p) => panic!("did not finish: {p:?}"),
        }
    }
}

fn drive<M: Machine>(m: M, fake: &mut Fake) -> Outcome {
    finish(&mut Driver::start(m), fake)
}

/// Every effect that changes a checkout or the running system comes after
/// the machine took the lock it needs.
fn locked(log: &[Effect]) {
    use Effect::*;
    let (mut rebuild, mut workspace) = (false, false);
    // The watchdog's own plan runs inside the engine unit's lock.
    if matches!(log.first(), Some(Switch { .. })) {
        rebuild = true;
    }
    for e in log {
        match e {
            AcquireRebuildLock => rebuild = true,
            AcquireWorkspaceLock => workspace = true,
            ReleaseWorkspaceLock => workspace = false,
            PublishImageLock { .. }
            | RewriteBinding { .. }
            | Snapshot { .. }
            | ZfsRollback { .. }
            | FlakeUpdate { .. }
            | RestoreLock
            | Revert { .. }
            | Build
            | Switch { .. }
            | SwitchBack
            | Watchdog(_)
            | Commit {
                repo: Repo::Config, ..
            }
            | Push {
                repo: Repo::Config, ..
            } => assert!(rebuild, "{e:?} without the rebuild lock"),
            FetchClone { .. }
            | FastForward { .. }
            | WriteManifest
            | RestoreManifest
            | UndoCommit { .. }
            | Commit {
                repo: Repo::Engine, ..
            }
            | Push {
                repo: Repo::Engine, ..
            } => assert!(workspace, "{e:?} without the workspace lock"),
            _ => {}
        }
    }
}

struct Scenario {
    fails: Vec<(String, usize, Reply)>,
    trace: Vec<Effect>,
}

/// Effects whose failure is part of a compensation: a second failure there
/// must not change the run's answer (the verb's `||` and `|| true`), with
/// the listed exceptions.
const COMPENSATIONS: &[&str] = &[
    "revert",
    "switch-back",
    "stop-container",
    "zfs-rollback",
    "restore-lock",
    "restore-manifest",
    "head-is",
    "undo-commit",
];

type Expect = dyn Fn(&str, usize, &Reply) -> (&'static str, Vec<&'static str>);

/// The whole proof for one updater. Returns how many runs it made.
fn matrix<M: Machine>(
    make: &dyn Fn() -> M,
    script: &dyn Fn() -> Script,
    failures: &dyn Fn(&Effect) -> Vec<Reply>,
    expect: &Expect,
    happy: (&str, &[&str]),
) -> usize {
    let mut runs = 0;
    let mut f = Fake::new(script());
    let o = drive(make(), &mut f);
    runs += 1;
    assert_eq!(sp(&o), happy.0);
    assert_eq!(f.names(), happy.1, "the happy plan");
    let trace = f.log.clone();
    let mut scenarios = vec![Scenario {
        fails: vec![],
        trace: trace.clone(),
    }];

    for (i, e) in trace.iter().enumerate() {
        let n = name(e);
        let occ = trace[..=i].iter().filter(|x| name(x) == n).count();
        for r in failures(e) {
            let fails = vec![(n.clone(), occ, r.clone())];
            let mut g = Fake::new(script());
            g.fail = fails.clone();
            let o = drive(make(), &mut g);
            runs += 1;
            let (want, tail) = expect(&n, occ, &r);
            assert_eq!(sp(&o), want, "{n}#{occ} answering {r:?}");
            assert_eq!(g.names()[..i], f.names()[..i], "{n}#{occ}: steps before");
            assert_eq!(
                g.names()[i + 1..],
                tail,
                "{n}#{occ} answering {r:?}: steps after"
            );
            // A second failure in a compensation after it.
            let after: Vec<Effect> = g.log[i + 1..].to_vec();
            for (k, c) in after.iter().enumerate() {
                let cn = name(c);
                if !COMPENSATIONS.contains(&cn.as_str()) {
                    continue;
                }
                let cocc = g.log[..=i + 1 + k].iter().filter(|x| name(x) == cn).count();
                let mut h = Fake::new(script());
                h.fail = vec![
                    (n.clone(), occ, r.clone()),
                    (cn.clone(), cocc, Reply::Err("also broken".into())),
                ];
                let o2 = drive(make(), &mut h);
                runs += 1;
                let want2 = if cn == "restore-lock" {
                    match &o {
                        Outcome::Failed { phase, .. } => format!("died/{}", phase.as_str()),
                        _ => "died/resolving".into(),
                    }
                } else {
                    want.to_string()
                };
                assert_eq!(sp(&o2), want2, "{n} then {cn} failing");
                scenarios.push(Scenario {
                    fails: h.fail.clone(),
                    trace: h.log.clone(),
                });
            }
            scenarios.push(Scenario {
                fails,
                trace: g.log.clone(),
            });
        }
    }

    // The answer lost at every step of every run.
    for s in &scenarios {
        for j in 0..s.trace.len() {
            let mut g = Fake::new(script());
            g.fail = s.fails.clone();
            g.lose = Some(j);
            let mut d = Driver::start(make());
            let end = loop {
                if let Some(p) = d.step(&mut g) {
                    break p;
                }
            };
            assert_eq!(end, Progress::Interrupted);
            assert_eq!(d.step(&mut g), Some(Progress::Interrupted));
            assert_eq!(g.log, s.trace[..j], "nothing is asked for after it");
            runs += 1;
        }
    }
    eprintln!("matrix: {runs} runs");
    runs
}

fn err() -> Reply {
    Reply::Err("boom".into())
}

// ── images ────────────────────────────────────────────────────────────────

fn digest(c: char) -> String {
    format!("sha256:{}", c.to_string().repeat(64))
}

fn site_pin(repo: &str, tag: &str, d: char) -> Pin {
    Pin {
        repo: repo.into(),
        tag: tag.into(),
        digest: digest(d),
        updatable: true,
        pinned_in: PinnedIn {
            repo: "config".into(),
            path: image::LOCK_PATH.into(),
            pin_id: None,
        },
        ..Pin::default()
    }
}

fn image_pins() -> Pins {
    let mut pins = Pins::new();
    let mut immich = site_pin("ghcr.io/immich-app/immich-server", "v1.0.0", 'a');
    immich.lockstep = vec!["immich-machine-learning".into()];
    pins.insert("immich".into(), immich);
    pins.insert(
        "immich-machine-learning".into(),
        site_pin(
            "ghcr.io/immich-app/immich-machine-learning",
            "v1.0.0-openvino",
            '1',
        ),
    );
    let mut pg = site_pin("docker.io/library/postgres", "16", '2');
    pg.ceremony = Some("restarts every database tenant".into());
    pins.insert("pg".into(), pg);
    pins.insert(
        "engine-node".into(),
        Pin {
            repo: "docker.io/library/node".into(),
            tag: "24".into(),
            digest: digest('3'),
            updatable: false,
            local: true,
            pinned_in: PinnedIn {
                repo: "engine".into(),
                path: "Dockerfile".into(),
                pin_id: None,
            },
            ..Pin::default()
        },
    );
    pins
}

const IMAGE_LOCK: &str = r#"{"managedBy":"daedalus","version":1,
  "images": {
    "immich": {
      "digest": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "repository": "ghcr.io/immich-app/immich-server",
      "tag": "v1.0.0"
    },
    "immich-machine-learning": {
      "digest": "sha256:1111111111111111111111111111111111111111111111111111111111111111",
      "repository": "ghcr.io/immich-app/immich-machine-learning",
      "tag": "v1.0.0-openvino"
    },
    "pg": {
      "digest": "sha256:2222222222222222222222222222222222222222222222222222222222222222",
      "repository": "docker.io/library/postgres",
      "tag": "16"
    }
  }
}"#;

fn image_script() -> Script {
    Box::new(|e| match e {
        Effect::ResolveDigest { tag, .. } => Reply::Text(match tag.as_str() {
            "v1.1.0" => digest('b'),
            "v1.1.0-openvino" => digest('c'),
            _ => digest('d'),
        }),
        Effect::ReadImageLock => Reply::Lock(image::LockFile {
            text: IMAGE_LOCK.into(),
            clean: true,
        }),
        Effect::Commit { .. } => Reply::Sha("abc1234".into()),
        Effect::RebootCheck => Reply::Reboot(None),
        Effect::HealthBaseline { .. } => Reply::Baseline(Some(image::Baseline {
            targets: vec![image::ScrapeTarget {
                instance: "immich:8081".into(),
                job: "immich".into(),
            }],
            probes: BTreeMap::from([("immich".to_string(), 41)]),
        })),
        Effect::VerifyImages { .. } | Effect::AwaitHealth { .. } => Reply::List(vec![]),
        _ => Reply::Ok,
    })
}

fn image_request(container: &str, to: Option<&str>) -> image::Request {
    image::Request {
        targets: vec![Target {
            container: container.into(),
            to_tag: to.map(str::to_string),
        }],
        actor: "alice".into(),
    }
}

fn image_failures(e: &Effect) -> Vec<Reply> {
    match e {
        Effect::ReadImageLock => vec![
            err(),
            Reply::Lock(image::LockFile {
                text: String::new(),
                clean: false,
            }),
            Reply::Lock(image::LockFile {
                text: IMAGE_LOCK.replace("v1.0.0\"", "v0.9.0\""),
                clean: true,
            }),
        ],
        Effect::Commit { .. } => vec![err(), Reply::NothingStaged],
        Effect::RebootCheck => vec![Reply::Reboot(Some("kernel 6.18 → 6.19".into()))],
        Effect::HealthBaseline { .. } => vec![err(), Reply::Baseline(None)],
        Effect::VerifyImages { .. } => {
            vec![Reply::List(vec!["immich(running sha256:aaaa)".into()])]
        }
        Effect::AwaitHealth { .. } => vec![Reply::List(vec!["probe immich".into()])],
        _ => vec![err()],
    }
}

fn image_expect(n: &str, _occ: usize, r: &Reply) -> (&'static str, Vec<&'static str>) {
    match (n, r) {
        ("resolve-digest", _) => ("failed/resolving", vec![]),
        ("pull", _) => ("failed/pulling", vec![]),
        ("acquire-rebuild-lock", _) => ("failed/waiting", vec![]),
        ("read-image-lock" | "publish-image-lock", _) => ("failed/writing", vec![]),
        ("commit", Reply::NothingStaged) => ("done/no-change", vec![]),
        ("commit", _) => ("failed/committing", vec![]),
        ("build", _) => ("failed/building", vec!["revert"]),
        ("reboot-check", _) => ("done/reboot-required", vec!["revert"]),
        // No Prometheus: the images alone are verified.
        ("health-baseline", _) => ("done/complete", vec!["switch", "verify-images", "push"]),
        // One retry before rolling back.
        ("switch", _) => (
            "done/complete",
            vec!["switch", "verify-images", "await-health", "push"],
        ),
        ("verify-images" | "await-health", _) => {
            ("failed/verifying", vec!["revert", "switch-back"])
        }
        // Best effort: the switch succeeded.
        ("push", _) => ("done/complete", vec![]),
        other => panic!("no expectation for {other:?}"),
    }
}

#[test]
fn image_update_matrix() {
    let make = || {
        ImageUpdate::new(
            image_request("immich", Some("v1.1.0")),
            image_pins(),
            site(),
        )
    };
    let runs = matrix(
        &make,
        &image_script,
        &image_failures,
        &image_expect,
        (
            "done/complete",
            &[
                "resolve-digest",
                "resolve-digest",
                "pull",
                "pull",
                "acquire-rebuild-lock",
                "read-image-lock",
                "publish-image-lock",
                "commit",
                "build",
                "reboot-check",
                "health-baseline",
                "switch",
                "verify-images",
                "await-health",
                "push",
            ],
        ),
    );
    assert!(runs > 100, "{runs}");
}

#[test]
fn image_switch_failing_twice_rolls_back() {
    let make = || {
        ImageUpdate::new(
            image_request("immich", Some("v1.1.0")),
            image_pins(),
            site(),
        )
    };
    let mut f = Fake::new(image_script());
    f.fail = vec![
        ("switch".into(), 1, err()),
        ("switch".into(), 2, Reply::Err("unit failed".into())),
    ];
    let o = drive(make(), &mut f);
    assert_eq!(o, Outcome::failed(Phase::Switching, "unit failed"));
    assert_eq!(
        f.names()[11..],
        ["switch", "switch", "revert", "switch-back"]
    );
}

#[test]
fn image_plan_is_the_verbs_plan() {
    let mut f = Fake::new(image_script());
    let mut d = Driver::start(ImageUpdate::new(
        image_request("immich", Some("v1.1.0")),
        image_pins(),
        site(),
    ));
    assert_eq!(finish(&mut d, &mut f), Outcome::done(Done::Complete));
    let m = d.machine();
    assert_eq!(m.moves().len(), 2);
    assert_eq!(
        m.moves()[1].to_tag,
        "v1.1.0-openvino",
        "lockstep follows by substitution"
    );
    assert_eq!(
        f.log[2],
        Effect::Pull {
            container: "immich".into(),
            reference: format!("ghcr.io/immich-app/immich-server:v1.1.0@{}", digest('b'))
        }
    );
    let Effect::Commit { message, paths, .. } = &f.log[7] else {
        panic!()
    };
    assert_eq!(paths, &["site/images.lock.json"]);
    assert_eq!(message[0], "images: immich: v1.0.0 → v1.1.0, immich-machine-learning: v1.0.0-openvino → v1.1.0-openvino");
    assert_eq!(message[2], "Applied from daedalus by alice.");
    let Effect::PublishImageLock { after, .. } = &f.log[6] else {
        panic!()
    };
    assert!(after.starts_with("{\"managedBy\":\"daedalus\",\"version\":1,\n  \"images\": {\n"));
    assert!(after.contains(&digest('c')) && after.ends_with("}\n}\n"));
    assert!(after.contains(&digest('2')), "other pins kept");
    let Effect::VerifyImages { checks } = &f.log[12] else {
        panic!()
    };
    assert_eq!(checks.len(), 2);
}

#[test]
fn image_refusals_are_the_verbs() {
    let refuse =
        |req: image::Request, site: Site| match ImageUpdate::new(req, image_pins(), site).next() {
            Next::Finish(Outcome::Failed { phase, error }) => (phase, error),
            n => panic!("{n:?}"),
        };
    let mut over = site();
    over.engine_override = true;
    assert_eq!(
        refuse(image_request("immich", None), over).1,
        policy::OVERRIDE
    );
    assert_eq!(
        refuse(
            image::Request {
                targets: vec![],
                actor: "a".into()
            },
            site()
        )
        .1,
        "no container named in the request"
    );
    let two = image::Request {
        targets: vec![
            Target {
                container: "pg".into(),
                to_tag: None,
            },
            Target {
                container: "immich".into(),
                to_tag: None,
            },
            Target {
                container: "pg".into(),
                to_tag: None,
            },
        ],
        actor: "a".into(),
    };
    assert_eq!(
        refuse(two, site()).1,
        "named more than once in one request: pg"
    );
    assert_eq!(
        refuse(image_request("nope", None), site()).1,
        "'nope' has no digest-pinned image in this configuration"
    );
    assert_eq!(
        refuse(image_request("engine-node", None), site()).1,
        "'engine-node' is pinned in the engine (Dockerfile): bump it with an engine commit, then Engine › Update"
    );
    assert_eq!(
        refuse(image_request("pg", Some("-bad")), site()),
        (
            Phase::Validating,
            "'-bad' is not a well-formed image tag".into()
        )
    );
    // A lockstep member named beside its primary: refused while resolving,
    // after the primary's members were resolved.
    let both = image::Request {
        targets: vec![
            Target {
                container: "immich".into(),
                to_tag: None,
            },
            Target {
                container: "immich-machine-learning".into(),
                to_tag: None,
            },
        ],
        actor: "a".into(),
    };
    let mut f = Fake::new(image_script());
    let o = drive(ImageUpdate::new(both, image_pins(), site()), &mut f);
    assert_eq!(
        o,
        Outcome::failed(Phase::Resolving, "'immich-machine-learning' is already moving in this request as part of 'immich' — remove it and update 'immich' alone")
    );
    assert_eq!(f.names(), ["resolve-digest", "resolve-digest"]);
    // A member whose tag does not embed the primary's.
    let mut pins = image_pins();
    pins.get_mut("immich-machine-learning").unwrap().tag = "release".into();
    let o = drive(
        ImageUpdate::new(image_request("immich", Some("v1.1.0")), pins, site()),
        &mut Fake::new(image_script()),
    );
    assert_eq!(
        o,
        Outcome::failed(Phase::Resolving, "cannot derive a tag for 'immich-machine-learning': its tag 'release' does not contain 'v1.0.0'")
    );
    // Already there: no-change before anything is pulled.
    let mut f = Fake::new(Box::new(|e| match e {
        Effect::ResolveDigest { tag, .. } if tag == "16" => Reply::Text(digest('2')),
        _ => Reply::Ok,
    }));
    assert_eq!(
        drive(
            ImageUpdate::new(image_request("pg", None), image_pins(), site()),
            &mut f
        ),
        Outcome::done(Done::NoChange)
    );
    assert_eq!(f.names(), ["resolve-digest"]);
}

#[test]
fn channel_repin_names_digests() {
    let moves = vec![image::Move {
        container: "searxng".into(),
        repo: "docker.io/searxng/searxng".into(),
        from_tag: "latest".into(),
        from_digest: digest('a'),
        to_tag: "latest".into(),
        to_digest: digest('b'),
        changed: true,
    }];
    assert_eq!(
        image::commit_message(&moves, "mcp")[0],
        "images: searxng: latest re-pinned (aaaaaaaa → bbbbbbbb)"
    );
}

#[test]
fn flow_check_and_ceremony_are_the_apps() {
    let t = |c: &str, to: Option<&str>| Target {
        container: c.into(),
        to_tag: to.map(Into::into),
    };
    assert_eq!(image::check(&[]), Err("no container named".into()));
    assert_eq!(
        image::check(&[t("", None)]),
        Err("no container named".into())
    );
    assert_eq!(
        image::check(&[t("a", None), t("b", None), t("a", None)]),
        Err("a is in this request twice".into())
    );
    let pins = image_pins();
    assert_eq!(
        image::ceremony(&[t("pg", None)], &[], &pins),
        Err("Updating pg restarts every database tenant. Pass confirm: \"pg\" to proceed.".into())
    );
    assert_eq!(
        image::ceremony(&[t("pg", None)], &[" pg ".into()], &pins),
        Ok(())
    );
    assert!(image::ceremony(
        &[t("immich", None), t("pg", None)],
        &["immich".into()],
        &pins
    )
    .is_err());
}

// ── versions ──────────────────────────────────────────────────────────────

fn ere_digits(pattern: &str, value: &str) -> bool {
    assert_eq!(pattern, "[0-9]+\\.[0-9]+\\.[0-9]+");
    policy::release_version(value)
}

fn version_pins(dataset: bool, verify: bool) -> BTreeMap<String, version::Pin> {
    BTreeMap::from([(
        "factorio".to_string(),
        version::Pin {
            candidate: None,
            stop_for_rollback: true,
            container: "factorio".into(),
            dataset: dataset.then(|| "tank/factorio".into()),
            fields: BTreeMap::from([(
                "version".to_string(),
                version::Field {
                    binding: "factorioVersion".into(),
                    value: "2.0.72".into(),
                    pattern: "[0-9]+\\.[0-9]+\\.[0-9]+".into(),
                },
            )]),
            verify: verify.then(|| "/nix/store/x-factorio-verify".into()),
        },
    )])
}

fn version_request(v: &str) -> version::Request {
    version::Request {
        target: "factorio".into(),
        values: BTreeMap::from([("version".to_string(), v.to_string())]),
        actor: "alice".into(),
    }
}

fn version_script() -> Script {
    Box::new(|e| match e {
        Effect::FindBinding { .. } => {
            Reply::List(vec!["/srv/config/modules/factorio/factorio.nix".into()])
        }
        Effect::RewriteBinding { .. } => Reply::Flag(true),
        Effect::Commit { .. } => Reply::Sha("def5678".into()),
        Effect::RebootCheck => Reply::Reboot(None),
        Effect::ContainerRunning { .. } => Reply::Flag(true),
        _ => Reply::Ok,
    })
}

fn version_failures(e: &Effect) -> Vec<Reply> {
    let f = "/srv/config/modules/factorio/factorio.nix".to_string();
    match e {
        Effect::FindBinding { .. } => vec![
            Reply::List(vec![]),
            Reply::List(vec![f.clone(), f.clone()]),
            Reply::List(vec![f, "/srv/config/other.nix".into()]),
            err(),
        ],
        Effect::RewriteBinding { .. } => vec![Reply::Flag(false), err()],
        Effect::RebootCheck => vec![Reply::Reboot(Some("systemd 258 → 259".into()))],
        Effect::ContainerRunning { .. } => vec![Reply::Flag(false)],
        _ => vec![err()],
    }
}

fn version_expect(n: &str, _occ: usize, r: &Reply) -> (&'static str, Vec<&'static str>) {
    let rollback = vec!["stop-container", "zfs-rollback", "revert", "switch-back"];
    match (n, r) {
        ("acquire-rebuild-lock", _) => ("failed/waiting", vec![]),
        ("rewrite-binding", Reply::Err(_)) => ("died/writing", vec![]),
        ("find-binding" | "rewrite-binding", _) => ("failed/writing", vec![]),
        ("commit", _) => ("failed/committing", vec![]),
        ("build", _) => ("failed/building", vec!["revert"]),
        ("reboot-check", _) => ("done/reboot-required", vec!["revert"]),
        ("snapshot", _) => ("failed/snapshotting", vec!["revert"]),
        ("switch", _) => (
            "done/complete",
            vec!["switch", "run-verifier", "prune-snapshots", "push"],
        ),
        ("run-verifier", _) => ("failed/verifying", rollback),
        ("prune-snapshots", _) => ("done/complete", vec!["push"]),
        ("push", _) => ("done/complete", vec![]),
        other => panic!("no expectation for {other:?}"),
    }
}

#[test]
fn version_update_matrix() {
    let make = || {
        VersionUpdate::new(
            version_request("2.0.73"),
            &version_pins(true, true),
            site(),
            "20261217T101500Z".into(),
            ere_digits,
        )
    };
    let runs = matrix(
        &make,
        &version_script,
        &version_failures,
        &version_expect,
        (
            "done/complete",
            &[
                "acquire-rebuild-lock",
                "find-binding",
                "rewrite-binding",
                "commit",
                "build",
                "reboot-check",
                "snapshot",
                "switch",
                "run-verifier",
                "prune-snapshots",
                "push",
            ],
        ),
    );
    assert!(runs > 100, "{runs}");
}

#[test]
fn version_without_dataset_or_verifier() {
    let make = || {
        VersionUpdate::new(
            version_request("2.0.73"),
            &version_pins(false, false),
            site(),
            "t".into(),
            ere_digits,
        )
    };
    let failures = |e: &Effect| match e {
        Effect::ContainerRunning { .. } => vec![Reply::Flag(false)],
        Effect::Switch { .. } | Effect::Build => vec![err()],
        _ => vec![],
    };
    let expect = |n: &str, _: usize, _: &Reply| match n {
        "build" => ("failed/building", vec!["revert"]),
        "switch" => ("done/complete", vec!["switch", "container-running", "push"]),
        "container-running" => (
            "failed/verifying",
            vec!["stop-container", "revert", "switch-back"],
        ),
        other => panic!("{other}"),
    };
    matrix(
        &make,
        &version_script,
        &failures,
        &expect,
        (
            "done/complete",
            &[
                "acquire-rebuild-lock",
                "find-binding",
                "rewrite-binding",
                "commit",
                "build",
                "reboot-check",
                "switch",
                "container-running",
                "push",
            ],
        ),
    );
    let mut f = Fake::new(version_script());
    f.fail = vec![("container-running".into(), 1, Reply::Flag(false))];
    let o = drive(make(), &mut f);
    assert_eq!(
        o,
        Outcome::failed(
            Phase::Verifying,
            "factorio is not running after the switch — rolled back"
        )
    );
}

#[test]
fn version_plan_and_refusals() {
    let mut f = Fake::new(version_script());
    let mut d = Driver::start(VersionUpdate::new(
        version_request("2.0.73"),
        &version_pins(true, true),
        site(),
        "20261217T101500Z".into(),
        ere_digits,
    ));
    finish(&mut d, &mut f);
    let names = f.names();
    let at = |n: &str| f.log[names.iter().position(|x| x == n).unwrap()].clone();
    assert_eq!(
        at("snapshot"),
        Effect::Snapshot {
            name: "tank/factorio@daedalus-pre-factorio-20261217T101500Z".into()
        }
    );
    assert_eq!(
        at("commit"),
        Effect::Commit {
            repo: Repo::Config,
            paths: vec!["/srv/config/modules/factorio/factorio.nix".into()],
            message: vec![
                "versions: factorio: version 2.0.72 → 2.0.73".into(),
                "Applied from daedalus by alice.".into()
            ],
        }
    );
    assert_eq!(
        at("run-verifier"),
        Effect::RunVerifier {
            verifier: "/nix/store/x-factorio-verify".into(),
            env: vec![("NEW_VERSION".into(), "2.0.73".into())]
        }
    );
    assert!(!d.machine().rolled_back() && d.machine().snapshot().ends_with("Z"));

    let refuse = |req: version::Request| match VersionUpdate::new(
        req,
        &version_pins(true, true),
        site(),
        "t".into(),
        ere_digits,
    )
    .next()
    {
        Next::Finish(o) => sp(&o) + ": " + &status_line(Some(&o), Phase::Validating).2,
        n => panic!("{n:?}"),
    };
    assert_eq!(refuse(version_request("2.0.72")), "done/no-change: ");
    assert_eq!(
        refuse(version_request("2.0")),
        "failed/validating: '2.0' is not a valid version for factorio"
    );
    let mut r = version_request("2.0.73");
    r.values.insert("build".into(), "1".into());
    assert_eq!(
        refuse(r),
        "failed/validating: 'factorio' has no field named: build"
    );
    let mut r = version_request("2.0.73");
    r.target = "Factorio".into();
    assert_eq!(
        refuse(r),
        "failed/validating: no well-formed target named in the request"
    );
    assert_eq!(
        version::check(&version_request("2.0 73")),
        Err("version = 2.0 73 is not a valid pin".into())
    );
}

// ── the engine ────────────────────────────────────────────────────────────

const URL: &str = "https://daedalus-app.example.org/api/health";

fn engine_facts() -> engine::Facts {
    engine::Facts {
        lock_exists: true,
        lock_clean: true,
        node: Some(engine::InputNode {
            rev: "a".repeat(40),
            kind: "git".into(),
            url: "file:///srv/projects/daedalus".into(),
            reference: None,
            clone_is_git: true,
        }),
        follow: engine::Follow::Main,
    }
}

fn engine_script() -> Script {
    Box::new(|e| match e {
        Effect::InspectEngineInput => Reply::Engine(engine_facts()),
        Effect::CloneBranch { .. } => Reply::Text("main".into()),
        Effect::Ahead { .. } => Reply::Text("0".into()),
        Effect::FlakeUpdate { .. } => Reply::Locked(engine::Locked {
            rev: "b".repeat(40),
            lock_changed: true,
            release: None,
        }),
        Effect::Commit {
            repo: Repo::Config, ..
        } => Reply::Sha("1234567".into()),
        Effect::RebootCheck => Reply::Reboot(None),
        Effect::Watchdog(_) => Reply::Watch(engine::Report::Healthy),
        Effect::Probe { .. } => Reply::Text("200".into()),
        // The Claude Code pin's half.
        Effect::InspectClaude => Reply::Claude(claude::Facts {
            node: Some(claude::InputNode {
                kind: "git".into(),
                url: "file:///srv/projects/daedalus".into(),
                reference: None,
            }),
            clone_is_git: true,
            manifest: Some(claude::Manifest {
                version: "2.1.89".into(),
                binary: "claude.zst".into(),
            }),
            branch: "main".into(),
            manifest_clean: true,
        }),
        Effect::LatestRelease => Reply::Text("2.1.90\n".into()),
        Effect::FetchManifest { .. } => Reply::Release(claude::Release {
            version: "2.1.90".into(),
            binary: "claude.zst".into(),
        }),
        Effect::KeyFingerprints => Reply::List(vec!["0000".into(), claude::RELEASE_FPR.into()]),
        Effect::ReadManifestVersion => Reply::Text("2.1.89".into()),
        Effect::Commit {
            repo: Repo::Engine, ..
        } => Reply::Sha("f".repeat(40)),
        Effect::HeadIs { .. } => Reply::Flag(true),
        _ => Reply::Ok,
    })
}

fn engine_failures(e: &Effect) -> Vec<Reply> {
    match e {
        Effect::CloneBranch { .. } => vec![Reply::Text("dev".into()), Reply::Text(String::new())],
        Effect::Ahead { .. } => vec![Reply::Text("2".into()), Reply::Text("?".into())],
        Effect::FlakeUpdate { .. } => vec![
            err(),
            Reply::Locked(engine::Locked {
                rev: "b".repeat(40),
                lock_changed: false,
                release: None,
            }),
            Reply::Locked(engine::Locked {
                rev: "a".repeat(40),
                lock_changed: true,
                release: None,
            }),
        ],
        Effect::RebootCheck => vec![Reply::Reboot(Some("initrd changed".into()))],
        Effect::Watchdog(_) => vec![
            Reply::Watch(engine::Report::SwitchFailed("unit x failed".into())),
            Reply::Watch(engine::Report::Unhealthy("502".into())),
            Reply::Watch(engine::Report::Unhealthy(String::new())),
        ],
        Effect::InspectEngineInput => vec![
            err(),
            Reply::Engine(engine::Facts {
                lock_clean: false,
                ..engine_facts()
            }),
        ],
        // Pin half.
        Effect::LatestRelease => vec![
            err(),
            Reply::Text("garbage".into()),
            Reply::Text("2.1.89".into()),
        ],
        Effect::FetchManifest { .. } => vec![
            err(),
            Reply::Release(claude::Release {
                version: "2.1.90".into(),
                binary: "claude".into(),
            }),
            Reply::Release(claude::Release {
                version: "2.1.91".into(),
                binary: "claude.zst".into(),
            }),
        ],
        Effect::KeyFingerprints => vec![Reply::List(vec!["0000".into()])],
        Effect::ReadManifestVersion => vec![Reply::Text("2.1.95".into())],
        Effect::InspectClaude => vec![err()],
        _ => vec![err()],
    }
}

fn engine_expect(n: &str, _occ: usize, r: &Reply) -> (&'static str, Vec<&'static str>) {
    let rest = vec![
        "flake-update",
        "build",
        "commit",
        "reboot-check",
        "watchdog",
        "push",
    ];
    match (n, r) {
        ("inspect-engine-input", _) => ("failed/validating", vec![]),
        ("acquire-rebuild-lock", _) => ("failed/waiting", vec![]),
        (
            "acquire-workspace-lock" | "clone-branch" | "fetch-clone" | "ahead" | "fast-forward",
            _,
        ) => ("failed/fetching", vec![]),
        ("release-workspace-lock", _) => ("done/complete", rest),
        ("flake-update", Reply::Err(_)) => ("failed/resolving", vec!["restore-lock"]),
        ("flake-update", _) => ("done/no-change", vec!["restore-lock"]),
        ("build", _) => ("failed/building", vec!["restore-lock"]),
        ("commit", _) => ("failed/committing", vec![]),
        // The commit stands and is pushed: reverting would make the same
        // update impossible after any reboot.
        ("reboot-check", _) => ("done/reboot-required", vec!["push"]),
        ("watchdog", Reply::Watch(engine::Report::SwitchFailed(_))) => ("failed/switching", vec![]),
        ("watchdog", _) => ("failed/verifying", vec![]),
        ("push", _) => ("done/complete", vec![]),
        other => panic!("no expectation for {other:?}"),
    }
}

const ENGINE_PLAN: &[&str] = &[
    "inspect-engine-input",
    "acquire-rebuild-lock",
    "acquire-workspace-lock",
    "clone-branch",
    "fetch-clone",
    "ahead",
    "fast-forward",
    "release-workspace-lock",
    "flake-update",
    "build",
    "commit",
    "reboot-check",
    "watchdog",
    "push",
];

fn engine_make() -> EngineUpdate {
    EngineUpdate::new(
        engine::Request {
            actor: "alice".into(),
        },
        site(),
        URL.into(),
    )
}

#[test]
fn engine_update_matrix() {
    let runs = matrix(
        &engine_make,
        &engine_script,
        &engine_failures,
        &engine_expect,
        ("done/complete", ENGINE_PLAN),
    );
    assert!(runs > 100, "{runs}");
}

#[test]
fn engine_failed_committed_build_never_activates() {
    let mut f = Fake::new(engine_script());
    f.fail = vec![("reboot-check".into(), 1, Reply::Err("build".into()))];
    let outcome = drive(engine_make(), &mut f);
    assert!(matches!(
        outcome,
        Outcome::Failed {
            phase: Phase::Building,
            ..
        }
    ));
    assert_eq!(
        f.log.last(),
        Some(&Effect::Revert {
            commit: "1234567".into()
        })
    );
    assert!(!f
        .log
        .iter()
        .any(|e| matches!(e, Effect::Watchdog(_) | Effect::Push { .. })));
}

#[test]
fn engine_rollback_by_the_watchdog_is_reported() {
    let mut f = Fake::new(engine_script());
    f.fail = vec![(
        "watchdog".into(),
        1,
        Reply::Watch(engine::Report::Unhealthy("502".into())),
    )];
    assert_eq!(
        drive(engine_make(), &mut f),
        Outcome::failed(Phase::Verifying, format!("the switch succeeded but the control plane at {URL} did not answer 200 within ten minutes (last answer: 502) — reverted to {}", "a".repeat(40)))
    );
}

#[test]
fn engine_plan_and_refusals() {
    let mut f = Fake::new(engine_script());
    let mut d = Driver::start(engine_make());
    finish(&mut d, &mut f);
    let (a, b) = ("a".repeat(40), "b".repeat(40));
    assert_eq!(
        f.log[10],
        Effect::Commit {
            repo: Repo::Config,
            paths: vec!["flake.lock".into()],
            message: vec![
                "engine: daedalus aaaaaaa → bbbbbbb".into(),
                format!("flake.lock: 'daedalus' {a} → {b}"),
                "Applied from daedalus by alice.".into()
            ],
        }
    );
    assert_eq!(
        f.log[12],
        Effect::Watchdog(engine::Watch {
            url: URL.into(),
            commit: "1234567".into(),
            from: a.clone(),
            probes: 120
        })
    );
    assert_eq!(
        (d.machine().from(), d.machine().to()),
        (a.as_str(), b.as_str())
    );
    // A github: input has no clone to move.
    let mut f = Fake::new(Box::new(|e| match e {
        Effect::InspectEngineInput => Reply::Engine(engine::Facts {
            node: Some(engine::InputNode {
                kind: "github".into(),
                url: String::new(),
                ..engine_facts().node.unwrap()
            }),
            ..engine_facts()
        }),
        other => engine_script()(other),
    }));
    drive(engine_make(), &mut f);
    assert_eq!(
        f.names()[..3],
        [
            "inspect-engine-input",
            "acquire-rebuild-lock",
            "flake-update"
        ]
    );
    // Following releases: the same steps, and the commit names the release.
    let released = || engine::Facts {
        follow: engine::Follow::Releases,
        node: Some(engine::InputNode {
            kind: "github".into(),
            url: String::new(),
            ..engine_facts().node.unwrap()
        }),
        ..engine_facts()
    };
    let mut f = Fake::new(Box::new(move |e| match e {
        Effect::InspectEngineInput => Reply::Engine(released()),
        Effect::FlakeUpdate { .. } => Reply::Locked(engine::Locked {
            rev: "b".repeat(40),
            lock_changed: true,
            release: Some("agent-v0.47.0".into()),
        }),
        other => engine_script()(other),
    }));
    drive(engine_make(), &mut f);
    let subject = f.log.iter().find_map(|e| match e {
        Effect::Commit { message, .. } => Some(message[0].clone()),
        _ => None,
    });
    assert_eq!(
        subject.as_deref(),
        Some("engine: daedalus aaaaaaa → agent-v0.47.0")
    );
    // The validation sentences.
    let validate = |facts: engine::Facts| {
        let mut f = Fake::new(Box::new(move |_| Reply::Engine(facts.clone())));
        drive(engine_make(), &mut f)
    };
    let failed = |e: &str| Outcome::failed(Phase::Validating, e);
    assert_eq!(
        validate(engine::Facts {
            lock_exists: false,
            ..engine_facts()
        }),
        failed("/srv/config has no flake.lock")
    );
    assert_eq!(
        validate(engine::Facts {
            node: None,
            ..engine_facts()
        }),
        failed("flake.lock in /srv/config has no 'daedalus' input")
    );
    let node = engine_facts().node.unwrap();
    assert_eq!(
        validate(engine::Facts {
            node: Some(engine::InputNode {
                rev: String::new(),
                ..node.clone()
            }),
            ..engine_facts()
        }),
        failed("the 'daedalus' input is not locked to a rev")
    );
    assert_eq!(
        validate(engine::Facts { node: Some(engine::InputNode { url: "https://x/y".into(), ..node.clone() }), ..engine_facts() }),
        failed("the 'daedalus' input is a git url this agent does not fast-forward (https://x/y); only a local clone (file://) or a github: input")
    );
    assert_eq!(
        validate(engine::Facts { node: Some(engine::InputNode { kind: "path".into(), ..node }), ..engine_facts() }),
        failed("the 'daedalus' input is of type 'path'; this agent moves a git+file clone or a github: input")
    );
    // A repository of one's own holds commits, not releases: never guessed at.
    assert!(matches!(
        validate(engine::Facts { follow: engine::Follow::Releases, ..engine_facts() }),
        Outcome::Failed { phase: Phase::Validating, error } if error.starts_with("this server follows releases")
    ));
    let mut over = site();
    over.engine_override = true;
    assert_eq!(engine::check(&over).unwrap_err(), "clear the engine override first — the running system is built from the engine clone, not from the pinned engine");
}

#[test]
fn watchdog_matrix() {
    let watch = || {
        Watchdog::new(engine::Watch {
            url: URL.into(),
            commit: "1234567".into(),
            from: "a".into(),
            probes: 120,
        })
    };
    let failures = |e: &Effect| match e {
        Effect::Probe { .. } => vec![Reply::Text("502".into()), err()],
        _ => vec![err()],
    };
    let expect = |n: &str, _: usize, _: &Reply| match n {
        "switch" => ("done/complete", vec!["switch", "probe"]),
        "probe" => ("done/complete", vec!["probe"]),
        other => panic!("{other}"),
    };
    matrix(
        &watch,
        &engine_script,
        &failures,
        &expect,
        ("done/complete", &["switch", "probe"]),
    );
    // Both switches fail: revert, switch back.
    let mut f = Fake::new(engine_script());
    f.fail = vec![
        ("switch".into(), 1, err()),
        ("switch".into(), 2, Reply::Err("tail".into())),
    ];
    let mut d = Driver::start(watch());
    finish(&mut d, &mut f);
    assert_eq!(
        d.machine().report(),
        Some(engine::Report::SwitchFailed("tail".into()))
    );
    assert_eq!(f.names(), ["switch", "switch", "revert", "switch-back"]);
    // Never 200: 120 probes, then revert and switch back.
    let mut f = Fake::new(Box::new(|e| match e {
        Effect::Probe { attempt, .. } if *attempt == 120 => Reply::Text("503".into()),
        Effect::Probe { .. } => Reply::Text(String::new()),
        _ => Reply::Ok,
    }));
    let mut d = Driver::start(watch());
    finish(&mut d, &mut f);
    assert_eq!(
        d.machine().report(),
        Some(engine::Report::Unhealthy("503".into()))
    );
    assert_eq!(f.names().iter().filter(|n| *n == "probe").count(), 120);
    assert_eq!(f.names()[121..], ["revert", "switch-back"]);
}

// ── Claude Code ───────────────────────────────────────────────────────────

fn claude_make() -> ClaudePin {
    ClaudePin::new(
        claude::Request {
            actor: "alice".into(),
        },
        site(),
    )
}

const PIN_PLAN: &[&str] = &[
    "inspect-claude",
    "latest-release",
    "fetch-manifest",
    "fetch-signature",
    "fetch-key",
    "import-key",
    "key-fingerprints",
    "verify-signature",
    "acquire-workspace-lock",
    "fetch-clone",
    "ahead",
    "fast-forward",
    "read-manifest-version",
    "write-manifest",
    "commit",
    "push",
];

fn claude_expect(n: &str, _occ: usize, r: &Reply) -> (&'static str, Vec<&'static str>) {
    match (n, r) {
        ("inspect-claude", _) => ("failed/validating", vec![]),
        ("latest-release", Reply::Text(v)) if v == "2.1.89" => ("done/no-change", vec![]),
        // A manifest of the wrong shape is caught after the key is fetched, as
        // the verb checks it (claude-code-update.sh: fetch three, then compare).
        ("fetch-manifest", Reply::Release(_)) => {
            ("failed/resolving", vec!["fetch-signature", "fetch-key"])
        }
        ("latest-release" | "fetch-manifest" | "fetch-signature" | "fetch-key", _) => {
            ("failed/resolving", vec![])
        }
        ("import-key" | "key-fingerprints" | "verify-signature", _) => ("failed/verifying", vec![]),
        (
            "acquire-workspace-lock"
            | "fetch-clone"
            | "ahead"
            | "fast-forward"
            | "read-manifest-version",
            _,
        ) => ("failed/committing", vec![]),
        ("write-manifest" | "commit", _) => ("failed/committing", vec!["restore-manifest"]),
        ("push", _) => (
            "failed/committing",
            vec!["head-is", "undo-commit", "restore-manifest"],
        ),
        other => panic!("no expectation for {other:?}"),
    }
}

#[test]
fn claude_code_update_matrix() {
    let runs = matrix(
        &claude_make,
        &engine_script,
        &engine_failures,
        &claude_expect,
        ("done/complete", PIN_PLAN),
    );
    assert!(runs > 100, "{runs}");
}

#[test]
fn claude_code_plan_and_push_refusal() {
    let mut f = Fake::new(engine_script());
    let mut d = Driver::start(claude_make());
    finish(&mut d, &mut f);
    assert_eq!(
        f.log[14],
        Effect::Commit {
            repo: Repo::Engine,
            paths: vec![claude::MANIFEST_REL.into()],
            message: vec![
                "claude-code: pin 2.1.89 → 2.1.90".into(),
                format!("The release manifest for 2.1.90, signature-verified against\n{} before it was written.", claude::RELEASE_FPR),
                "Pinned from daedalus by alice.".into()
            ],
        }
    );
    assert_eq!(
        f.log[15],
        Effect::Push {
            repo: Repo::Engine,
            branch: Some("main".into())
        }
    );
    assert_eq!(d.machine().commit().as_deref(), Some("fffffff"));
    // A refused push whose commit is no longer HEAD is left alone.
    let mut f = Fake::new(engine_script());
    f.fail = vec![
        ("push".into(), 1, Reply::Err("rejected".into())),
        ("head-is".into(), 1, Reply::Flag(false)),
    ];
    let o = drive(claude_make(), &mut f);
    assert_eq!(o, Outcome::failed(Phase::Committing, "could not push main to origin — rejected. The pin commit fffffff is still in /srv/projects/daedalus (HEAD moved under this run, so it was left alone) — push or drop it by hand."));
    assert_eq!(f.names()[15..], ["push", "head-is"]);
    let mut f = Fake::new(engine_script());
    f.fail = vec![("push".into(), 1, Reply::Err("rejected".into()))];
    let o = drive(claude_make(), &mut f);
    assert_eq!(o, Outcome::failed(Phase::Committing, "could not push main to origin — rejected. The pin commit was undone; nothing is pinned and nothing else in /srv/projects/daedalus was touched."));
    // The flow: an engine update running refuses the pin.
    assert_eq!(
        claude::check(&site(), Some("building")).unwrap_err(),
        "an engine update is already running (building) — this pin ends by asking for one, so wait for it to finish"
    );
}

// ── the log ───────────────────────────────────────────────────────────────

#[test]
fn a_line_that_cannot_be_kept_interrupts_the_run() {
    let make = || {
        ImageUpdate::new(
            image_request("immich", Some("v1.1.0")),
            image_pins(),
            site(),
        )
    };
    let mut clean = Fake::new(image_script());
    drive(make(), &mut clean);
    let lines = clean.lines.len();
    assert_eq!(lines, clean.log.len() * 2);
    for refuse in 0..lines {
        let mut f = Fake::new(image_script());
        f.refuse_line = Some(refuse);
        let mut d = Driver::start(make());
        while d.step(&mut f).is_none() {}
        assert_eq!(d.step(&mut f), Some(Progress::Interrupted));
        assert_eq!(f.lines, clean.lines[..refuse]);
        // A start that was not kept is an effect that was not asked for.
        assert_eq!(f.log.len(), refuse.div_ceil(2), "line {refuse}");
    }
}

#[test]
fn status_reads_like_the_verbs() {
    let o = Outcome::failed(Phase::Building, "eval error");
    assert_eq!(
        status_line(Some(&o), Phase::Validating),
        ("failed".into(), "building".into(), "eval error".into())
    );
    assert_eq!(
        status_line(None, Phase::RollingBack),
        ("running".into(), "rolling-back".into(), String::new())
    );
}

#[test]
fn the_live_registry_reads() {
    // The registry nix renders: a hand-moved base has nulls.
    let pins: Pins = serde_json::from_str(
        r#"{"app-node":{"ceremony":null,"containers":["app"],"digest":"sha256:d1","label":null,"local":true,"lockstep":[],"pinnedIn":{"path":"Dockerfile","repo":"engine"},"repo":"docker.io/library/node","tag":"26-slim","updatable":false},
            "x":{"ceremony":null,"digest":null,"label":null,"majorCeremony":null,"repo":null,"tag":null,"updatable":false,"local":true,"pinnedIn":{"path":"x.nix","repo":"config"}}}"#,
    )
    .unwrap();
    assert_eq!(pins["app-node"].label, "");
    assert_eq!(pins["x"].digest, "");
}

/// host-scripts/test.sh holds `commit_actor` to the same table.
#[test]
fn a_commit_names_who_asked_in_one_line_and_never_an_address() {
    for (actor, named) in [
        ("alice", "alice"),
        ("daedalus", "daedalus"),
        ("node:Kitchen iPad", "Kitchen iPad (device)"),
        ("mcp:laptop", "laptop (MCP)"),
        ("mcp:a: b", "a: b (MCP)"),
        ("mcp:me@example.org", "me (MCP)"),
        ("mcp:x\nApply: 9", "x Apply: 9 (MCP)"),
        ("node:", "unnamed (device)"),
        ("@example.org", "unnamed"),
    ] {
        assert_eq!(crate::asked_by(actor), named, "{actor:?}");
    }
}
