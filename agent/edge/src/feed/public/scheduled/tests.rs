use super::*;
use crate::feed::{source, STALE};
use std::sync::atomic::{AtomicUsize, Ordering};

fn sandbox(test: impl FnOnce(&Path)) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!(
        "feed-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&root).unwrap();
    test(&root);
    fs::remove_dir_all(root).unwrap();
}

fn page(s: &Source, _: u8) -> Result<Page, Failure> {
    s.decode(b"[]".as_slice(), false)
}

fn cached(root: &Path, id: &str, now: u64) -> Result<Snapshot, Failure> {
    read(
        root,
        &source(id).unwrap(),
        || now,
        |_, _| panic!("unexpected request"),
    )
    .map(|(snapshot, _)| snapshot)
}

#[test]
fn reopens_aliases_and_shares_reset_across_sources_only_inside_one_provider() {
    sandbox(|root| {
        let immich = source("immich").unwrap();
        read(
            root,
            &immich,
            || 0,
            |s, n| {
                Ok(Page {
                    backoff: Some(700),
                    ..page(s, n)?
                })
            },
        )
        .unwrap();
        let alias = "immich-machine-learning";
        assert_eq!(cached(root, alias, FRESH - 1).unwrap().age, FRESH - 1);
        assert_eq!(
            cached(root, alias, FRESH).unwrap().failed_refresh,
            Some(Failure::Quota(700 - FRESH))
        );
        assert!(matches!(cached(root, "alloy", 699), Err(Failure::Quota(1))));
        read(root, &source("garage").unwrap(), || 699, page).unwrap();
        read(root, &immich, || 700, page).unwrap();
        let failed = read(root, &immich, || 1000, |_, _| Err(Failure::Quota(7000))).unwrap();
        assert_eq!(failed.0.age, 300);
        assert_eq!(failed.1, 7000);
        assert_eq!(
            cached(root, alias, 1001).unwrap().failed_refresh,
            Some(Failure::Quota(6999))
        );
        assert!(matches!(
            cached(root, alias, 701 + STALE),
            Err(Failure::Quota(_))
        ));
    });
}

#[test]
fn reservation_is_visible_before_dispatch_and_concurrency_is_bounded() {
    sandbox(|root| {
        let source = source("loki").unwrap();
        read(
            root,
            &source,
            || 20,
            |s, n| {
                let j = load::<Journal>(&root.join("github.json"), JOURNAL_BYTES)
                    .unwrap()
                    .unwrap();
                assert_eq!(j.budget.requests.len(), usize::from(n));
                assert!(matches!(
                    cached(root, "alloy", 20),
                    Err(Failure::Unavailable)
                ));
                Ok(Page {
                    more: n == 1,
                    ..page(s, n)?
                })
            },
        )
        .unwrap();
        let j = load::<Journal>(&root.join("github.json"), JOURNAL_BYTES)
            .unwrap()
            .unwrap();
        assert_eq!(j.budget.requests.len(), 2);
        assert!(matches!(
            cached(root, "alloy", 19),
            Err(Failure::Unavailable)
        ));
        assert!(matches!(
            read(root, &source, || 201, |_, _| Err(Failure::Revoked)),
            Err(Failure::Revoked)
        ));
        let (view, next) = read(root, &source, || 202, page).unwrap();
        assert!(view.failed_refresh.is_none());
        assert_eq!(next, FRESH);
    });
}

#[test]
fn journal_is_mandatory_and_never_reset_on_corruption() {
    sandbox(|root| {
        assert!(matches!(
            cached(&root.join("absent"), "alloy", 10),
            Err(Failure::Unavailable)
        ));
        for bad in [b"{}".to_vec(), vec![0; JOURNAL_BYTES + 1]] {
            fs::write(root.join("github.json"), bad).unwrap();
            assert!(matches!(
                cached(root, "alloy", 10),
                Err(Failure::Unavailable)
            ));
        }
    });
}

#[test]
fn independent_readers_share_hourly_ceiling_even_after_cache_eviction() {
    sandbox(|root| {
        let sources: Vec<_> = crate::feed::catalog::inventory()
            .unwrap()
            .into_values()
            .filter(|s| s.repo != GARAGE && s.branch.is_none())
            .map(|s| (s.repo.clone(), s))
            .collect::<std::collections::BTreeMap<_, _>>()
            .into_values()
            .collect();
        for source in &sources[..HOURLY_REQUESTS] {
            read(root, source, || 0, page).unwrap();
        }
        assert_eq!(fs::read_dir(root).unwrap().count(), MAX_COMPONENTS + 2);
        assert!(matches!(
            read(root, &sources[0], || 3599, |_, _| panic!()),
            Err(Failure::Quota(1))
        ));
        read(root, &sources[0], || 3600, page).unwrap();
    });
}

#[test]
fn another_process_observes_the_cache_and_the_provider_pause() {
    const CHILD: &str = "DAEDALUS_FEED_TEST_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let root = Path::new(".");
        let (view, next) = read(
            root,
            &source("immich-machine-learning").unwrap(),
            || 47,
            |_, _| panic!(),
        )
        .unwrap();
        assert_eq!((view.age, next), (7, 593));
        assert_eq!(view.page.releases[0].tag_name, "v3.0.0");
        assert!(matches!(cached(root, "loki", 47), Err(Failure::Quota(593))));
        println!("shared state verified");
        return;
    }
    sandbox(|root| {
        read(
            root,
            &source("immich").unwrap(),
            || 40,
            |s, _| {
                let raw = serde_json::json!([{
                    "tag_name":"v3.0.0", "draft":false, "prerelease":false,
                    "html_url": format!("https://github.com/{}/releases/tag/v3.0.0", s.repo)
                }]);
                Ok(Page {
                    backoff: Some(600),
                    ..s.decode(raw.to_string().as_bytes(), false)?
                })
            },
        )
        .unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "another_process_observes_the_cache_and_the_provider_pause",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .current_dir(root)
            .output()
            .unwrap();
        assert!(child.status.success(), "{child:?}");
        assert!(String::from_utf8_lossy(&child.stdout).contains("shared state verified"));
    });
}
