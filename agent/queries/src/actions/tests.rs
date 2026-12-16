use super::*;

const GRANT: Binding<'static> = Binding {
    repo: "org/app",
    installation: 7,
    generation: 1,
};
const READS: [Read; 3] = [
    Read::Runs {
        since: [2026, 12, 1],
    },
    Read::Jobs { run: 1, attempt: 2 },
    Read::Workflows,
];
fn inputs() -> [Value; 3] {
    serde_json::from_str(include_str!("exchanges.json")).unwrap()
}

#[test]
fn matches_legacy_projections_and_requires_current_authority() {
    let expected: [Value; 3] = serde_json::from_str(include_str!("expected.json")).unwrap();
    for ((read, value), want) in READS.into_iter().zip(inputs()).zip(expected) {
        let request = GRANT.request(read).unwrap();
        let data = serde_json::to_vec(&value).unwrap();
        assert_eq!(request.project(Some(GRANT), &data), Some(want));
        for authority in [
            None,
            Some(Binding {
                generation: 2,
                ..GRANT
            }),
            Some(Binding {
                installation: 8,
                ..GRANT
            }),
            Some(Binding {
                repo: "org/other",
                ..GRANT
            }),
        ] {
            assert!(request.project(authority, &data).is_none());
        }
    }
}
#[test]
fn bound_paths() {
    assert_eq!(
        GRANT.request(READS[0]).unwrap().path(),
        "/repos/org/app/actions/runs?per_page=100&created=%3E%3D2026-12-01"
    );
    assert_eq!(
        GRANT.request(READS[1]).unwrap().path(),
        "/repos/org/app/actions/runs/1/attempts/2/jobs?per_page=100"
    );
    assert_eq!(
        GRANT.request(READS[2]).unwrap().path(),
        "/repos/org/app/actions/workflows?per_page=100"
    );
    for repo in [
        "../test",
        "org/other/job",
        "org/",
        "org/%2e",
        "org/a?b",
        "org/..",
    ] {
        assert!(Binding { repo, ..GRANT }.request(Read::Workflows).is_none());
    }
    assert!(GRANT
        .request(Read::Runs {
            since: [2026, 2, 29]
        })
        .is_none());
    assert!(GRANT
        .request(Read::Runs {
            since: [2024, 2, 29]
        })
        .is_some());
    assert!(GRANT.request(Read::Jobs { run: 0, attempt: 1 }).is_none());
}
#[test]
fn reject_crossed_and_oversized_pages() {
    let [mut runs, mut jobs, mut workflows] = inputs();
    let bad = |i: usize, v: &Value| {
        GRANT
            .request(READS[i])
            .unwrap()
            .project(Some(GRANT), &serde_json::to_vec(v).unwrap())
            .is_none()
    };
    runs["workflow_runs"][0]["repository"]["full_name"] = json!("org/other");
    assert!(bad(0, &runs));
    jobs["jobs"][0]["run_attempt"] = json!(1);
    assert!(bad(1, &jobs));
    workflows["workflows"][0]["html_url"] = json!("https://example.invalid/");
    assert!(bad(2, &workflows));
    let r = GRANT.request(Read::Workflows).unwrap();
    assert!(r.project(Some(GRANT), &vec![0; LIMIT + 1]).is_none());
    let mut page = inputs()[2].clone();
    page["total_count"] = json!(2);
    page["workflows"] = json!([page["workflows"][0], page["workflows"][0]]);
    assert!(bad(2, &page));
}

#[test]
fn registered_runners_have_separate_authority_and_bounded_labels() {
    let req = GRANT.request(Read::Runners).unwrap();
    assert_eq!(req.path(), "/repos/org/app/actions/runners?per_page=100");
    let row = json!({"id":1,"name":"one","os":"linux","status":"online","extra":"discard","labels":[{"name":"X64","extra":false}]});
    let bytes = serde_json::to_vec(&json!({"total_count":2,"runners":[row]})).unwrap();
    assert_eq!(
        req.project(Some(GRANT), &bytes),
        Some(
            json!({"total_count":2,"runners":[{"name":"one","os":"linux","status":"online","busy":false,"labels":[{"name":"X64"}]}]})
        )
    );
    assert!(req.project(None, &bytes).is_none());
    assert!(req
        .project(
            Some(Binding {
                installation: 11,
                ..GRANT
            }),
            &bytes
        )
        .is_none());
    let duplicate = serde_json::to_vec(&json!({"total_count":2,"runners":[row,row]})).unwrap();
    assert!(req.project(Some(GRANT), &duplicate).is_none());
}
