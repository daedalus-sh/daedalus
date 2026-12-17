//! Run alone in a network-less container so loopback counts only this test.
use super::*;

fn counters() -> [u64; 4] {
    let read = |p| std::fs::read_to_string(p).unwrap();
    let stat = read("/proc/self/stat");
    let fields: Vec<_> = stat
        .rsplit_once(')')
        .unwrap()
        .1
        .split_whitespace()
        .collect();
    let cpu = fields[11].parse::<u64>().unwrap() + fields[12].parse::<u64>().unwrap();
    let status = read("/proc/self/status");
    let rss = status
        .lines()
        .find(|l| l.starts_with("VmRSS:"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let io = read("/proc/net/dev");
    let bytes = io
        .split_once("lo:")
        .unwrap()
        .1
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let switches = std::fs::read_dir("/proc/self/task")
        .unwrap()
        .flatten()
        .filter_map(|t| std::fs::read_to_string(t.path().join("status")).ok())
        .filter_map(|s| {
            s.lines().find_map(|l| {
                l.strip_prefix("voluntary_ctxt_switches:")?
                    .trim()
                    .parse::<u64>()
                    .ok()
            })
        })
        .sum();
    [cpu, rss, bytes, switches]
}

fn until(mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_micros(500));
    }
}

fn report(name: &str, mut samples: Vec<u128>) {
    samples.sort_unstable();
    println!(
        "{name} us p50={} p95={}",
        samples[(samples.len() - 1) / 2],
        samples[(samples.len() * 95).div_ceil(100) - 1]
    );
}

#[test]
#[ignore = "isolated TLS load baseline, run with --test-threads=1"]
fn contributor_baseline() {
    for n in [1, 10, 50] {
        let ctl = controller(Limits {
            heartbeat: cadence().heartbeat,
            ..fast()
        });
        let ids: Vec<_> = (1..=n).map(id).collect();
        let set = |awake_hold| {
            ctl.registry.set_desired(
                ids.iter()
                    .map(|i| {
                        entry(
                            i,
                            DesiredState::Approved,
                            wire::Policy {
                                awake_hold,
                                ..Default::default()
                            },
                        )
                    })
                    .collect(),
            )
        };
        set(false);
        let connect = || {
            let mut nodes = Vec::new();
            for (i, nid) in ids.iter().enumerate() {
                let start = Instant::now();
                nodes.push(spawn_node(
                    target(&ctl, pin_of(&ctl.id)),
                    nid.clone(),
                    node_shared(),
                    &format!("load-{i}"),
                ));
                until(|| summary(&ctl, nid).is_some_and(|s| s.connected));
                assert!(start.elapsed() < Duration::from_secs(8));
            }
            nodes
        };
        let mut nodes = connect();
        for busy in [false, true] {
            let before = counters();
            let start = Instant::now();
            let mut times = Vec::new();
            for i in 0..40 {
                let t = Instant::now();
                if busy {
                    let v = i % 2 == 0;
                    assert_eq!(set(v).policy.len(), ids.len());
                    until(|| {
                        nodes
                            .iter()
                            .all(|node| node.shared.settings.policy().awake_hold == v)
                    });
                } else {
                    assert_eq!(ctl.registry.list().len(), ids.len());
                }
                times.push(t.elapsed().as_micros());
                std::thread::sleep(Duration::from_millis(50));
            }
            let after = counters();
            println!(
                "n={n} busy={busy} ms={} ticks={} rssKiB={} bytes={} voluntary={}",
                start.elapsed().as_millis(),
                after[0] - before[0],
                after[1],
                after[2] - before[2],
                after[3].saturating_sub(before[3])
            );
            report(if busy { "policy" } else { "list" }, times);
        }
        let mut withdrawals = Vec::new();
        let mut rejoins = Vec::new();
        for _ in 0..20 {
            let start = Instant::now();
            for node in &nodes {
                node.stop.stop();
            }
            until(|| ctl.registry.list().iter().all(|s| !s.connected));
            withdrawals.push(start.elapsed().as_micros());
            for node in nodes {
                node.stop();
            }
            let start = Instant::now();
            nodes = connect();
            rejoins.push(start.elapsed().as_micros());
        }
        report("withdraw", withdrawals);
        report("sequential reconnect", rejoins);
        for node in nodes {
            node.stop();
        }
    }
}

#[test]
#[ignore = "isolated same-address TLS reconnects, run with --test-threads=1"]
fn contributor_burst() {
    for n in [1, 10, 50] {
        let ctl = controller(Limits {
            heartbeat: cadence().heartbeat,
            ..fast()
        });
        let ids: Vec<_> = (1..=n).map(id).collect();
        ctl.registry.set_desired(
            ids.iter()
                .map(|nid| entry(nid, DesiredState::Approved, claude_policy()))
                .collect(),
        );
        let mut samples = Vec::new();
        let mut retries = 0;
        let before = counters();
        for round in 0..20 {
            for nid in &ids {
                for _ in 0..2 {
                    assert!(
                        ctl.registry
                            .command(&nid.node_id(), Command::CheckUpdate)
                            .unwrap()
                            .queued
                    );
                }
            }
            assert_eq!(ctl.registry.queued_commands(), ids.len());
            let start = Instant::now();
            // All peers use one IP. Preserve the real admission limits and
            // stagger only retries, with reproducible test-specific jitter.
            let mut peers: Vec<_> = ids
                .iter()
                .enumerate()
                .map(|(i, nid)| {
                    let target_ref = target(&ctl, pin_of(&ctl.id));
                    let launch = move || {
                        spawn_node(
                            target_ref.clone(),
                            nid.clone(),
                            node_shared(),
                            &format!("burst-{i}"),
                        )
                    };
                    (launch, None, start, 0u32, false)
                })
                .collect();
            until(|| {
                for (i, (launch, node, next, attempt, received)) in peers.iter_mut().enumerate() {
                    if node.as_ref().is_some_and(|p: &Node| p.thread.is_finished()) {
                        node.take().unwrap().stop();
                        assert!(!*received);
                        retries += 1;
                        let delay = 100u64 << (*attempt).min(3);
                        *next = Instant::now()
                            + Duration::from_millis(delay + (i as u64 * 37 + round * 13) % delay);
                        *attempt += 1;
                    }
                    if node.is_none() && Instant::now() >= *next {
                        *node = Some(launch());
                    }
                    if let Some(p) = node {
                        *received |= p.shared.update.take_check_request();
                    }
                }
                peers.iter().all(|p| p.4)
            });
            samples.push(start.elapsed().as_micros());
            assert_eq!(ctl.registry.queued_commands(), 0);
            assert_eq!(
                ctl.registry.list().iter().filter(|p| p.connected).count(),
                ids.len()
            );
            for (_, node, ..) in &peers {
                node.as_ref().unwrap().stop.stop();
            }
            for (_, node, ..) in peers {
                node.unwrap().stop();
            }
            until(|| ctl.registry.list().iter().all(|p| !p.connected));
        }
        let after = counters();
        println!(
            "n={n} retries={retries} ticks={} rssKiB={} bytes={}",
            after[0] - before[0],
            after[1],
            after[2] - before[2]
        );
        report("burst until all consumed", samples);
    }
}
