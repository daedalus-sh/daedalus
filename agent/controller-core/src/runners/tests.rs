use super::*;
const COMMON: &[&str] = &["self-hosted"];
const MAC: &[&str] = &["self-hosted", "macOS", "ARM64", "laptop"];
const PC: &[&str] = &["self-hosted", "Windows", "X64", "desktop"];
const REPO: &str = "org/project";
fn job(id: u64) -> Job<'static> {
    Job {
        id,
        repo: REPO,
        labels: COMMON,
        trust: Trust::Trusted,
    }
}
fn machine(node: &'static str, labels: &'static [&'static str]) -> Candidate<'static> {
    Candidate {
        node,
        labels,
        slots: 1,
        permitted: true,
        available: true,
    }
}
fn runner(state: State) -> Runner<'static> {
    Runner {
        name: "r",
        node: "a",
        repo: REPO,
        labels: MAC,
        state,
    }
}
#[test]
fn mixed_queue_preserves_the_only_machine_with_specific_labels() {
    let a = machine("a", MAC);
    let b = machine("b", PC);
    let jobs = [
        job(1),
        Job {
            labels: &["SELF-hosted", "MacOS", "arm64"],
            ..job(2)
        },
    ];
    for nodes in [[a, b], [b, a]] {
        let p = schedule(&jobs, &nodes, &[]).unwrap();
        assert_eq!(
            p.start.iter().map(|s| (s.job, s.node)).collect::<Vec<_>>(),
            [(1, "b"), (2, "a")]
        );
    }
}
#[test]
fn trust_is_repository_wide_and_case_insensitive() {
    for event in ["push", "workflow_dispatch", "schedule", "release"] {
        assert_eq!(trust(10, event, Some(10)), Trust::Trusted);
        assert_eq!(trust(10, event, Some(11)), Trust::Denied);
        assert_eq!(trust(10, event, None), Trust::Denied);
    }
    assert_eq!(trust(10, "pull_request", Some(10)), Trust::Denied);
    for denied in [Trust::Denied, Trust::Waiting] {
        let p = schedule(
            &[
                job(1),
                Job {
                    repo: "ORG/Project",
                    trust: denied,
                    ..job(2)
                },
                Job {
                    repo: "org/other",
                    ..job(3)
                },
            ],
            &[machine("a", MAC), machine("b", PC)],
            &[runner(State::Waiting)],
        )
        .unwrap();
        assert_eq!(p.stop, ["r"]);
        assert_eq!(p.start.len(), 1);
        assert_eq!((p.start[0].job, p.start[0].node), (3, "b"));
    }
}
#[test]
fn uncertain_holds_work_even_on_another_machine() {
    let nodes = [machine("a", MAC), machine("b", PC)];
    for state in [
        State::Uncertain,
        State::Busy(1),
        State::Waiting,
        State::Starting,
    ] {
        let p = schedule(&[job(1)], &nodes, &[runner(state)]).unwrap();
        assert!(p.start.is_empty());
        assert_eq!(!p.reconcile.is_empty(), state == State::Uncertain);
    }
    let p = schedule(&[job(1), job(2)], &nodes, &[runner(State::Waiting)]).unwrap();
    assert_eq!(p.start.len(), 1);
    assert_eq!(p.start[0].job, 2);
}
#[test]
fn admission_rejects_ambiguous_inventory() {
    let a = machine("a", MAC);
    let r = runner(State::Starting);
    assert!(schedule(&[job(1), job(1)], &[a], &[]).is_err());
    assert!(schedule(&[], &[a, a], &[]).is_err());
    assert!(schedule(&[], &[a], &[r, r]).is_err());
    assert!(schedule(
        &[Job {
            repo: "../project",
            ..job(1)
        }],
        &[a],
        &[]
    )
    .is_err());
    for m in [
        Candidate {
            permitted: false,
            ..a
        },
        Candidate {
            available: false,
            ..a
        },
        Candidate { slots: 0, ..a },
    ] {
        assert!(schedule(&[job(1)], &[m], &[]).unwrap().start.is_empty());
    }
    for labels in [
        &["Linux"][..],
        &["self-hosted", "bad label"],
        &["self-hosted", "windows"],
    ] {
        assert!(schedule(&[Job { labels, ..job(1) }], &[a], &[])
            .unwrap()
            .start
            .is_empty());
    }
    let jobs: Vec<_> = (1..=9).map(job).collect();
    assert_eq!(
        schedule(&jobs, &[Candidate { slots: 99, ..a }], &[])
            .unwrap()
            .start
            .len(),
        4
    );
}

#[test]
fn lost_ack_requires_a_later_report_or_away_expiration() {
    assert_eq!(missing(180, Some(180)), Missing::Reserve);
    assert_eq!(missing(200, Some(150)), Missing::Reserve);
    assert_eq!(missing(200, Some(201)), Missing::Reserve);
    assert_eq!(missing(200, Some(181)), Missing::Absent);
    assert_eq!(missing(21600, None), Missing::Reserve);
    assert_eq!(missing(21601, None), Missing::Expired);
    let held = Job {
        trust: Trust::Waiting,
        ..job(1)
    };
    let plan = schedule(&[held], &[], &[runner(State::Uncertain)]).unwrap();
    assert_eq!(plan.stop, ["r"]);
    assert_eq!(plan.reconcile, ["r"]);
    assert!(schedule(&[held], &[], &[runner(State::Busy(2))])
        .unwrap()
        .stop
        .is_empty());
}
