use super::*;

fn site() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("first-apps-{}", crate::util::mint_id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_pick_is_kept_once_beside_what_was_there() {
    let dir = site();
    let at = dir.as_path();
    assert!(picked(at).unwrap().is_empty());
    pick(at, "myspeed").unwrap();
    let first = std::fs::read(at.join("modules.json")).unwrap();
    pick(at, "myspeed").unwrap();
    assert_eq!(std::fs::read(at.join("modules.json")).unwrap(), first);
    pick(at, "metube").unwrap();
    let ids: Vec<_> = picked(at).unwrap().into_iter().collect();
    assert_eq!(ids, ["metube", "myspeed"]);
    // Nothing that is not offered, and no path.
    for no in ["grocy", "../x", ""] {
        assert!(pick(at, no).is_err(), "{no}");
    }
    // A record cut short is not taken for "nothing was picked".
    std::fs::write(at.join("modules.json"), "{\"modules\": {").unwrap();
    assert!(picked(at).is_err() && pick(at, "metube").is_err());
    std::fs::remove_dir_all(at).unwrap();
}

fn manifest(id: &str) -> String {
    let of = |m: &&&str| m.contains(&format!("\"id\": \"{id}\""));
    MANIFESTS.iter().find(of).unwrap().to_string()
}

/// A server has Open WebUI for it, and its page is as it was.
#[test]
fn a_server_does_not_offer_the_chat() {
    assert_eq!(ids(), ["stirling-pdf", "metube", "myspeed"]);
}

#[test]
fn each_app_and_all_of_them_have_a_plan() {
    let ids: Vec<_> = starters().iter().map(|(s, _)| s.id.clone()).collect();
    assert_eq!(ids.len(), 4);
    let mut sets: Vec<BTreeSet<String>> = ids.iter().map(|i| [i.clone()].into()).collect();
    sets.push(ids.iter().cloned().collect());
    for set in sets {
        let plan = plan("Etc/UTC".into(), &set).unwrap();
        assert_eq!(plan.apps.keys().cloned().collect::<BTreeSet<_>>(), set);
        for (id, app) in &plan.apps {
            // It works alone: nothing it asks of a server, no secret but one
            // that is made there, no name.
            assert!(app.sign_in.is_none() && app.clients.is_empty(), "{id}");
            assert_eq!(app.models.is_some(), id == "chat");
            assert!(daedalus_plan::manifest::parse(id, &manifest(id)).is_ok());
            assert_eq!(app.route.as_ref().unwrap().name, format!("{id}.localhost"));
            for run in app.runs.values() {
                assert!(run.image.contains("@sha256:"), "{id}: {}", run.image);
                assert!(run.limits.as_ref().unwrap().memory_mb.is_some(), "{id}");
            }
        }
    }
}

#[test]
fn a_size_is_known_for_both_processors() {
    for (s, _) in starters() {
        for processor in ["amd64", "arm64"] {
            assert!(
                s.download.get(processor).is_some_and(|mb| *mb > 0),
                "{}",
                s.id
            );
        }
        assert!(!s.does.contains('—') && s.does.ends_with('.'), "{}", s.id);
    }
}

#[test]
fn what_fails_is_tried_later_each_time_and_never_given_up() {
    let mut tries = Tries::due();
    assert!(tries.is_due());
    let waits: Vec<_> = (0..6)
        .map(|_| {
            tries.made();
            assert!(!tries.is_due());
            (tries.next - Instant::now()).as_secs_f64().round() as u64 / 60
        })
        .collect();
    assert_eq!(waits, [1, 2, 4, 8, 15, 15]);
}

#[test]
fn a_server_says_the_same_of_its_apps() {
    let set = |ids: &[&str]| ids.iter().map(|i| i.to_string()).collect::<BTreeSet<_>>();
    let home = on_server(Server {
        wanted: set(&["metube", "myspeed"]),
        runs: set(&["metube"]),
        doing: None,
        problem: Some("It did not work".into()),
    });
    assert!(home.server && home.stops.is_none());
    let said: Vec<_> = home
        .apps
        .iter()
        .map(|a| (a.id.as_str(), a.stands, a.address.as_deref()))
        .collect();
    assert_eq!(
        said,
        [
            ("stirling-pdf", Stands::Offered, None),
            ("metube", Stands::Runs, Some("http://metube.localhost")),
            ("myspeed", Stands::Coming, None),
        ]
    );
    assert_eq!(home.apps[2].problem.as_deref(), Some("It did not work"));
    assert_eq!(home.apps[1].problem, None);
}

/// Its service cannot ask podman, and its owner could install none there.
#[test]
fn a_server_is_not_asked_for_what_nixos_brings() {
    let mut here = Here::plenty();
    here.kind = crate::node::checks::Kind::Linux;
    here.rootless = None;
    let (s, _) = &starters()[0];
    assert!(unfit(s, "It", &here, (700, 0), false).is_some());
    assert_eq!(unfit(s, "It", &here, (700, 0), true), None);
    here.disk = Some(1);
    assert!(unfit(s, "It", &here, (700, 0), true).is_some());
}

#[test]
fn each_app_can_go_to_another_computer() {
    let all = placing().unwrap();
    for id in ids() {
        assert_eq!(all.cannot(id), Vec::<String>::new(), "{id}");
        assert!(all.apps[id].asks().is_empty(), "{id}");
        let plan = all.plan(id, "studio", &[]).unwrap();
        // The same version and the same ceiling as on the computer at home.
        for run in plan.apps[id].runs.values() {
            assert!(run.image.contains("@sha256:"), "{id}: {}", run.image);
            assert!(run.limits.as_ref().unwrap().memory_mb.is_some(), "{id}");
        }
    }
}
