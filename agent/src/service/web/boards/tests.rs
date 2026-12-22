//! Each tab's answer, against Node's (the expected bytes are what Node's
//! loader writes for the same facts: the fixtures say which code path).
use super::*;
use daedalus_controller_core::operations::RUST_TABS;

#[test]
fn every_handled_tab_is_a_manifest_tab() {
    let tabs: Vec<String> = serde_json::from_str(RUST_TABS).unwrap();
    for key in &tabs {
        let (c, t) = key.split_once('.').unwrap();
        let c = category(c).unwrap_or_else(|| panic!("{key}"));
        assert!(c.tabs.iter().any(|s| s.id == t), "{key}");
    }
}

use super::super::reports::{parse, stringify, J};

fn text_of(j: &J) -> String {
    stringify(Some(j))
}
fn facts(modules: &[(&str, bool)]) -> facts::Facts {
    facts::Facts::fixed(modules, &[], None, Selected::default())
}
/// 2026-12-21T12:00:00Z.
const NOON: i64 = 1_797_854_400_000;

// ── actions (actions/data/runs.ts, workflows.ts, minutes.ts) ───────────────

#[test]
fn actions_skeletons_are_nodes() {
    let f = facts(&[]);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let workflows = rt.block_on(actions::load(&f, "workflows")).unwrap();
    assert_eq!(
        text_of(&workflows),
        r#"{"repos":[],"totals":{"workflows":0,"scheduled":0,"dispatchable":0,"onPush":0,"onPullRequest":0,"images":{"linux":0,"windows":0,"macos":0,"unknown":0},"selfHosted":0,"actions":[]}}"#
    );
    // Nothing answers here: the tab is drawn with what it has, and says of
    // each repository that its list could not be read (there is none).
    let runners = rt.block_on(actions::load(&f, "runners")).unwrap();
    assert!(
        text_of(&runners).contains(r#""registered":[]"#),
        "{}",
        text_of(&runners)
    );
}

#[test]
fn actions_days_are_utc_columns_oldest_first() {
    let runs = actions::tests_runs(NOON);
    let days = field(&runs, "days").unwrap();
    let all = items(Some(days));
    assert_eq!(all.len(), 30);
    assert_eq!(
        text_of(&all[0]),
        r#"{"label":"11/22","value":0,"failed":0}"#
    );
    assert_eq!(
        text_of(&all[29]),
        r#"{"label":"12/21","value":0,"failed":0}"#
    );
    let head = text_of(&runs);
    assert!(head.starts_with(r#"{"windowDays":30,"totals":{"runs":0,"ok":0,"failed":0,"cancelled":0,"running":0,"queued":0,"p50":null,"p95":null,"readable":0,"watched":0},"running":[],"recent":[],"failures":[],"days":["#));
    assert!(head.ends_with(r#""byRepo":[],"byWorkflow":[],"byEvent":[],"unreadable":[],"publicRepos":0,"budget":{"remaining":null,"resetAt":0,"spent":false}}"#));
    let minutes = text_of(&actions::tests_minutes(NOON));
    assert!(minutes.starts_with(r#"{"windowDays":30,"month":{"label":"December 2026","from":"2026-12-01"},"allowance":2000,"totals":{"billed":0,"billedThisMonth":0,"raw":{"linux":0,"windows":0,"macos":0,"unknown":0},"billedByOs":{"linux":0,"windows":0,"macos":0,"unknown":0},"selfHosted":0,"jobs":0,"unread":0,"readableRepos":0},"byRepo":[],"byWorkflow":[],"days":[{"label":"11/22","value":0,"failed":0}"#));
    assert!(minutes
        .ends_with(r#""saving":[],"multipliers":{"linux":1,"windows":2,"macos":10,"unknown":1}}"#));
}

// ── system › updates (lib/dashboard/update-rows.ts, service-groups.ts) ─────

#[test]
fn updates_verdicts_and_groups_follow_node() {
    use updates::tests_api as u;
    assert_eq!(u::verdict(&J::Null), "unknown");
    let f = |s: &str| parse(s).unwrap();
    assert_eq!(u::verdict(&f(r#"{"error":"x","moved":true}"#)), "unknown");
    assert_eq!(
        u::verdict(&f(r#"{"error":null,"unplaced":true,"moved":true}"#)),
        "unknown"
    );
    assert_eq!(
        u::verdict(&f(r#"{"error":null,"moved":true}"#)),
        "tag-moved"
    );
    assert_eq!(
        u::verdict(&f(r#"{"error":null,"moved":false,"newerTag":"2"}"#)),
        "newer-tag"
    );
    assert_eq!(
        u::verdict(&f(r#"{"error":null,"moved":false,"newerTag":null}"#)),
        "current"
    );
    assert_eq!(u::title_case("intel-gpu"), "Intel Gpu");
    assert_eq!(u::title_case("a--b"), "A  B");
    // seerr folds into tv; a stack's member groups under its stack; a
    // module's `with` folds it; a manual pin of the engine with no
    // container is Daedalus; labels, icons and the alias table as Node's.
    let stacks = vec![
        (
            "tv".to_owned(),
            vec!["sonarr".to_owned(), "seerr".to_owned()],
        ),
        ("other".to_owned(), vec!["sonarr".to_owned()]),
        ("minecraft".to_owned(), vec!["minecraft-monitor".to_owned()]),
    ];
    let facts = vec![
        (
            "minecraft".to_owned(),
            f(r#"{"label":"Minecraft","icon":"icon-mc.svg"}"#),
        ),
        (
            "x-exporter".to_owned(),
            f(r#"{"label":"X","icon":"x.png","with":"minecraft"}"#),
        ),
    ];
    let rows = u::rows(&[
        ("c", "seerr", None, false),
        ("c", "sonarr", None, false),
        ("c", "minecraft-monitor", None, false),
        ("c", "x-exporter", None, false),
        ("m", "node-image", None, true),
        ("m", "railpack", Some("buildkit"), false),
        ("c", "unknown-thing", None, false),
    ]);
    assert_eq!(
        text_of(&u::groups(&stacks, &rows, &facts)),
        r#"[{"id":"tv","label":"TV & *arrs","icon":"/icon-jellyfin.svg","members":["c:seerr"]},{"id":"other","label":"Other","icon":"/icon-sonarr.svg","members":["c:sonarr"]},{"id":"minecraft","label":"Minecraft","icon":"/icon-minecraft.svg","members":["c:minecraft-monitor","c:x-exporter"]},{"id":"daedalus","label":"Daedalus","icon":"/icon.svg","members":["m:node-image"]},{"id":"buildkit","label":"Buildkit","icon":null,"members":["m:railpack"]},{"id":"unknown-thing","label":"Unknown Thing","icon":null,"members":["c:unknown-thing"]}]"#
    );
}

// ── system › claude (lib/dashboard/claude.ts) ──────────────────────────────

#[test]
fn claude_facts_merge_as_node() {
    use tools::tests_api as t;
    let none = t::merge(
        None,
        "unreachable",
        J::Str("why".encode_utf16().collect()),
        None,
    );
    assert_eq!(
        text_of(&none),
        r#"{"server":{"state":"unreachable","detail":"why","pid":null,"startedAt":null,"restarts":null,"memoryBytes":null,"cpuNsec":null},"remote":{"version":null,"spawn_mode":null,"max_sessions":null,"environment_id":null},"sessions":[],"roster":null,"credentials":{"present":false,"store":null,"subscription_type":null,"rate_limit_tier":null,"expires_at":null,"refresh_expires_at":null,"scopes":[]},"settings":{"model":null,"effort_level":null},"cli":{"version":null}}"#
    );
    let report = parse(r#"{"state":"running","detail":null,"pid":7,"started_at":"2026-12-21T12:00:00Z","restarts":1,"server":{"version":"2.1.0"},"sessions":[{"pid":7,"alive":true,"last_activity_at":5},{"pid":8,"alive":false,"last_activity_at":null}],"cli_version":"2.0.9"}"#).unwrap();
    let roster = parse(r#"{"server":{"memory_bytes":10,"cpu_nsec":null},"session_stats":[{"pid":7,"bridge_at":3,"cpu_ms":1},{"pid":7,"bridge_at":9,"rss_bytes":2},{"pid":8,"bridge_at":99}],"errors":[]}"#).unwrap();
    let merged = t::merge(Some(&report), "", J::Null, Some(&roster));
    let text = text_of(&merged);
    assert!(text.starts_with(&format!(
        r#"{{"server":{{"state":"running","detail":null,"pid":7,"startedAt":{NOON},"restarts":1,"memoryBytes":10,"cpuNsec":null}},"remote":{{"version":"2.1.0"}},"sessions":[{{"pid":7,"alive":true,"last_activity_at":9,"cpu_ms":null,"rss_bytes":2,"log_bytes":null}},{{"pid":8,"alive":false,"last_activity_at":null,"cpu_ms":null,"rss_bytes":null,"log_bytes":null}}],"roster":"#
    )), "{text}");
    assert!(text.ends_with(r#""cli":{"version":"2.0.9"}}"#), "{text}");
}

// ── system › shotter (lib/dashboard/shotter.ts) ────────────────────────────

#[test]
fn shotter_runs_decode_as_node() {
    use tools::tests_api as t;
    assert!(t::run_id("20261221-120000-iris.check"));
    assert!(!t::run_id("20261221-120000-"));
    assert!(!t::run_id("2026122-120000-x"));
    assert!(!t::run_id("20261221-120000-a/b"));
    let run = t::run(
        &parse(r#"{"id":"r1","startedAt":"2026-12-21T12:00:00Z","counts":{"http5xx":2}}"#).unwrap(),
    )
    .unwrap();
    assert_eq!(
        text_of(&run),
        format!(
            r#"{{"id":"r1","label":"","ok":false,"at":{NOON},"durationMs":null,"shots":0,"counts":{{"consoleError":0,"consoleWarning":0,"pageError":0,"requestFailed":0,"http4xx":0,"http5xx":2}}}}"#
        )
    );
    // A field of the wrong kind drops the line (`decode` throws).
    assert!(t::run(&parse(r#"{"id":"r1","shots":"3"}"#).unwrap()).is_none());
    assert!(t::run(&parse(r#"{"label":"x"}"#).unwrap()).is_none());
    assert!(t::blank(" \t\u{a0}\u{feff}"));
    assert!(!t::blank(" x "));
}

#[test]
fn shotter_ledger_keeps_the_last_twenty_newest_first() {
    let dir = std::env::temp_dir().join(format!("boards-shotter-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("runs/20261221-120000-a")).unwrap();
    std::fs::create_dir_all(dir.join("runs/20261221-130000-b")).unwrap();
    std::fs::write(dir.join("runs/20261221-130000-b/2.png"), b"xy").unwrap();
    std::fs::write(dir.join("runs/20261221-130000-b/10.png"), b"z").unwrap();
    std::fs::write(dir.join("runs/20261221-130000-b/log.txt"), "one\n\n two\n").unwrap();
    let lines: Vec<String> = (0..25)
        .map(|i| format!(r#"{{"id":"r{i}"}}"#))
        .chain(["not json".into(), String::new()])
        .collect();
    std::fs::write(dir.join("history.jsonl"), lines.join("\n")).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let runs = rt.block_on(tools::tests_api::ledger(&dir));
    // The last 21 lines are r6..r24, "not json" and "": 19 runs.
    assert_eq!(runs.len(), 19);
    assert_eq!(text(field(&runs[0], "id")).as_deref(), Some("r24"));
    let latest = tools::tests_api::latest(&dir.join("runs"));
    assert_eq!(
        text_of(&latest),
        r#"{"id":"20261221-130000-b","shots":["10.png","2.png"],"log":["one"," two"]}"#
    );
    assert_eq!(tools::tests_api::bytes(&dir.join("runs")), Some(13.0));
    std::fs::remove_dir_all(&dir).unwrap();
}

// ── ai (ai/data/litellm.ts, gateway.ts) ────────────────────────────────────

#[test]
fn gateway_without_a_gateway_is_nodes_not_configured() {
    // The test process has neither DAEDALUS_GATEWAY_URL nor its key file.
    let f = facts(&[]);
    let fields = ai::tests_litellm(&f, "https://litellm.example".into());
    assert_eq!(
        text_of(&o(fields)),
        r#"{"url":"https://litellm.example","configured":false,"version":null,"gap":{"installed":null,"latest":null,"behind":[],"releases":[],"note":null},"freshness":null,"daily":[],"today":null,"window":{"requests":0,"failed":0,"tokens":0,"days":0},"partial":false,"inFlight":null,"overheadMs":null,"endpoints":[],"callers":[],"rejected":{"keys":0,"requests":0,"last":null,"live":0},"mcp":[],"mcpServers":[],"neighbours":[]}"#
    );
    assert_eq!(
        text_of(&ai::tests_routes()),
        r#"{"configured":false,"routes":[],"error":null}"#
    );
}

// ── every tab, against Node's recorded answer ───────────────────────────────

/// The tabs whose answer needs what no test process has: the controller's own
/// API (`machines::call`) or the box's version pins (`version.status`). Each
/// fails here as it fails when that read does, in Node as in Rust; their
/// fields were checked on the live box (stream T's walk, 2026-12-21) and,
/// where named, by a test above.
const ASKS_THE_CONTROLLER: &[&str] = &[
    "ai.providers",     // the registry, nodes.providers, nodes.get
    "gaming.aoe",       // aoe.now, aoe.history: the agents' frames
    "gaming.factorio",  // version.status
    "gaming.league",    // league.now, league.history
    "gaming.minecraft", // the roster and version.status
    "system.host",      // system.info (`loadController`)
    "system.t3code",    // version.status
    "system.updates",   // the updates queue (updates_verdicts_and_groups_follow_node)
];

/// Fields the controller's composition writes into the reply whatever its
/// owner (daily/: `*AsOf` everywhere, these two by name), so Node's recorded
/// answer has them and the loader never does.
const COMPOSED: &[(&str, &str)] = &[
    // `ai.consumers.feeds` fills `/n8n/gap` (daily/inputs/releases.rs).
    ("ai.consumers", "n8n"),
    // The relay's log input (daily/relay.rs).
    ("communications.relay", "senderLogs"),
];

/// Private join keys the loader writes and the composition strips before
/// the reply leaves the controller (daily.rs, `routerNames`).
const STRIPPED: &[(&str, &str)] = &[("network.proxy", "routerNames")];

/// Fields the box's inputs shape: `network.outbound` answers `metricsState`
/// only with a VPN egress declared (`loadOutbound`'s early return, the same
/// in both), and a test has none.
const WITH_THE_BOX: &[(&str, &str)] = &[("network.outbound", "metricsState")];

/// The engine's catalog pages, as `module-pages.nix` lists them (file names
/// by module id, sorted): no host module, so the slices are the catalog's.
fn catalog_pages() -> Inventory {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../nix");
    let mut listing = BTreeMap::new();
    for dir in ["modules", "stacks"] {
        for entry in std::fs::read_dir(root.join(dir)).unwrap() {
            let entry = entry.unwrap();
            let page = entry.path().join("page");
            if !page.is_dir() {
                continue;
            }
            let mut files: Vec<String> = std::fs::read_dir(&page)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            files.sort();
            listing.insert(entry.file_name().to_string_lossy().into_owned(), files);
        }
    }
    Inventory::of(&listing)
}

/// Every tab Rust serves answers the fields Node's did on the live box
/// (2026-12-21, `tab-fields.json`: the field names of `data` and the page
/// slices, no values; `*AsOf` is left out, the controller's composition adds
/// it to both). With no input behind them the values are the gaps, so this
/// holds the shape; the values are the tests above and the live walk.
#[test]
fn every_tab_answers_nodes_fields() {
    let recorded: Value = serde_json::from_str(include_str!("tab-fields.json")).unwrap();
    let pages = catalog_pages();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let tabs: Vec<String> = serde_json::from_str(RUST_TABS).unwrap();
    let mut checked = 0;
    for (key, want) in recorded.as_object().unwrap() {
        assert!(tabs.contains(key), "{key} is not a Rust tab");
        let (m, t) = key.split_once('.').unwrap();
        let c = category(m).unwrap();
        let sliced: Vec<&str> = want["pages"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let mut on: Vec<(&str, bool)> = sliced.iter().map(|p| (*p, true)).collect();
        // The box ran exactly the modules it sliced (n8n was off); a tab with
        // no slice needs its own on to answer at all.
        if sliced.is_empty() && !want["off"].as_bool().unwrap() {
            let spec = c.tabs.iter().find(|s| s.id == t).unwrap();
            on.extend(spec.nix.iter().map(|n| (*n, true)));
        }
        // The selection the live controller made for it (`daily::tab_selection`
        // under this box's dispatch), recorded beside the fields.
        let metric = want["metric"].as_str().map(|name| {
            metric(&format!("{name}-"), m, t)
                .unwrap_or_else(|| SELECTIONS.iter().find(|s| s.3 == name).unwrap().3)
        });
        let f = facts::Facts::fixed(
            &on,
            &[],
            None,
            Selected {
                metric,
                inputs: want["inputs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|i| i.as_str().unwrap().to_owned())
                    .collect(),
            },
        );
        let answer = match rt.block_on(load_module(&f, &pages, c, t)) {
            Ok(a) => a,
            Err(_) => {
                assert!(ASKS_THE_CONTROLLER.contains(&key.as_str()), "{key} failed");
                continue;
            }
        };
        assert!(
            !ASKS_THE_CONTROLLER.contains(&key.as_str()),
            "{key} answered without the controller: check it against its recording"
        );
        let mut fields: Vec<String> = match field(&answer, "data") {
            Some(J::Obj(kv)) => kv
                .iter()
                .map(|(k, _)| String::from_utf16_lossy(k))
                .filter(|k| k != "tab" && !k.ends_with("AsOf"))
                .filter(|k| !STRIPPED.contains(&(key.as_str(), k.as_str())))
                .collect(),
            _ => panic!("{key}: no data"),
        };
        fields.sort();
        let mut expected: Vec<String> = want["keys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k.as_str().unwrap().to_owned())
            .filter(|k| !COMPOSED.contains(&(key.as_str(), k.as_str())))
            .filter(|k| !WITH_THE_BOX.contains(&(key.as_str(), k.as_str())))
            .collect();
        expected.sort();
        assert_eq!(fields, expected, "{key}: data fields");
        let got_pages: Vec<String> = items(field(&answer, "pages"))
            .iter()
            .map(|p| match p {
                J::Str(v) => String::from_utf16_lossy(v),
                other => text_of(other),
            })
            .collect();
        assert_eq!(got_pages, sliced, "{key}: pages");
        assert_eq!(
            field(&answer, "off").is_some(),
            want["off"].as_bool().unwrap(),
            "{key}: off"
        );
        checked += 1;
    }
    assert_eq!(
        checked + ASKS_THE_CONTROLLER.len(),
        recorded.as_object().unwrap().len()
    );
}

// ── ai.providers (host/providers/read.ts, modules/ai/data/providers.ts) ────

fn j(text: &str) -> J {
    parse(text).unwrap()
}

/// A Lemonade's report as the agent writes it, keys out of Node's order and
/// one Node's decoder drops (`extra`).
const LEMONADE: &str = r#"{"port":13305,"kind":"lemonade","version":"9.1.0","running":true,"healthy":true,
 "loaded":[{"device":"gpu","id":"Gemma-4-12B-it-MTP-GGUF","max_context":8192,"pinned":false,"extra":1}],
 "models":[{"id":"Gemma-4-12B-it-MTP-GGUF","labels":["tool-calling","vision"],"downloaded":true,"size_gb":7.5,"recipe":"llamacpp"},
           {"id":"kokoro-v1","labels":["tts"],"downloaded":false,"size_gb":null,"recipe":null}],
 "downloads":[],"backends":[{"recipe":"llamacpp","backend":"vulkan","version":"b1","url":null}],
 "figures":[{"model":"kokoro-v1","requests":1,"input_tokens":null,"output_tokens":null,"tps":null,"ttft_ms":null,"device":null,"checkpoint":null},
            {"model":"Gemma-4-12B-it-MTP-GGUF","requests":2,"input_tokens":3,"output_tokens":4,"tps":5.5,"ttft_ms":6,"device":"gpu","checkpoint":"c"},
            {"model":"kokoro-v1","requests":7,"input_tokens":null,"output_tokens":null,"tps":null,"ttft_ms":null,"device":null,"checkpoint":null}],
 "read_at":"2026-12-21T11:59:00Z","error":null,"actions":[],"install":null,"pid":42,"session":1,"owner":"me",
 "no_user_session":false,"startup":"enabled","wanted":"start","manual_off":false,"lifecycle":null,"extra":true}"#;

fn answer(connected: bool, received: &str, providers: &str) -> J {
    let raw = format!(
        r#"{{"received_at":{received},"id":"n1","connected":{connected},"providers":{providers}}}"#
    );
    providers::tests_decode(&j(&raw)).unwrap()
}

#[test]
fn a_provider_report_decodes_in_nodes_order() {
    let a = answer(true, r#""2026-12-21T11:59:00Z""#, &format!("[{LEMONADE}]"));
    let text = text_of(&a);
    assert!(text.starts_with(r#"{"id":"n1","connected":true,"providers":[{"kind":"lemonade","port":13305,"version":"9.1.0","running":true,"healthy":true,"loaded":[{"id":"Gemma-4-12B-it-MTP-GGUF","device":"gpu","max_context":8192,"pinned":false}],"#), "{text}");
    assert!(text.ends_with(r#""no_user_session":false,"startup":"enabled","wanted":"start","manual_off":false,"lifecycle":null}],"received_at":"2026-12-21T11:59:00Z"}"#), "{text}");
    // A value Node's decoder refuses fails the whole answer, as Node's call throws.
    let bad = LEMONADE.replace(r#""startup":"enabled""#, r#""startup":"sometimes""#);
    let raw = format!(r#"{{"id":"n1","connected":true,"providers":[{bad}],"received_at":null}}"#);
    assert!(providers::tests_decode(&j(&raw)).is_none());
}

#[test]
fn a_node_reading_follows_nodes_cases() {
    let now = NOON as f64;
    let reading =
        |a: Result<J, String>| text_of(&providers::tests_node_reading("lemonade", a, now));
    let live = answer(true, r#""2026-12-21T11:59:00Z""#, &format!("[{LEMONADE}]"));
    let got = reading(Ok(live));
    assert!(got.starts_with(r#"{"reachable":true,"reported":true,"presence":{"running":true,"version":"9.1.0"},"managed":{"install":null,"pid":42,"session":1,"owner":"me","startup":"enabled","wanted":"start","lifecycle":null,"noUserSession":false,"manualOff":false},"version":"9.1.0","models":[{"id":"Gemma-4-12B-it-MTP-GGUF","labels":["tool-calling","vision"],"mode":"chat","supportsTools":true,"supportsVision":true,"downloaded":true,"sizeGb":7.5,"recipe":"llamacpp"},{"id":"kokoro-v1","labels":["tts"],"mode":"audio_speech","#), "{got}");
    // `Object.fromEntries`: the first mention places a model, the last one wins.
    assert!(got.contains(r#""figures":{"kokoro-v1":{"requests":7,"inputTokens":null,"outputTokens":null,"tps":null,"ttftMs":null,"device":null,"checkpoint":null},"Gemma-4-12B-it-MTP-GGUF":{"requests":2,"inputTokens":3,"outputTokens":4,"tps":5.5,"ttftMs":6,"device":"gpu","checkpoint":"c"}}},"error":null}"#), "{got}");

    let silent = |a: Result<J, String>| {
        let r = providers::tests_node_reading("lemonade", a, now);
        (
            text_of(field(&r, "error").unwrap()),
            text_of(field(&r, "reported").unwrap()),
            text_of(field(&r, "presence").unwrap()),
            items(field(&r, "models")).len(),
            text_of(field(&r, "detail").unwrap()),
        )
    };
    let no_detail = r#"{"downloads":[],"backends":[],"figures":{}}"#.to_owned();
    assert_eq!(
        silent(Err("refused".into())),
        (
            r#""the controller did not answer: refused""#.into(),
            "false".into(),
            "null".into(),
            0,
            no_detail.clone()
        )
    );
    assert_eq!(
        silent(Ok(answer(true, "null", "null"))).0,
        r#""no report from this machine yet""#
    );
    assert_eq!(
        silent(Ok(answer(true, "null", "[]"))),
        (
            r#""the agent finds none on this machine""#.into(),
            "true".into(),
            "null".into(),
            0,
            no_detail.clone()
        )
    );
    // The last report's presence and catalog stay while it is silent.
    assert_eq!(
        silent(Ok(answer(
            false,
            r#""2026-12-21T11:59:00Z""#,
            &format!("[{LEMONADE}]")
        ))),
        (
            r#""the machine is not connected; this is its last report""#.into(),
            "true".into(),
            r#"{"running":true,"version":"9.1.0"}"#.into(),
            2,
            no_detail.clone()
        )
    );
    // `Math.round` of seven and a half minutes.
    assert_eq!(
        silent(Ok(answer(
            true,
            r#""2026-12-21T11:52:30Z""#,
            &format!("[{LEMONADE}]")
        )))
        .0,
        r#""its agent has not reported for 8 minutes""#
    );
    let stopped = LEMONADE.replace(r#""running":true"#, r#""running":false"#);
    assert_eq!(
        silent(Ok(answer(true, "null", &format!("[{stopped}]")))).0,
        r#""installed, not running""#
    );
    let blind = LEMONADE
        .replace(r#""error":null"#, r#""error":"catalog: 500""#)
        .replace(r#""models":[{"id":"Gemma-4-12B-it-MTP-GGUF","labels":["tool-calling","vision"],"downloaded":true,"size_gb":7.5,"recipe":"llamacpp"},
           {"id":"kokoro-v1","labels":["tts"],"downloaded":false,"size_gb":null,"recipe":null}]"#, r#""models":null"#);
    assert_eq!(
        silent(Ok(answer(true, "null", &format!("[{blind}]")))).0,
        r#""catalog: 500""#
    );
}

#[test]
fn models_take_their_mode_from_labels_and_policy() {
    let mode = |labels: &str| {
        let m = providers::tests_model(&j(&format!(
            r#"{{"id":"m","labels":{labels},"downloaded":true,"size_gb":null,"recipe":null}}"#
        )));
        text_of(field(&m, "mode").unwrap())
    };
    assert_eq!(mode(r#"["image","edit"]"#), r#""image_generation""#);
    assert_eq!(mode(r#"["edit"]"#), r#""image_edit""#);
    assert_eq!(mode(r#"["custom","tool-calling"]"#), r#""chat""#);
    assert_eq!(mode("[]"), r#""chat""#);
    assert_eq!(mode(r#"["classification","systemone"]"#), r#""decisions""#);
    assert_eq!(mode(r#"["embeddings"]"#), r#""embedding""#);
    assert_eq!(mode(r#"["rerank"]"#), r#""rerank""#);
    assert_eq!(mode(r#"["transcription"]"#), r#""audio_transcription""#);
    let gemma =
        j(r#"{"id":"Gemma-4-12B-it-MTP-GGUF","labels":[],"mode":"chat","downloaded":true}"#);
    assert_eq!(
        text_of(&providers::tests_resolve(None, &gemma)),
        r#"{"alias":"gemma-4-12b","offer":true,"mode":"chat"}"#
    );
    let set = j(r#"{"Gemma-4-12B-it-MTP-GGUF":{"alias":"gemma","offer":true,"mode":"embedding"}}"#);
    assert_eq!(
        text_of(&providers::tests_resolve(Some(&set), &gemma)),
        r#"{"alias":"gemma","offer":true,"mode":"embedding"}"#
    );
    let off = j(r#"{"Gemma-4-12B-it-MTP-GGUF":{"offer":false}}"#);
    assert_eq!(
        text_of(field(&providers::tests_resolve(Some(&off), &gemma), "offer").unwrap()),
        "false"
    );
    let absent =
        j(r#"{"id":"Gemma-4-12B-it-MTP-GGUF","labels":[],"mode":"chat","downloaded":false}"#);
    assert_eq!(
        text_of(field(&providers::tests_resolve(None, &absent), "offer").unwrap()),
        "false"
    );
}

#[test]
fn the_picker_and_the_log_bridge_pick_as_node() {
    let m = |machine: &str, kind: &str, offered: bool, reachable: bool| {
        j(&format!(
            r#"{{"machine":"{machine}","id":"{machine}:{kind}","kind":"{kind}","offered":{offered},"reachable":{reachable}}}"#
        ))
    };
    let all = [
        m("box", "subgen", true, false),
        m("zz", "lemonade", true, false),
        m("aa", "lemonade", false, true),
        m("mm", "lemonade", true, false),
    ];
    let (pick, logs) = providers::tests_pick(&all);
    assert_eq!(text_of(&pick), r#""aa:lemonade""#);
    assert_eq!(text_of(&logs), r#"{"machine":"mm","stack":"lemonade"}"#);
    let (pick, logs) = providers::tests_pick(&all[..1]);
    assert_eq!(text_of(&pick), r#""box:subgen""#);
    assert_eq!(text_of(&logs), "null");
    assert_eq!(text_of(&providers::tests_pick(&[]).0), "null");
}

// ── actions.runners (actions/data/runners.ts) ──────────────────────────────

#[test]
fn runners_demand_counts_hosted_jobs_by_os() {
    let repos: Vec<daedalus_queries::actions::tabs::RepoActions> = serde_json::from_value(serde_json::json!([
        {"fullName":"o/a","kind":"app","access":{"runs":"app","workflows":"app"},
         "runs":{"total_count":2,"workflow_runs":[{"id":1,"attempt":1},{"id":2,"attempt":2}]},
         "workflows":null,
         "jobs":[
            {"run":1,"attempt":1,"page":{"jobs":[
                {"labels":["ubuntu-latest"],"startedAt":"2026-12-21T11:00:00Z","completedAt":"2026-12-21T11:02:01Z"},
                {"labels":["self-hosted","macOS"],"startedAt":"2026-12-21T11:00:00Z","completedAt":"2026-12-21T11:30:00Z"},
                {"labels":["windows-2025"],"startedAt":null,"completedAt":null},
                {"labels":["macos-15"],"startedAt":"2026-12-21T11:50:00Z","completedAt":null}]}},
            // An attempt the run no longer names is not its jobs.
            {"run":2,"attempt":1,"page":{"jobs":[
                {"labels":["ubuntu-latest"],"startedAt":"2026-12-21T11:00:00Z","completedAt":"2026-12-21T12:00:00Z"}]}}]},
        // Runs the grant could not read count for nothing.
        {"fullName":"o/b","kind":"project","access":{"runs":"denied","workflows":"denied"},
         "runs":null,"workflows":null,"jobs":[]}
    ]))
    .unwrap();
    let d = runners::tests_demand(&repos, NOON as f64);
    // linux, windows, macos, unknown: (jobs, minutes rounded up per job).
    assert_eq!(d, [(1.0, 3.0), (0.0, 0.0), (1.0, 10.0), (0.0, 0.0)]);
}

#[test]
fn a_runner_list_that_did_not_come_is_one_repository_s() {
    let repos: Vec<daedalus_queries::actions::tabs::RepoActions> =
        serde_json::from_value(serde_json::json!([
            {"fullName":"me/a","kind":"app","access":{"runs":"app","workflows":"app"},
             "runs":null,"workflows":null,"jobs":[]},
            {"fullName":"me/b","kind":"app","access":{"runs":"app","workflows":"app"},
             "runs":null,"workflows":null,"jobs":[]}
        ]))
        .unwrap();
    let listed = serde_json::from_value::<Vec<_>>(serde_json::json!([
        {"fullName":"me/b","kind":"app","access":"app","runners":{"total_count":1,"runners":[
            {"name":"r","os":"macOS","status":"online","busy":true,"labels":[{"name":"x"}]}]}},
        {"fullName":"me/c","kind":"project","access":"budget","runners":null}
    ]))
    .unwrap();
    let (registered, can_list) = runners::tests_registered(&repos, &listed);
    assert!(can_list);
    assert_eq!(
        text_of(&registered),
        r#"[{"repo":"a","url":"https://github.com/me/a","access":"unreachable","runners":[]},{"repo":"b","url":"https://github.com/me/b","access":"app","runners":[{"name":"r","os":"macOS","status":"online","busy":true,"labels":["x"]}]},{"repo":"c","url":"https://github.com/me/c","access":"budget","runners":[]}]"#
    );
    // The reader down: no repository is known, and nothing fails.
    let (none, can_list) = runners::tests_registered(&[], &[]);
    assert_eq!((text_of(&none), can_list), ("[]".into(), false));
}

#[test]
fn runner_machines_name_their_os_and_arch_as_node() {
    let label = |arch: &J, os: &str| {
        let (a, o) = runners::tests_arch_os(arch, os);
        (text_of(&a), o)
    };
    assert_eq!(
        label(&s("aarch64"), "macos"),
        (r#""ARM64""#.into(), "macos")
    );
    assert_eq!(
        label(&s("AMD64"), "Windows 11"),
        (r#""X64""#.into(), "windows")
    );
    assert_eq!(
        label(&s("riscv64"), "Darwin"),
        (r#""riscv64""#.into(), "macos")
    );
    assert_eq!(label(&NULL, "linux"), ("null".into(), "linux"));
    assert_eq!(
        label(&s("x86_64"), "freebsd"),
        (r#""X64""#.into(), "unknown")
    );
    assert_eq!(runners::tests_parallel(None), 1.0);
    assert_eq!(runners::tests_parallel(Some(&n(2.5))), 1.0);
    assert_eq!(runners::tests_parallel(Some(&n(0.0))), 1.0);
    assert_eq!(runners::tests_parallel(Some(&n(9.0))), 4.0);
    assert_eq!(runners::tests_parallel(Some(&n(3.0))), 3.0);
}
