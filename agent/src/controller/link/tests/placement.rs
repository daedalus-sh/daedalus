use super::*;
use crate::node::providers::{ProviderKind, ProviderModel, ProviderReport};
use daedalus_controller_core::placement::*;
use daedalus_store::{
    reports::{Availability, Snapshot},
    Store,
};

#[test]
fn two_providers_never_choose_the_machine_by_arrival_order() {
    let ctl = controller(Limits {
        heartbeat: cadence().heartbeat,
        ..fast()
    });
    let ids = [id(141), id(142)];
    let names = ids.each_ref().map(Identity::node_id);
    let dir = scratch("assignment");
    let mut db = Store::open(&dir.canonicalize().unwrap().join("core.sqlite")).unwrap();
    ctl.registry.set_desired(
        ids.iter()
            .map(|i| {
                let mut d = entry(i, DesiredState::Approved, wire::Policy::default());
                d.offer_lemonade = true;
                d
            })
            .collect(),
    );
    let mut connect = |i: usize| {
        let shared = node_shared();
        shared.providers.set(vec![ProviderReport {
            kind: ProviderKind::Lemonade,
            port: 13305,
            running: true,
            healthy: true,
            models: Some(vec![ProviderModel {
                id: "shared".into(),
                downloaded: true,
                ..Default::default()
            }]),
            read_at: "2026-09-28T10:00:00Z".into(),
            ..Default::default()
        }]);
        let n = spawn_node(
            target(&ctl, pin_of(&ctl.id)),
            ids[i].clone(),
            shared,
            &format!("p5-{i}"),
        );
        wait_for("provider report", 5, || {
            ctl.registry
                .providers(&names[i])
                .is_ok_and(|p| p.connected && p.providers.is_some())
        });
        let p = ctl.registry.providers(&names[i]).unwrap();
        let report = &p.providers.unwrap()[0];
        let ready = report.running
            && report.healthy
            && report
                .models
                .as_ref()
                .unwrap()
                .iter()
                .any(|m| m.id == "shared" && m.downloaded);
        db.enroll_reporter(&names[i], 1).unwrap();
        let snapshot = Snapshot {
            node: &names[i],
            enrollment: 1,
            sequence: 1,
            observed_at: 10,
            connected: p.connected,
            ready,
        };
        assert_eq!(db.ingest(&[snapshot], 10).unwrap(), 1);
        n
    };
    let b = connect(1);
    let a = connect(0);
    let offers = names.each_ref().map(|node| Offer {
        node,
        model: "shared",
        revision: 7,
        fresh: true,
        allowed: true,
        ready: db.availability(node, 1, 11, 5).unwrap() == Availability::ReportedReady,
        origin: Origin::Unknown,
    });
    let binding = Assignment {
        alias: "chat",
        node: &names[0],
        model: "shared",
        revision: 7,
        gateway: Some("gateway"),
    };
    let grant = Grant {
        assignment: binding,
        expires_at: 20,
    };
    let probe = Probe {
        active: binding,
        reachable: true,
        fresh: true,
    };
    let mut offers = [offers[1], offers[0]];
    let select = |offers: &[Offer<'_>]| matches!(resolve(binding,offers,Some(grant),Some(probe),11,false),Access::Available{provider,..} if provider==names[0]);
    assert!(select(&offers));
    assert_eq!(
        resolve(binding, &offers, Some(grant), None, 11, false),
        Access::Waiting
    );
    assert_eq!(
        resolve(binding, &offers, Some(grant), Some(probe), 11, true),
        Access::Denied
    );
    offers[1].allowed = false;
    assert!(!select(&offers));
    offers[1].allowed = true;
    // A rename changes the machine's name, never its enrolled id: the link
    // stays up under the same id and key, and the assignment, keyed by the
    // id, still resolves to A. Discovery order still has no say.
    let before = summary(&ctl, &ids[0]).unwrap();
    ctl.registry.set_desired(
        ids.iter()
            .enumerate()
            .map(|(n, i)| {
                let mut d = entry(i, DesiredState::Approved, wire::Policy::default());
                d.offer_lemonade = true;
                d.name = (n == 0).then(|| "renamed-workstation".into());
                d
            })
            .collect(),
    );
    let after = summary(&ctl, &ids[0]).unwrap();
    assert!(after.connected);
    assert_eq!(
        (&after.id, &after.fingerprint),
        (&before.id, &before.fingerprint)
    );
    assert!(select(&offers));
    assert!(select(&[offers[1], offers[0]]));
    a.stop();
    wait_for("withdrawal", 5, || {
        ctl.registry
            .providers(&names[0])
            .is_ok_and(|p| !p.connected)
    });
    offers[1].fresh = ctl.registry.providers(&names[0]).unwrap().connected;
    assert!(!select(&offers));

    // The operator moves the name to B (a new revision and grant). Then A
    // reconnects late, reporting the model again, at its old revision or
    // claiming the new one: the name stays on B, and the old binding is no
    // longer granted.
    let moved = Assignment {
        node: &names[1],
        revision: 8,
        ..binding
    };
    let moved_grant = Grant {
        assignment: moved,
        expires_at: 20,
    };
    let moved_probe = Probe {
        active: moved,
        ..probe
    };
    let on_b = |offers: &[Offer<'_>]| {
        matches!(resolve(moved, offers, Some(moved_grant), Some(moved_probe), 11, false),
            Access::Available { provider, .. } if provider == names[1])
    };
    let b_now = Offer {
        revision: 8,
        fresh: true,
        ready: true,
        ..offers[0]
    };
    assert!(on_b(&[b_now]));
    let a = spawn_node(
        target(&ctl, pin_of(&ctl.id)),
        ids[0].clone(),
        node_shared(),
        "p5-late",
    );
    wait_for("late reconnect", 5, || {
        ctl.registry.providers(&names[0]).is_ok_and(|p| p.connected)
    });
    let late = Offer {
        fresh: true,
        ready: true,
        ..offers[1]
    };
    for offers in [
        [late, b_now],
        [b_now, late],
        [
            Offer {
                revision: 8,
                ..late
            },
            b_now,
        ],
    ] {
        assert!(on_b(&offers));
    }
    assert_eq!(
        resolve(binding, &[late], Some(moved_grant), Some(probe), 11, false),
        Access::Denied
    );
    // B refuses: B is not used, and A is not used in its place.
    let refused = Offer {
        allowed: false,
        ..b_now
    };
    assert_eq!(
        resolve(
            moved,
            &[late, refused],
            Some(moved_grant),
            Some(moved_probe),
            11,
            false
        ),
        Access::Denied
    );
    a.stop();
    b.stop();
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}
