//! The card's network exercises N13–16 and N18 against a simulated
//! gateway, and the fence.
use super::*;
use daedalus_store::ownership::{
    machines::FAMILY,
    routes::{Binding, Verdict},
    Executor,
};
use serde_json::json;

const A: &str = "aaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbb";
const C: &str = "cccccccccccccccc";
const LEGACY: Fence = Fence {
    family: FAMILY,
    epoch: "external-1",
    executor: Executor::Legacy,
    generation: 1,
};

#[derive(Default)]
struct Fake {
    l: Listing,
    unreadable: bool,
    /// The next effect happens, then its answer is lost.
    lose_answer: bool,
    /// The next effect neither happens nor answers.
    hang: bool,
    reads: usize,
    sent: Vec<Effect>,
}
impl Gateway for Fake {
    fn read(&mut self, _: &str, _: &str) -> Result<Listing> {
        self.reads += 1;
        if self.unreadable {
            bail!("gateway down")
        }
        Ok(self.l.clone())
    }
    fn apply(&mut self, e: &Effect) -> Result<()> {
        self.sent.push(e.clone());
        if std::mem::take(&mut self.hang) {
            bail!("no answer")
        }
        let r = e.route.clone();
        match e.kind {
            Kind::Stage => self.l.owned.push(r),
            Kind::Verify => self.l.verified = Some(r),
            Kind::Activate => self.l.active = Some(r),
            Kind::Retire => {
                self.l.owned.retain(|o| *o != r);
                if self.l.active.as_ref() == Some(&r) {
                    self.l.active = None;
                }
                if self.l.verified.as_ref() == Some(&r) {
                    self.l.verified = None;
                }
            }
        }
        if std::mem::take(&mut self.lose_answer) {
            bail!("answer lost")
        }
        Ok(())
    }
}

fn offer(node: &str, revision: u64) -> Reported {
    Reported {
        route: Route {
            node: node.into(),
            model: "m".into(),
            revision,
        },
        fresh: true,
        allowed: true,
        ready: true,
    }
}
fn route(node: &str, revision: u64) -> Route {
    offer(node, revision).route
}

struct Dir(std::path::PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn owned(name: &str) -> (Dir, Store, Fence<'static>) {
    let dir = std::env::temp_dir().join(format!("routes-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::open(&dir.join("core.sqlite")).unwrap();
    let rows: Vec<_> = [(A, "approved"), (B, "approved"), (C, "revoked")]
        .iter()
        .map(|(id, state)| {
            json!({"id": id, "public_key": format!("k{id}"), "state": state,
                   "hostname": id, "os": "linux"})
            .as_object()
            .unwrap()
            .clone()
        })
        .collect();
    store.enroll_family(LEGACY).unwrap();
    store.pause(LEGACY).unwrap();
    let sum = store.import_machines(LEGACY, &rows).unwrap();
    let rust = store.transfer(LEGACY, Executor::Rust, &sum, &sum).unwrap();
    store.resume(rust, &sum).unwrap();
    (Dir(dir), store, rust)
}

/// An operator's move, decided against `expected`.
fn decide(
    store: &mut Store,
    f: Fence,
    key: &str,
    alias: &str,
    target: Option<&str>,
    expected: i64,
) -> Result<i64> {
    let r = Request {
        principal: "admin",
        operation: "route.bind",
        target: alias,
        key,
        intent: &[1; 32],
    };
    let Admission::New(run) = store.admit(f, r, true)? else {
        bail!("repeated")
    };
    store.begin_effect(f, run, r, true)?;
    let out = store.bind_route(f, run, alias, "gw", target.map(|n| (n, "m")), expected);
    store.observe(
        f,
        run,
        if out.is_ok() {
            Observation::Applied
        } else {
            Observation::NotApplied
        },
    )?;
    out
}

/// Turns until the writer rests; the last answer.
fn settle(store: &mut Store, f: Fence, alias: &str, gw: &mut Fake, at: &mut u32) -> Turned {
    for _ in 0..12 {
        *at += 1;
        let t = turn(store, f, alias, gw, &format!("t{at}")).unwrap();
        if !matches!(t, Turned::Applied(_) | Turned::Settled { .. }) {
            return t;
        }
    }
    panic!("no rest")
}

#[test]
fn n13_the_alias_stays_with_the_enrolled_machine() -> Result<()> {
    let (_d, mut store, f) = owned("n13");
    let mut at = 0;
    assert_eq!(decide(&mut store, f, "k1", "chat", Some(A), 0)?, 1);
    // A asleep; B offers the same model under the same revision.
    let mut gw = Fake {
        l: Listing {
            offers: vec![offer(B, 1)],
            ..Listing::default()
        },
        ..Fake::default()
    };
    assert_eq!(
        settle(&mut store, f, "chat", &mut gw, &mut at),
        Turned::Wait
    );
    assert!(gw.sent.is_empty());
    // A comes back (its address is not part of anything here).
    gw.l.offers.push(offer(A, 1));
    assert_eq!(
        settle(&mut store, f, "chat", &mut gw, &mut at),
        Turned::Keep
    );
    assert!(gw.sent.iter().all(|e| e.route.node == A));
    assert_eq!(gw.l.active, Some(route(A, 1)));
    let seen = store.route_observed("chat")?.unwrap();
    assert_eq!(seen.actual, Some((A.into(), "m".into(), 1)));
    // B never receives the alias without an explicit move; an
    // unenrolled machine cannot be the target of one.
    assert!(decide(&mut store, f, "k2", "chat", Some(C), 1).is_err());
    assert_eq!(store.route("chat")?.unwrap().revision, 1);
    Ok(())
}

#[test]
fn n14_each_observation_counts_on_its_own() -> Result<()> {
    let (_d, mut store, f) = owned("n14");
    let mut at = 0;
    decide(&mut store, f, "k1", "chat", Some(A), 0)?;
    let mut gw = Fake::default();
    for (allowed, ready) in [(false, true), (true, false), (false, false)] {
        gw.l.offers = vec![Reported {
            allowed,
            ready,
            ..offer(A, 1)
        }];
        assert_eq!(
            settle(&mut store, f, "chat", &mut gw, &mut at),
            Turned::Wait
        );
    }
    assert!(gw.sent.is_empty());
    // A stale report (not fresh) authorizes nothing either.
    gw.l.offers = vec![Reported {
        fresh: false,
        ..offer(A, 1)
    }];
    assert_eq!(
        settle(&mut store, f, "chat", &mut gw, &mut at),
        Turned::Wait
    );
    gw.l.offers = vec![offer(A, 1)];
    assert_eq!(
        settle(&mut store, f, "chat", &mut gw, &mut at),
        Turned::Keep
    );
    // Its permission expires while it serves: retired, not kept.
    gw.l.offers = vec![Reported {
        allowed: false,
        ..offer(A, 1)
    }];
    assert_eq!(
        turn(&mut store, f, "chat", &mut gw, "late")?,
        Turned::Applied(Effect {
            kind: Kind::Retire,
            gateway: "gw".into(),
            alias: "chat".into(),
            route: route(A, 1)
        })
    );
    Ok(())
}

#[test]
fn n15_one_winning_revision_and_nothing_resurrected() -> Result<()> {
    let (_d, mut store, f) = owned("n15");
    let mut at = 0;
    decide(&mut store, f, "k1", "chat", Some(A), 0)?;
    let mut gw = Fake {
        l: Listing {
            offers: vec![offer(A, 1)],
            ..Listing::default()
        },
        ..Fake::default()
    };
    settle(&mut store, f, "chat", &mut gw, &mut at);
    // Two operators read revision 1 and move it: one wins.
    assert_eq!(decide(&mut store, f, "op1", "chat", Some(B), 1)?, 2);
    let lost = decide(&mut store, f, "op2", "chat", Some(A), 1).unwrap_err();
    assert!(lost.to_string().contains("moved at revision 2"), "{lost}");
    // The move: B's activation lands but its answer is lost, then the
    // gateway is unreadable for a turn.
    gw.l.offers = vec![offer(A, 1), offer(B, 2)];
    let mut kinds = vec![];
    loop {
        at += 1;
        if gw.l.verified == Some(route(B, 2)) && gw.l.active != Some(route(B, 2)) {
            gw.lose_answer = true;
        }
        match turn(&mut store, f, "chat", &mut gw, &format!("t{at}"))? {
            Turned::Applied(e) => kinds.push(e.kind),
            Turned::InDoubt(e) => {
                assert_eq!(e.kind, Kind::Activate);
                gw.unreadable = true;
                assert_eq!(
                    turn(&mut store, f, "chat", &mut gw, "x")?,
                    Turned::Unreadable
                );
                gw.unreadable = false;
                // Never sent again: the read settles it.
                let sent = gw.sent.len();
                assert_eq!(
                    turn(&mut store, f, "chat", &mut gw, "y")?,
                    Turned::Settled {
                        kind: Kind::Activate,
                        applied: true
                    }
                );
                assert_eq!(gw.sent.len(), sent);
            }
            Turned::Keep => break,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(kinds, [Kind::Stage, Kind::Verify, Kind::Retire]);
    assert_eq!(gw.l.owned, [route(B, 2)]);
    // A late acknowledgement for revision 1 records nothing.
    assert_eq!(
        store.observe_route(f, "chat", 1, Some((A, "m", 1)), "late")?,
        Recorded::Stale { current: 2 }
    );
    assert_eq!(
        store.route_observed("chat")?.unwrap().actual,
        Some((B.into(), "m".into(), 2))
    );
    // Withdrawn; then an older configuration is restored.
    assert_eq!(decide(&mut store, f, "w", "chat", None, 2)?, 3);
    assert_eq!(
        settle(&mut store, f, "chat", &mut gw, &mut at),
        Turned::Keep
    );
    assert!(gw.l.owned.is_empty() && gw.l.active.is_none());
    let old = Binding {
        alias: "chat".into(),
        gateway: "gw".into(),
        target: Some((B.into(), "m".into())),
        revision: 2,
    };
    assert_eq!(
        store.route_drift(&[old])?,
        [("chat".into(), Verdict::Superseded)]
    );
    assert_eq!(
        settle(&mut store, f, "chat", &mut gw, &mut at),
        Turned::Keep
    );
    assert!(gw.l.owned.is_empty());
    Ok(())
}

#[test]
fn n16_a_slow_provider_holds_only_its_own_work() -> Result<()> {
    let (_d, mut store, f) = owned("n16");
    let mut at = 0;
    decide(&mut store, f, "k1", "chat", Some(A), 0)?;
    decide(&mut store, f, "k2", "code", Some(A), 0)?;
    decide(&mut store, f, "k3", "embed", Some(B), 0)?;
    // One listing per alias, the same providers behind them.
    let gw = || Fake {
        l: Listing {
            offers: vec![offer(A, 1), offer(B, 1)],
            ..Listing::default()
        },
        ..Fake::default()
    };
    let (mut chat, mut code, mut embed) = (gw(), gw(), gw());
    // A hangs on chat's first step (or it was cancelled mid-move).
    chat.hang = true;
    assert!(matches!(
        turn(&mut store, f, "chat", &mut chat, "t0")?,
        Turned::InDoubt(_)
    ));
    let held = store.route_lease(A)?.unwrap().run;
    // A reconnect storm on another alias of A: bounded, nothing sent.
    for i in 0..5 {
        assert_eq!(
            turn(&mut store, f, "code", &mut code, &format!("s{i}"))?,
            Turned::Busy {
                node: A.into(),
                run: held
            }
        );
    }
    assert!(code.sent.is_empty());
    // B is unaffected, and nothing spills to it.
    assert_eq!(
        settle(&mut store, f, "embed", &mut embed, &mut at),
        Turned::Keep
    );
    assert!(embed.sent.iter().all(|e| e.route.node == B));
    assert!(chat
        .sent
        .iter()
        .chain(&code.sent)
        .all(|e| e.route.node == A));
    // The read shows chat's stage never happened: settled, then done
    // as a new run; then code gets A.
    assert_eq!(
        turn(&mut store, f, "chat", &mut chat, "t1")?,
        Turned::Settled {
            kind: Kind::Stage,
            applied: false
        }
    );
    assert_eq!(
        settle(&mut store, f, "chat", &mut chat, &mut at),
        Turned::Keep
    );
    assert_eq!(
        settle(&mut store, f, "code", &mut code, &mut at),
        Turned::Keep
    );
    assert_eq!(code.l.active, Some(route(A, 1)));
    Ok(())
}

#[test]
fn n18_a_restored_configuration_is_compared_never_applied() -> Result<()> {
    let (_d, mut store, f) = owned("n18");
    decide(&mut store, f, "k1", "chat", Some(A), 0)?;
    decide(&mut store, f, "k2", "embed", Some(B), 0)?;
    let b = |alias: &str, node: &str, revision| Binding {
        alias: alias.into(),
        gateway: "gw".into(),
        target: Some((node.into(), "m".into())),
        revision,
    };
    let restored = [b("chat", A, 1), b("old", C, 1), b("new", B, 1)];
    assert_eq!(
        store.route_drift(&restored)?,
        [
            ("chat".into(), Verdict::Same),
            ("old".into(), Verdict::Unauthorized),
            ("new".into(), Verdict::New),
            ("embed".into(), Verdict::Kept),
        ]
    );
    // A manual move after the preview: the Apply decided against
    // revision 1 is refused, and the drift is shown again.
    decide(&mut store, f, "k3", "chat", Some(B), 1)?;
    assert!(decide(&mut store, f, "apply", "chat", Some(A), 1).is_err());
    assert_eq!(store.route_drift(&restored[..1])?[0].1, Verdict::Superseded);
    Ok(())
}

#[test]
fn a_fenced_off_writer_reads_nothing_and_sends_nothing() -> Result<()> {
    let (_d, mut store, f) = owned("fence");
    decide(&mut store, f, "k1", "chat", Some(A), 0)?;
    let mut gw = Fake::default();
    assert!(turn(&mut store, LEGACY, "chat", &mut gw, "t").is_err());
    // Paused for the way back: the Rust generation stops too.
    store.pause(f)?;
    assert!(turn(&mut store, f, "chat", &mut gw, "t").is_err());
    assert_eq!(gw.reads, 0);
    assert!(gw.sent.is_empty());
    Ok(())
}
