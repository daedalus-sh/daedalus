use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
const ROW: &str = r#"[{"tag_name":"v1.23.0","html_url":"https://github.com/grafana/alloy/releases/tag/v1.23.0","draft":false,"prerelease":false,"body":"notes","other":"discard"}]"#;
fn good() -> Result<Page, Failure> {
    source("alloy").unwrap().decode(ROW.as_bytes(), false)
}
#[test]
fn projection() {
    let page = good().unwrap();
    assert_eq!(page.releases[0].tag_name, "v1.23.0");
    assert_eq!(page.releases[0].body.as_deref(), Some("notes"));
    for raw in [
        ROW.replace("github.com", "example.org"),
        ROW.replace("grafana/", "other/"),
        ROW.replace("tag_name", "unknown"),
        ROW.replace("tag/v1.23.0", "tag/v1.22.0"),
        ROW.replace("tag/v1.23.0", "tag/%2e%2e"),
        ROW.replace("tag/v", "tag/../v"),
        "{}".into(),
        " ".repeat(MAX_BODY + 1),
    ] {
        assert_eq!(
            source("alloy")
                .unwrap()
                .decode(raw.as_bytes(), false)
                .unwrap_err(),
            Failure::Invalid
        );
    }
    assert!(source("alloy")
        .unwrap()
        .decode(ROW.replacen("false", "true", 1).as_bytes(), true)
        .unwrap()
        .releases
        .is_empty());
    assert!(
        source("alloy")
            .unwrap()
            .decode(b"[]".as_slice(), true)
            .unwrap()
            .more
    );
}
#[test]
fn retry_and_refusal() {
    assert_eq!(
        classify(403, None, Some(0), Some(500), 100),
        Err(Failure::Quota(400))
    );
    assert_eq!(
        classify(429, Some(900), Some(0), Some(500), 100),
        Err(Failure::Quota(900))
    );
    for status in [401, 403, 404] {
        assert_eq!(classify(status, None, None, None, 0), Err(Failure::Revoked))
    }
    for status in [301, 302, 307, 308] {
        assert_eq!(classify(status, None, None, None, 0), Err(Failure::Invalid))
    }
}
#[test]
fn stale_is_marked_expired_is_absent() {
    let cache = Cache::default();
    let read = |t, reply| cache.read(|| t, || true, reply);
    assert!(read(0, good as fn() -> Result<Page, Failure>).is_ok());
    let stale = read(FRESH, || Err(Failure::Quota(5000))).unwrap();
    assert_eq!(
        (stale.age, stale.failed_refresh),
        (FRESH, Some(Failure::Quota(5000)))
    );
    assert!(read(STALE, || panic!()).unwrap().failed_refresh.is_some());
    assert!(matches!(
        read(STALE + 1, || panic!()),
        Err(Failure::Quota(_))
    ));
    assert!(read(FRESH + 5000, good).unwrap().failed_refresh.is_none());
}
#[test]
fn revoked_even_on_warm_hit_or_during_fetch() {
    let cache = Cache::default();
    let allow = AtomicBool::new(true);
    let granted = || allow.load(SeqCst);
    cache.read(|| 0, granted, good).unwrap();
    allow.store(false, SeqCst);
    assert!(matches!(
        cache.read(|| 1, granted, || panic!()),
        Err(Failure::Revoked)
    ));
    allow.store(true, SeqCst);
    assert!(matches!(
        cache.read(
            || 2,
            granted,
            || {
                allow.store(false, SeqCst);
                good()
            }
        ),
        Err(Failure::Revoked)
    ));
    assert!(cache.read(|| 3, || true, || Err(Failure::Invalid)).is_err());
    cache.read(|| 40, || true, good).unwrap();
    assert!(matches!(
        cache.read(|| 400, || true, || Err(Failure::Revoked)),
        Err(Failure::Revoked)
    ));
    assert!(cache
        .read(|| 401, || true, || Err(Failure::Unavailable))
        .is_err());
}
#[test]
fn concurrent_refresh_coalesces() {
    let cache = Cache::default();
    let calls = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..16 {
            s.spawn(|| {
                cache
                    .read(
                        || 100,
                        || true,
                        || {
                            calls.fetch_add(1, SeqCst);
                            std::thread::sleep(Duration::from_millis(10));
                            good()
                        },
                    )
                    .unwrap();
            });
        }
    });
    assert_eq!(calls.load(SeqCst), 1)
}

#[test]
fn last_allowed_response_still_obeys_reset() {
    let cache = Cache::default();
    let mut page = good().unwrap();
    page.backoff = Some(600);
    cache.read(|| 0, || true, || Ok(page)).unwrap();
    assert_eq!(
        cache
            .read(|| FRESH, || true, || panic!())
            .unwrap()
            .failed_refresh,
        Some(Failure::Quota(600 - FRESH))
    );
    assert!(cache
        .read(|| 600, || true, good)
        .unwrap()
        .failed_refresh
        .is_none())
}

#[test]
fn only_declared_components_can_select_a_destination() {
    for id in [
        "alloy",
        "grafana",
        "prometheus",
        "loki",
        "gatus",
        "healthchecks",
        "mcp-grafana",
    ] {
        let s = source(id).unwrap();
        let rule = s.rule();
        assert_eq!(rule.same_major, id == "grafana");
        assert_eq!(rule.optional_patch, id == "healthchecks");
    }
    for id in ["grafana/alloy", "../alloy", "https://example.org", ""] {
        assert!(source(id).is_err());
    }
    for repo in ["../path", "a/..", "a/b/c", "a/%2e", "/b", "a/b?query"] {
        assert!(!valid_repo(repo));
    }
}

#[test]
fn monitoring_versions_keep_the_source_tag() {
    let row = |tag| release::Release {
        version_tag: tag,
        tag,
        link: "",
        prerelease: false,
        notes: None,
    };
    let rows = [row("4.3"), row("v4.3.1"), row("5.0.0")];
    let health = source("healthchecks")
        .unwrap()
        .rule()
        .range(rows, Some("4.3.0"), false, false)
        .unwrap();
    assert_eq!(health.installed.unwrap().tag, "4.3");
    assert_eq!(health.newer.len(), 2);
    let grafana = source("grafana")
        .unwrap()
        .rule()
        .range(rows, Some("4.3.0"), false, false)
        .unwrap();
    assert!(grafana.installed.is_none());
    assert_eq!(grafana.latest_seen.unwrap().tag, "v4.3.1");
}

#[test]
fn reduced_page_is_still_partial_without_a_link_header() {
    let loki = source("loki").unwrap();
    assert_eq!(loki.page_size(), 30);
    let row = ROW[1..ROW.len() - 1].replace("grafana/alloy", "grafana/loki");
    let rows = |count| format!("[{}]", vec![row.as_str(); count].join(","));
    assert!(loki.decode(rows(30).as_bytes(), false).unwrap().more);
    assert!(loki.decode(rows(31).as_bytes(), false).is_err());
    assert!(loki.decode(io::repeat(b' '), false).is_err());
}

#[test]
fn bounded_history_keeps_order_and_respects_the_budget() {
    let source = source("loki").unwrap();
    let page = |n: u8| {
        let mut page = good().unwrap();
        page.more = n == 1;
        if n == 2 {
            page.releases[0].tag_name = "v1.22.0".into();
            page.backoff = Some(42);
        }
        Ok(page)
    };
    let both = source.window(page).unwrap();
    assert_eq!(both.releases.len(), 2);
    assert_eq!(both.releases[1].tag_name, "v1.22.0");
    assert!(!both.more);
    assert_eq!(both.backoff, Some(42));
    for failure in [
        Failure::Revoked,
        Failure::Invalid,
        Failure::Unavailable,
        Failure::Quota(30),
    ] {
        let result = source.window(|n| if n == 1 { page(n) } else { Err(failure) });
        if failure == Failure::Quota(30) {
            let partial = result.unwrap();
            assert_eq!(partial.backoff, Some(30));
            assert!(partial.more);
        } else {
            assert_eq!(result.unwrap_err(), failure);
        }
    }
    assert_eq!(source.window(|_| page(1)).unwrap_err(), Failure::Invalid);
}

#[test]
fn no_follow_up_after_short_page_full_window_or_last_allowed_request() {
    for (id, more, backoff) in [
        ("loki", false, None),
        ("alloy", true, None),
        ("loki", true, Some(90)),
    ] {
        let result = source(id)
            .unwrap()
            .window(|number| {
                assert_eq!(number, 1);
                let mut page = good()?;
                page.more = more;
                page.backoff = backoff;
                Ok(page)
            })
            .unwrap();
        assert_eq!(result.more, more);
        assert_eq!(result.backoff, backoff);
    }
}

#[test]
fn catalog_and_release_link_encoding() {
    let catalog = catalog::inventory().unwrap();
    assert_eq!(catalog.len(), 83);
    assert_eq!(catalog.values().filter(|s| s.branch.is_some()).count(), 7);
    // A box module's own prefix (`tagPrefix`) is read like the engine's formats.
    let mut boxed = catalog::inventory_with(Some(catalog::BOXED)).unwrap();
    for (id, tag) in [("n8n", "n8n@2.4.0"), ("mcp-tool", "tool@1.0.0")] {
        let s = boxed.remove(id).unwrap();
        let text = ROW
            .replace("grafana/alloy", &s.repo)
            .replace("v1.23.0", tag);
        let encoded = text.replace(
            &format!("tag/{tag}"),
            &format!("tag/{}", tag.replace('@', "%40")),
        );
        assert!(s.decode(encoded.as_bytes(), false).is_ok());
        for bad in ["%2f", "%2540", "%2e%2e", "@wrong"] {
            assert!(s
                .decode(encoded.replace("%40", bad).as_bytes(), false)
                .is_err());
        }
    }
}

#[test]
fn python_and_tag_lists_become_releases() {
    let python = source("cpython").unwrap();
    assert_eq!(python.page_url(1), catalog::PYTHON);
    let list = br#"[
        {"name":"Python 3.14.2","slug":"python-3142","release_date":"2025-12-05T00:00:00Z","pre_release":false,"is_published":true},
        {"name":"Python 3.15.0a1","slug":"python-3150a1","pre_release":true,"is_published":true},
        {"name":"Python install manager 25.0","slug":"pymanager-250","is_published":true},
        {"name":"Python 3.13.9","slug":"../x","is_published":true},
        {"name":"Python 3.12.1","slug":"python-3121","is_published":false}
    ]"#;
    let page = python.decode(list.as_slice(), false).unwrap();
    assert!(!page.more);
    let tags: Vec<_> = page.releases.iter().map(|r| r.tag_name.as_str()).collect();
    assert_eq!(tags, ["3.14.2", "3.15.0a1"]);
    assert_eq!(
        page.releases[0].html_url,
        "https://www.python.org/downloads/release/python-3142/"
    );
    assert!(page.releases[1].prerelease);
    assert!(python.decode(b"{}".as_slice(), false).is_err());

    let tagged = source("pgvector").unwrap();
    assert_eq!(
        tagged.page_url(1),
        "https://api.github.com/repos/pgvector/pgvector/tags?per_page=60&page=1"
    );
    let page = tagged
        .decode(
            br#"[{"name":"v0.8.7","commit":{"sha":"abc"}}]"#.as_slice(),
            false,
        )
        .unwrap();
    assert_eq!(
        page.releases[0].html_url,
        "https://github.com/pgvector/pgvector/releases/tag/v0.8.7"
    );
    assert!(page.releases[0].body.is_none());
    for bad in [r#"[{"name":"v 1"}]"#, r#"[{"name":"../x"}]"#, r#"[{}]"#] {
        assert!(tagged.decode(bad.as_bytes(), false).is_err());
    }

    for (pin, number) in [
        ("3.14.11-slim", "3.14.11"),
        ("v0.8.7", "0.8.7"),
        ("26.15.0", "26.15.0"),
        ("19.0-alpine", "19.0"),
        ("1.2.", "1.2"),
        ("v", "v"),
        ("7", "7"),
        ("vx1.2", "vx1.2"),
        ("2026.11.3-1", "2026.11.3"),
    ] {
        assert_eq!(super::live::release_number(pin), number);
    }

    // A postgres binding is read by the vendor query, never as a list.
    let pg = source("postgresql").unwrap();
    assert!(pg.decode(b"[]".as_slice(), false).is_err());
    assert!(pg.fetch().is_err());
}

#[test]
fn mixed_tags_use_the_correct_identity() {
    let s = source("hermes-agent").unwrap();
    let mut page = good().unwrap();
    let row = &mut page.releases[0];
    row.name = Some("Hermes Agent v0.21.4 (v2026.9.15)".into());
    row.tag_name = "v2026.9.15".into();
    assert_eq!(s.version_tag(row), Some("0.21.4"));
    assert_eq!(s.running("2026.9.15", &page.releases), Some("0.21.4"));
    assert_eq!(s.running("2026.9.1", &page.releases), None);
    let s = source("metube").unwrap();
    assert!(s.version_tag(&page.releases[0]).is_none());
    page.releases[0].tag_name = "2026.09.15".into();
    assert_eq!(s.version_tag(&page.releases[0]), Some("2026.09.15"));
}

#[test]
fn negotiate_the_same_media_types_as_the_network_loaders() {
    let url = crate::registration::endpoint("example.me").unwrap();
    assert_eq!(accept(&url), "application/rdap+json");
    assert_eq!(
        accept("https://1.1.1.1/dns-query?name=example.me&type=A"),
        "application/dns-json"
    );
    assert_eq!(accept(PYTHON), "application/json");
    assert_eq!(
        accept("https://api.github.com/repos/example/app/releases"),
        "application/vnd.github+json"
    );
    assert_eq!(accept("https://example.invalid/rdap/domain/test.me"), "*/*");
}

#[test]
fn a_renamed_repository_is_followed_once_and_only_inside_github_s_api() {
    let old = "https://api.github.com/repos/old/app/releases?per_page=60";
    let new = "https://api.github.com/repositories/42/releases?per_page=60";
    assert_eq!(moved(old, 301, Some(new)).as_deref(), Some(new));
    // Its own answer is not followed again, and nothing else is followed.
    assert_eq!(moved(new, 301, Some(new)), None);
    assert_eq!(moved(old, 200, Some(new)), None);
    assert_eq!(moved(old, 301, None), None);
    for elsewhere in [
        "https://api.github.com.example.org/repositories/42",
        "http://api.github.com/repositories/42",
        "https://github.com/new/app",
    ] {
        assert_eq!(moved(old, 301, Some(elsewhere)), None);
    }
}

#[test]
fn a_renamed_repository_s_releases_are_told_under_the_name_asked_for() {
    let alloy = source("alloy").unwrap();
    let renamed = ROW.replace(
        "https://github.com/grafana/alloy/",
        "https://github.com/new/name/",
    );
    assert_ne!(renamed, ROW);
    // From the old name's own address, another project's rows are refused.
    assert!(alloy.decode(renamed.as_bytes(), false).is_err());
    let page = alloy.decode_from(renamed.as_bytes(), false, true).unwrap();
    let same = alloy.decode(ROW.as_bytes(), false).unwrap();
    assert_eq!(page.releases[0].html_url, same.releases[0].html_url);
    let elsewhere = ROW.replace(
        "https://github.com/grafana/alloy/",
        "https://example.org/a/b/",
    );
    assert!(alloy
        .decode_from(elsewhere.as_bytes(), false, true)
        .is_err());
}
