use super::*;

fn pin() -> ProviderPin {
    ProviderPin {
        version: "v2.338.2".into(),
        url: format!("{RUNNER_RELEASES}v2.338.2/actions-runner-osx-arm64-2.338.2.tar.gz"),
        size: 128_748_638,
        sha256: "25a065af409ffa317ab4d5a3b614dd15fc9c40f2172bc1b35a1b1258e919a388".into(),
    }
}

fn account() -> Account {
    Account {
        uid: 501,
        gid: 20,
        name: "santiago".into(),
        home: "/Users/santiago".into(),
    }
}

fn ready(hub: &RunnersHub) {
    let mut h = hub.0.lock_ok();
    h.release.pin = Some(pin());
    h.release.phase = ReleasePhase::Ready;
    h.release.archive = Some("/cache/actions-runner.tar.gz".into());
}

#[test]
fn a_pin_is_one_archive_of_githubs_runner_releases() {
    assert_eq!(check_pin(&pin()), Ok(()));
    assert_eq!(pin_file(&pin()), "actions-runner-osx-arm64-2.338.2.tar.gz");
    assert!(pin_digest(&pin()).is_some());

    let other_host = ProviderPin {
        url: "https://example.com/actions/runner/releases/download/v2.338.2/actions-runner-osx-arm64-2.338.2.tar.gz".into(),
        ..pin()
    };
    assert!(check_pin(&other_host).unwrap_err().contains("alone"));
    let other_tag = ProviderPin {
        version: "v2.338.1".into(),
        ..pin()
    };
    assert!(check_pin(&other_tag)
        .unwrap_err()
        .contains("release v2.338.2's"));
    let not_a_runner = ProviderPin {
        url: format!("{RUNNER_RELEASES}v2.338.2/install.sh"),
        ..pin()
    };
    assert!(check_pin(&not_a_runner).is_err());
    let nested = ProviderPin {
        url: format!("{RUNNER_RELEASES}v2.338.2/../actions-runner-x.tar.gz"),
        ..pin()
    };
    assert!(check_pin(&nested).is_err());
    assert!(check_pin(&ProviderPin { size: 0, ..pin() }).is_err());
    assert!(check_pin(&ProviderPin {
        size: MAX_ARCHIVE + 1,
        ..pin()
    })
    .is_err());
    assert!(check_pin(&ProviderPin {
        sha256: "abc".into(),
        ..pin()
    })
    .is_err());
}

#[test]
fn a_name_is_a_token_that_can_name_a_directory() {
    for ok in ["daedalus-mac-0123abcd", "a", "A.b_c-9"] {
        assert_eq!(check_name(ok), Ok(()), "{ok}");
    }
    for bad in [
        "",
        ".hidden",
        "_tool",
        "a/b",
        "a b",
        "a..b",
        "ñ",
        &"x".repeat(65),
    ] {
        assert!(check_name(bad).is_err(), "{bad}");
    }
}

#[test]
fn the_start_parameters_are_exact_and_never_print_the_config() {
    let p: RunnerStartParams =
        serde_json::from_str(r#"{"name":"daedalus-mac-1","jitconfig":"eyJhIjoiYiJ9"}"#).unwrap();
    assert_eq!(p.check(), Ok(()));
    let shown = format!("{p:?}");
    assert!(
        shown.contains("daedalus-mac-1") && !shown.contains("eyJ"),
        "{shown}"
    );

    assert!(serde_json::from_str::<RunnerStartParams>(
        r#"{"name":"a","jitconfig":"eyJh","workdir":"/"}"#
    )
    .is_err());
    for bad in ["", "not base64!", &"A".repeat(MAX_JITCONFIG + 1)] {
        let p = RunnerStartParams {
            name: "a".into(),
            repo: String::new(),
            jitconfig: bad.to_string(),
        };
        assert!(p.check().is_err());
    }
    assert!(serde_json::from_str::<RunnerStopParams>(r#"{"name":"a","force":true}"#).is_err());
}

#[test]
fn a_slot_is_claimed_once_per_name_and_freed_when_the_run_ends() {
    let hub = RunnersHub::default();
    assert!(matches!(
        hub.claim("one", "me/app", &account(), 1),
        Err(Refused::Unavailable(m)) if m.contains("pinned no runner release")
    ));
    ready(&hub);
    assert_eq!(
        hub.claim("one", "me/app", &account(), 1),
        Ok(PathBuf::from("/cache/actions-runner.tar.gz"))
    );
    assert!(matches!(
        hub.claim("one", "me/app", &account(), 2),
        Err(Refused::Unavailable(m)) if m.contains("already running")
    ));
    assert!(matches!(
        hub.claim("two", "me/app", &account(), 1),
        Err(Refused::Busy(_))
    ));
    assert!(hub.claim("two", "me/app", &account(), 2).is_ok());

    hub.started("one");
    assert!(hub.ask_stop("one"));
    assert!(!hub.ask_stop("nobody"));
    hub.end(
        "one",
        RunPhase::Stopped,
        "stopped by your home",
        None,
        vec![],
    );
    let h = hub.0.lock_ok();
    assert_eq!(h.active.len(), 1);
    assert!(h.stops.is_empty());
    assert_eq!(h.ended[0].phase, RunPhase::Stopped);
    assert_eq!(h.ended[0].version, "v2.338.2");
    assert!(h.ended[0].ended_at.is_some());
}

#[test]
fn only_the_last_runs_that_ended_are_kept() {
    let hub = RunnersHub::default();
    ready(&hub);
    for i in 0..MAX_RUNS + 3 {
        let name = format!("run-{i}");
        hub.claim(&name, "me/app", &account(), 1).unwrap();
        hub.end(
            &name,
            RunPhase::Finished,
            "the runner finished",
            Some(0),
            vec![],
        );
    }
    let h = hub.0.lock_ok();
    assert_eq!(h.ended.len(), MAX_RUNS);
    assert_eq!(h.ended[0].name, "run-3");
}

#[test]
fn a_runners_exit_says_how_it_ended() {
    assert_eq!(outcome("0").0, RunPhase::Finished);
    assert_eq!(
        outcome("1"),
        (
            RunPhase::Failed,
            "the runner exited with status 1".into(),
            Some(1)
        )
    );
    assert_eq!(outcome("signal").0, RunPhase::Failed);
    assert_eq!(outcome("never ran").2, None);
}

#[test]
fn a_log_tail_is_its_last_lines_cut_to_their_bound() {
    let text: String = (0..100).map(|i| format!("line {i}\n\n")).collect();
    let tail = tail_lines(&text);
    assert_eq!(tail.len(), MAX_LOG_LINES);
    assert_eq!(tail.last().map(String::as_str), Some("line 99"));
    let long = "x".repeat(MAX_LOG_LINE * 2);
    assert_eq!(tail_lines(&long)[0].len(), MAX_LOG_LINE);
    assert!(tail_lines("\u{1b}[0m\n")[0].starts_with("[0m"));
}

#[test]
fn what_blocks_a_start_is_said_in_order() {
    let on = RunnersPolicy {
        enabled: true,
        ..Default::default()
    };
    let who = Ok(account());
    if !os::SUPPORTED {
        let none: Result<Account, String> = Err("not on this OS".into());
        assert_eq!(
            blocked(&on, ReleasePhase::Ready, "", &none).as_deref(),
            Some("not on this OS")
        );
        return;
    }
    assert_eq!(
        blocked(&RunnersPolicy::default(), ReleasePhase::Ready, "", &who).as_deref(),
        Some("runners are off for this computer")
    );
    assert!(blocked(&on, ReleasePhase::None, "", &who)
        .unwrap()
        .contains("pinned no runner release"));
    assert!(blocked(&on, ReleasePhase::Failed, "404", &who)
        .unwrap()
        .ends_with("404"));
    assert_eq!(blocked(&on, ReleasePhase::Ready, "", &who), None);
    assert_eq!(
        blocked(
            &on,
            ReleasePhase::Ready,
            "",
            &Err("nobody is logged in".into())
        )
        .as_deref(),
        Some("nobody is logged in")
    );
}

#[test]
fn the_document_is_bounded_and_its_wire_is_pinned() {
    let report = RunnersReport {
        enabled: true,
        slots: 1,
        blocked: None,
        user: Some("santiago".into()),
        version: Some("v2.338.2".into()),
        release: ReleasePhase::Ready,
        release_message: String::new(),
        runs: vec![RunnerRun {
            name: "daedalus-mac-1".into(),
            phase: RunPhase::Running,
            message: "Listening for Jobs".into(),
            exit: None,
            version: "v2.338.2".into(),
            started_at: "2026-12-08T10:00:00Z".into(),
            ended_at: None,
            log_tail: vec!["Listening for Jobs".into()],
            ..Default::default()
        }],
    };
    assert_eq!(check(&report), Ok(()));
    assert_eq!(
        serde_json::to_string(&report).unwrap(),
        r#"{"enabled":true,"slots":1,"blocked":null,"user":"santiago","version":"v2.338.2","release":"ready","release_message":"","runs":[{"name":"daedalus-mac-1","repo":"","job":null,"step":null,"cpu_percent":null,"memory_bytes":null,"phase":"running","message":"Listening for Jobs","exit":null,"version":"v2.338.2","started_at":"2026-12-08T10:00:00Z","ended_at":null,"log_tail":["Listening for Jobs"]}]}"#
    );
    // A newer machine's words are read, not refused.
    let newer: RunnersReport = serde_json::from_str(
        r#"{"release":"verifying","runs":[{"name":"a","phase":"paused"}],"later":1}"#,
    )
    .unwrap();
    assert_eq!(newer.release, ReleasePhase::Unknown);
    assert_eq!(newer.runs[0].phase, RunPhase::Unknown);

    let mut too_many = report.clone();
    too_many.runs = vec![too_many.runs[0].clone(); MAX_RUNS + 1];
    assert!(check(&too_many).is_err());
    let mut long_line = report.clone();
    long_line.runs[0].log_tail = vec!["x".repeat(MAX_LOG_LINE + 1)];
    assert!(check(&long_line).is_err());
    let mut bad_name = report;
    bad_name.runs[0].name = "../etc".into();
    assert!(check(&bad_name).is_err());
}

#[test]
fn the_policy_is_absent_until_the_box_names_runners() {
    use crate::link::wire::Policy;
    let off = serde_json::to_value(Policy::default()).unwrap();
    assert!(off.get("runners").is_none());
    let p: Policy = serde_json::from_str(
        r#"{"runners":{"enabled":true,"pin":{"version":"v2.338.2","url":"u","size":1,"sha256":"s"}}}"#,
    )
    .unwrap();
    assert!(p.runners.enabled);
    assert_eq!(p.runners.slots(), 1);
    assert_eq!(
        RunnersPolicy {
            parallel: 9,
            ..Default::default()
        }
        .slots(),
        crate::link::wire::MAX_PARALLEL_RUNNERS
    );
}

#[test]
fn a_run_says_its_job_its_step_and_what_it_uses() {
    let lines: Vec<String> = [
        "√ Connected to GitHub",
        "2026-12-09 03:05:07Z: Listening for Jobs",
        "2026-12-09 03:05:09Z: Running job: Our Mac",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(job_of(&lines).as_deref(), Some("Our Mac"));
    assert_eq!(job_of(&lines[..2]), None);

    let worker = "[2026-12-09 03:05:10Z INFO StepsRunner] Processing step: DisplayName='Machine'\n\
                  [2026-12-09 03:05:11Z INFO StepsRunner] Processing step: DisplayName='Say 'hi''\n\
                  [2026-12-09 03:05:12Z INFO ProcessInvokerWrapper] Starting process";
    assert_eq!(step_of(worker).as_deref(), Some("Say 'hi'"));
    assert_eq!(step_of("nothing of the kind"), None);

    // Two cores busy for ten seconds; a total that fell is nothing used.
    assert_eq!(cpu_percent(1_000, 21_000, Duration::from_secs(10)), 200);
    assert_eq!(cpu_percent(21_000, 1_000, Duration::from_secs(10)), 0);

    assert!(check_repo("santree-ai/santree").is_ok());
    assert!(check_repo("").is_ok());
    assert!(check_repo("a b").is_err());
    let old: RunnerStartParams =
        serde_json::from_str(r#"{"name":"a","jitconfig":"eyJh"}"#).unwrap();
    assert_eq!(old.repo, "");
}

#[test]
fn only_a_run_with_a_job_keeps_the_machine_awake() {
    let run = |job: Option<&str>| Active {
        run: RunnerRun {
            name: "dae-mac-1".into(),
            phase: RunPhase::Running,
            job: job.map(str::to_owned),
            ..Default::default()
        },
        account: account(),
    };
    assert!(!works(&[]));
    assert!(
        !works(&[run(None)]),
        "one that waits lets the computer sleep"
    );
    assert!(works(&[run(None), run(Some("Check"))]));
}
