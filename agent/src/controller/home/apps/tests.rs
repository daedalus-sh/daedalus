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

#[test]
fn each_app_and_all_of_them_have_a_plan() {
    let ids: Vec<_> = starters().iter().map(|(s, _)| s.id.clone()).collect();
    assert_eq!(ids.len(), 3);
    let mut sets: Vec<BTreeSet<String>> = ids.iter().map(|i| [i.clone()].into()).collect();
    sets.push(ids.iter().cloned().collect());
    for set in sets {
        let plan = plan("Etc/UTC".into(), &set).unwrap();
        assert_eq!(plan.apps.keys().cloned().collect::<BTreeSet<_>>(), set);
        for (id, app) in &plan.apps {
            // It works alone: nothing it asks of a server, no secret, no name.
            assert!(app.sign_in.is_none() && app.clients.is_empty(), "{id}");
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
