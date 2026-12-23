//! The phone's composed views (`app/src/host/api/v1/views.ts`): the machine
//! list, one machine's page and every machine's Claude, each assembled from
//! the shared operations the pages already read here: `machine.list`,
//! `machine.report`, `machines.accessory_system`, `machines.box_head`,
//! `machines.machine_nodes`, `claude.node_claude`, the controller's own
//! `system.info`, `claude.status` and `claude.roster`, the box's vitals
//! (`daily/system.rs`, as Server › Overview and Memory read them), the
//! `health.storage` tool, and Claude Code's release gap through the feed
//! reader (`api.claude.feeds`'s). Nothing here reads a source of its own:
//! each view is a projection, field for field and in the app's key order.
use super::*;

/// The box's id in a path and an answer (views.ts `BOX`).
const BOX: &str = "box";

// ── JavaScript's reading of a value ─────────────────────────────────────────

/// `v?.key`: a member of an object, none for a missing value or `null`.
fn member<'a>(v: Option<&'a J>, key: &str) -> Option<&'a J> {
    match v {
        Some(o @ J::Obj(_)) => get(o, key),
        _ => None,
    }
}
/// A value that is neither missing nor `null` (what `??` keeps).
fn present(v: Option<&J>) -> Option<&J> {
    v.filter(|x| **x != J::Null)
}
/// `v ?? fallback`.
fn or(v: Option<&J>, fallback: J) -> J {
    present(v).cloned().unwrap_or(fallback)
}
/// JavaScript truthiness of a value.
fn truthy(v: Option<&J>) -> bool {
    match v {
        None | Some(J::Null) => false,
        Some(J::Bool(b)) => *b,
        Some(J::Num(n)) => *n != 0.0 && !n.is_nan(),
        Some(J::Str(s)) => !s.is_empty(),
        Some(J::Arr(_) | J::Obj(_)) => true,
    }
}
fn items(v: Option<&J>) -> &[J] {
    match v {
        Some(J::Arr(rows)) => rows,
        _ => &[],
    }
}
/// An object of these members in this order; a `None` member is
/// `undefined`, which `JSON.stringify` leaves out.
fn build(fields: Vec<(&str, Option<J>)>) -> J {
    J::Obj(
        fields
            .into_iter()
            .filter_map(|(k, v)| v.map(|v| (k.encode_utf16().collect(), v)))
            .collect(),
    )
}
/// `{ ...v }` less `drop`, then `extra` after it (a key `v` already has keeps
/// its place and takes the new value).
fn spread(v: Option<&J>, drop: &[&str], extra: Vec<(&str, J)>) -> J {
    let mut fields: Vec<(Vec<u16>, J)> = match v {
        Some(J::Obj(f)) => f
            .iter()
            .filter(|(k, _)| {
                !drop
                    .iter()
                    .any(|d| k == &d.encode_utf16().collect::<Vec<_>>())
            })
            .cloned()
            .collect(),
        _ => vec![],
    };
    for (k, x) in extra {
        let key: Vec<u16> = k.encode_utf16().collect();
        match fields.iter_mut().find(|(n, _)| *n == key) {
            Some(slot) => slot.1 = x,
            None => fields.push((key, x)),
        }
    }
    J::Obj(fields)
}
/// `Math.round`: halves toward +∞.
fn js_round(x: f64) -> f64 {
    let r = (x + 0.5).floor();
    if r == 0.0 && x < 0.0 {
        -0.0
    } else {
        r
    }
}
/// `Math.max(0, x)`, as a number `JSON.stringify` writes (`null` for NaN).
fn at_least_zero(x: f64) -> J {
    if x.is_nan() {
        J::Null
    } else {
        J::Num(x.max(0.0))
    }
}
fn number_of(v: Option<&J>) -> f64 {
    match v {
        Some(J::Num(n)) => *n,
        Some(J::Null) => 0.0,
        _ => f64::NAN,
    }
}
/// `new Date(ms).toISOString()`.
fn iso(ms: f64) -> String {
    chrono::DateTime::from_timestamp_millis(ms as i64)
        .map(|t| t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
        .unwrap_or_default()
}
/// `Date.parse` of the ISO form the phone writes; None where it is NaN.
fn parse_ms(text: &str) -> Option<f64> {
    chrono::DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|t| t.timestamp_millis() as f64)
}
/// `String.prototype.trim`'s whitespace.
fn js_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

// ── the box's vitals ────────────────────────────────────────────────────────

/// `hostSection`: Server › Overview's data as the phone shows it, the failed
/// units by name from the host snapshot.
pub(super) fn host_section(h: &J, failed: J) -> J {
    let f = |k: &str| get(h, k).cloned();
    let failed = items(Some(&failed))
        .iter()
        .map(|u| {
            build(vec![
                ("unit", get(u, "unit").cloned()),
                ("description", get(u, "description").cloned()),
                ("subState", get(u, "subState").cloned()),
            ])
        })
        .collect();
    build(vec![
        ("cpuPct", f("cpuPct")),
        ("cpuSpark", f("cpuSpark")),
        ("cores", f("cores")),
        ("load", f("load")),
        ("uptimeSeconds", f("uptimeSeconds")),
        ("temps", f("temps")),
        ("pressure", f("pressure")),
        ("containers", f("containers")),
        ("failedUnits", Some(J::Arr(failed))),
    ])
}

/// `memorySection`: Server › System › Memory's data as the phone shows it.
pub(super) fn memory_section(m: &J) -> J {
    let f = |k: &str| get(m, k).cloned();
    build(vec![
        ("totalBytes", f("total")),
        ("usedBytes", f("used")),
        ("availableBytes", f("available")),
        ("arcBytes", member(get(m, "arc"), "size").cloned()),
        ("swapUsedBytes", member(get(m, "zram"), "used").cloned()),
        ("swapTotalBytes", member(get(m, "zram"), "total").cloned()),
        ("oomKills", f("oomKills")),
    ])
}

// ── a machine in the list ───────────────────────────────────────────────────

/// `claudeSummary`: a node's Claude Code, from the controller's summary.
fn claude_summary(s: Option<&J>) -> J {
    let Some(s) = present(s) else {
        return J::Null;
    };
    let f = |k: &str| get(s, k).cloned();
    build(vec![
        ("state", f("state")),
        ("detail", f("detail")),
        ("cliVersion", f("cli_version")),
        ("serverVersion", f("server_version")),
        ("sessions", f("sessions")),
        ("startedAt", f("started_at")),
        ("signedIn", f("signed_in")),
    ])
}
fn accessory_item(a: &J) -> J {
    build(vec![
        ("kind", get(a, "kind").cloned()),
        ("name", get(a, "name").cloned()),
        ("battery", get(a, "battery").cloned()),
    ])
}

/// `nodeItem`: a decided machine as the phone's list shows it. `accessories`
/// is the list a detail read resolved (live over kept); the row's otherwise.
fn node_item(n: &J, status: Option<&J>, me: &str, accessories: Option<&[J]>) -> J {
    let device = present(get(n, "device"));
    let status = present(status);
    let light = truthy(get(n, "light"));
    let kept = present(member(device, "accessories")).map_or(&[][..], |a| items(Some(a)));
    let f = |k: &str| get(n, k).cloned();
    build(vec![
        ("id", f("id")),
        ("kind", Some(s("node"))),
        ("name", f("name")),
        ("os", f("os")),
        ("arch", f("arch")),
        ("agentVersion", f("agentVersion")),
        (
            "state",
            Some(s(if text(get(n, "state")).as_deref() == Some("revoked") {
                "revoked"
            } else {
                "approved"
            })),
        ),
        ("connected", f("connected")),
        (
            "lastSeenAgo",
            Some(at_least_zero(js_round(number_of(get(n, "lastSeenAgo"))))),
        ),
        ("lastSeenAt", f("lastSeenAt")),
        ("light", f("light")),
        (
            "self",
            Some(J::Bool(text(get(n, "id")).as_deref() == Some(me))),
        ),
        ("model", Some(or(member(device, "model"), J::Null))),
        (
            "updateAvailable",
            Some(or(member(status, "update_available"), J::Null)),
        ),
        (
            "restartPending",
            Some(or(member(status, "restart_pending"), J::Bool(false))),
        ),
        (
            "claude",
            Some(if light {
                J::Null
            } else {
                claude_summary(get(n, "claude"))
            }),
        ),
        ("battery", Some(or(member(device, "battery"), J::Null))),
        (
            "accessories",
            Some(J::Arr(if light {
                accessories
                    .unwrap_or(kept)
                    .iter()
                    .map(accessory_item)
                    .collect()
            } else {
                vec![]
            })),
        ),
        ("via", Some(J::Null)),
    ])
}

/// `accessoryOf(n)`: an approved phone's watch, while its kept facts list
/// one: its id, name, facts and phone.
fn accessory_of(n: &J) -> Option<(String, String, J, J)> {
    if !truthy(get(n, "light")) || text(get(n, "state")).as_deref() != Some("approved") {
        return None;
    }
    let device = present(get(n, "device"));
    let watch = items(member(device, "accessories"))
        .iter()
        .find(|a| text(get(a, "kind")).as_deref() == Some("watch"))?
        .clone();
    let id = text(get(n, "id")).unwrap_or_default();
    // `policy?.watchName?.trim() || a.name?.trim() || 'Apple Watch'`.
    let given = text(member(present(get(n, "policy")), "watchName"));
    let reported = text(get(&watch, "name"));
    let name = [given, reported]
        .into_iter()
        .flatten()
        .map(|t| t.trim_matches(js_space).to_owned())
        .find(|t| !t.is_empty())
        .unwrap_or_else(|| "Apple Watch".to_owned());
    let phone = obj(vec![
        ("id", s(&id)),
        ("name", get(n, "name").cloned().unwrap_or(J::Null)),
    ]);
    Some((format!("{id}.watch"), name, watch, phone))
}

/// `accessoryMachine`: a phone's watch as a machine in the list. Its state
/// is its phone's, its link unknown, and "last seen" is when the watch read
/// its facts.
fn accessory_machine(id: &str, name: &str, facts: &J, phone: J, now: f64) -> J {
    let at = get(facts, "at");
    let read = text(at).as_deref().and_then(parse_ms);
    build(vec![
        ("id", Some(s(id))),
        ("kind", Some(s("accessory"))),
        ("name", Some(s(name))),
        ("os", Some(s("watchos"))),
        ("arch", Some(s(""))),
        ("agentVersion", Some(J::Null)),
        ("state", Some(s("approved"))),
        ("connected", Some(J::Null)),
        (
            "lastSeenAgo",
            Some(match read {
                Some(read) => at_least_zero(js_round((now - read) / 1000.0)),
                None => J::Num(0.0),
            }),
        ),
        ("lastSeenAt", at.cloned()),
        ("light", Some(J::Bool(true))),
        ("self", Some(J::Bool(false))),
        ("model", get(facts, "model").cloned()),
        ("updateAvailable", Some(J::Null)),
        ("restartPending", Some(J::Bool(false))),
        ("claude", Some(J::Null)),
        ("battery", get(facts, "battery").cloned()),
        ("accessories", Some(J::Arr(vec![]))),
        ("via", Some(phone)),
    ])
}

/// `readControllerClaude`: the controller's Remote Control report, or why
/// there is none (its state and the sentence).
async fn controller_claude(src: &dyn Source) -> (Option<J>, Option<&'static str>, J) {
    match src.api("claude.status").await {
        Ok(st) => match get(&st, "report") {
            Some(J::Null) => {
                if truthy(get(&st, "wanted")) {
                    (
                        None,
                        Some("no-report"),
                        s("the controller runs Remote Control, and no report from it is fresh"),
                    )
                } else {
                    (
                        None,
                        Some("not-run"),
                        s("Remote Control is off in the controller\u{2019}s policy"),
                    )
                }
            }
            report => (Some(report.cloned().unwrap_or(J::Null)), None, J::Null),
        },
        Err(Refusal::Code(code, _)) if code == "unsupported" => (
            None,
            Some("not-run"),
            s("Remote Control not run by the controller"),
        ),
        Err(Refusal::Code(_, message)) => (
            None,
            Some("unreachable"),
            s(&format!("the controller did not answer: {message}")),
        ),
        Err(Refusal::Failed) => (
            None,
            Some("unreachable"),
            s("the controller did not answer: the controller could not answer this request"),
        ),
    }
}

/// `boxItem`: the box itself, first in the list.
async fn box_item(src: &dyn Source) -> Result<J, Fail> {
    let (head, info, (report, _, _)) = tokio::join!(
        src.op("machines.box_head", Value::Null),
        src.api("system.info"),
        controller_claude(src),
    );
    let head = head?;
    let version = info.ok().and_then(|i| get(&i, "version").cloned());
    let claude = match present(report.as_ref()) {
        None => J::Null,
        Some(r) => {
            let alive = items(get(r, "sessions"))
                .iter()
                .filter(|x| truthy(get(x, "alive")))
                .count();
            build(vec![
                ("state", get(r, "state").cloned()),
                ("detail", get(r, "detail").cloned()),
                ("cliVersion", get(r, "cli_version").cloned()),
                (
                    "serverVersion",
                    member(get(r, "server"), "version").cloned(),
                ),
                ("sessions", Some(J::Num(alive as f64))),
                ("startedAt", get(r, "started_at").cloned()),
                (
                    "signedIn",
                    member(get(r, "credentials"), "present").cloned(),
                ),
            ])
        }
    };
    Ok(build(vec![
        ("id", Some(s(BOX))),
        ("kind", Some(s("box"))),
        ("name", get(&head, "hostname").cloned()),
        ("os", Some(s("linux"))),
        ("arch", get(&head, "arch").cloned()),
        ("agentVersion", Some(or(version.as_ref(), J::Null))),
        ("state", Some(s("approved"))),
        ("connected", Some(J::Bool(true))),
        ("lastSeenAgo", Some(J::Num(0.0))),
        ("lastSeenAt", Some(s(&iso(src.now_ms())))),
        ("light", Some(J::Bool(false))),
        ("self", Some(J::Bool(false))),
        ("model", get(&head, "model").cloned()),
        ("updateAvailable", Some(J::Null)),
        ("restartPending", Some(J::Bool(false))),
        ("claude", Some(claude)),
        ("battery", Some(J::Null)),
        ("accessories", Some(J::Arr(vec![]))),
        ("via", Some(J::Null)),
    ]))
}

/// `GET /machines`: the box first, then every decided machine in the order
/// it joined, a phone's watch directly after it.
pub(super) async fn machines(src: &dyn Source, node: &Who) -> Result<J, Fail> {
    let (head, list) = tokio::join!(box_item(src), src.op("machine.list", Value::Null));
    let (head, list) = (head?, list?);
    let now = src.now_ms();
    let mut rows = vec![head];
    for x in items(get(&list, "machines")) {
        let Some(n) = present(get(x, "node")) else {
            continue;
        };
        rows.push(node_item(n, get(x, "status"), &node.id, None));
        if let Some((id, name, facts, phone)) = accessory_of(n) {
            rows.push(accessory_machine(&id, &name, &facts, phone, now));
        }
    }
    Ok(obj(vec![("machines", J::Arr(rows))]))
}

// ── one machine ─────────────────────────────────────────────────────────────

/// A section, or what stopped it (views.ts `section`).
fn section(read: Result<J, Fail>) -> J {
    match read {
        Ok(v) => v,
        Err(f) => obj(vec![("unavailable", s(&f.message))]),
    }
}

/// `withoutNotes`: Apple's list as a phone screen shows it, each release's
/// facts and links without the notes' text.
fn without_notes(r: &J) -> J {
    let releases = items(get(r, "releases"))
        .iter()
        .map(|x| spread(Some(x), &["notes"], vec![]))
        .collect();
    spread(Some(r), &[], vec![("releases", J::Arr(releases))])
}
fn releases_or_null(r: Option<&J>) -> J {
    match r {
        Some(J::Null) => J::Null,
        Some(r) => without_notes(r),
        None => J::Null,
    }
}

/// `systemOf`: a node's status document and telemetry as its page reads them.
fn system_of(st: &J, t: &J) -> J {
    let f = |v: &J, k: &str| get(v, k).cloned();
    let sub = |k: &str| get(t, k);
    let memory = sub("memory");
    let battery = present(sub("battery")).map_or(J::Null, |b| {
        build(vec![
            ("percent", f(b, "percent")),
            ("charging", f(b, "charging")),
            ("healthPct", f(b, "health_pct")),
            ("cycles", f(b, "cycles")),
            ("condition", f(b, "condition")),
        ])
    });
    let updates = present(sub("updates"));
    build(vec![
        ("sampledAt", f(t, "sampled_at")),
        ("osName", f(st, "os_name")),
        ("osVersion", f(st, "os_version")),
        ("kernel", member(sub("os"), "kernel").cloned()),
        ("cpu", f(st, "cpu")),
        ("cpuPct", member(sub("cpu"), "usage_pct").cloned()),
        ("uptimeSeconds", f(st, "os_uptime_secs")),
        ("bootedAt", f(st, "booted_at")),
        ("model", member(sub("machine"), "model").cloned()),
        ("form", member(sub("machine"), "form").cloned()),
        (
            "memory",
            Some(build(vec![
                ("totalBytes", member(memory, "total_bytes").cloned()),
                ("usedBytes", member(memory, "used_bytes").cloned()),
                ("availableBytes", member(memory, "available_bytes").cloned()),
            ])),
        ),
        (
            "disks",
            Some(J::Arr(
                items(sub("disks"))
                    .iter()
                    .map(|d| {
                        build(vec![
                            ("mount", f(d, "mount")),
                            ("name", f(d, "name")),
                            ("totalBytes", f(d, "total_bytes")),
                            ("usedBytes", f(d, "used_bytes")),
                            ("freeBytes", f(d, "free_bytes")),
                        ])
                    })
                    .collect(),
            )),
        ),
        ("battery", Some(battery)),
        (
            "temperatures",
            Some(J::Arr(
                items(sub("temperatures"))
                    .iter()
                    .map(|x| build(vec![("label", f(x, "label")), ("celsius", f(x, "celsius"))]))
                    .collect(),
            )),
        ),
        (
            "osUpdatesPending",
            Some(match updates {
                None => J::Null,
                Some(u) => J::Num(items(get(u, "pending")).len() as f64),
            }),
        ),
        (
            "osRebootPending",
            Some(or(member(updates, "reboot_pending"), J::Null)),
        ),
    ])
}

/// The box's page: its own vitals.
async fn box_detail(src: &dyn Source) -> Result<J, Fail> {
    let (machine, host, memory, storage) = tokio::join!(
        box_item(src),
        src.vitals(Vitals::Host),
        src.vitals(Vitals::Memory),
        src.tool("health.storage", obj(vec![])),
    );
    Ok(obj(vec![
        ("machine", machine?),
        ("kind", s("box")),
        ("host", section(host)),
        ("memory", section(memory)),
        ("storage", section(storage)),
    ]))
}

/// A watch's page: its facts and Apple's watchOS list past them.
async fn accessory_detail(src: &dyn Source, id: &str) -> Result<Option<J>, Fail> {
    let w = src
        .op(
            "machines.accessory_system",
            json!({"id": id, "releases": true}),
        )
        .await?;
    if w == J::Null {
        return Ok(None);
    }
    let accessory = get(&w, "accessory");
    let facts = spread(accessory, &["releases"], vec![]);
    let phone = get(&w, "phone");
    let via = obj(vec![
        ("id", member(phone, "id").cloned().unwrap_or(J::Null)),
        ("name", member(phone, "name").cloned().unwrap_or(J::Null)),
    ]);
    let id = text(get(&w, "id")).unwrap_or_default();
    let name = text(get(&w, "name")).unwrap_or_default();
    Ok(Some(obj(vec![
        (
            "machine",
            accessory_machine(&id, &name, &facts, via.clone(), src.now_ms()),
        ),
        ("kind", s("accessory")),
        (
            "accessory",
            spread(
                Some(&facts),
                &[],
                vec![(
                    "osReleases",
                    releases_or_null(member(accessory, "releases")),
                )],
            ),
        ),
        ("via", via),
    ])))
}

/// A node's page: its last report, Apple's lists, its processor history.
async fn node_detail(src: &dyn Source, id: &str, me: &str) -> Result<Option<J>, Fail> {
    let d = src
        .op(
            "machine.report",
            json!({"id": id, "ios": true, "watch": true}),
        )
        .await?;
    if d == J::Null {
        return Ok(None);
    }
    // The controller selects the processor history and fills it from its
    // own reader (`machine.cpu.history`), as it does for the page.
    let approved = text(member(get(&d, "node"), "state")).as_deref() == Some("approved");
    let spark = if text(get(&d, "metricsState")).as_deref() != Some("pending") {
        get(&d, "cpuSpark").cloned().unwrap_or(J::Arr(vec![]))
    } else if approved {
        src.node_cpu(id).await
    } else {
        get(&d, "cpuSpark").cloned().unwrap_or(J::Arr(vec![]))
    };
    let n = get(&d, "node").cloned().unwrap_or(J::Null);
    let status = present(get(&d, "status"));
    let telemetry = present(get(&d, "telemetry"));
    let system = match (status, telemetry) {
        (Some(st), Some(t)) => system_of(st, t),
        _ => J::Null,
    };
    let accessories = items(get(&d, "accessories")).to_vec();
    let device = present(get(&n, "device"));
    let device = match device {
        Some(dev) if truthy(get(&n, "light")) => spread(
            Some(dev),
            &[],
            vec![(
                "accessories",
                J::Arr(
                    accessories
                        .iter()
                        .map(|a| {
                            spread(
                                Some(a),
                                &["releases"],
                                vec![("osReleases", releases_or_null(get(a, "releases")))],
                            )
                        })
                        .collect(),
                ),
            )],
        ),
        _ => J::Null,
    };
    let note = if system != J::Null {
        J::Null
    } else {
        or(get(&d, "error"), s("no telemetry has arrived yet"))
    };
    Ok(Some(build(vec![
        (
            "machine",
            Some(node_item(&n, get(&d, "status"), me, Some(&accessories))),
        ),
        ("kind", Some(s("node"))),
        ("system", Some(system)),
        ("cpuSpark", Some(spark)),
        ("device", Some(device)),
        ("osReleases", Some(releases_or_null(get(&d, "ios")))),
        ("note", Some(note)),
    ])))
}

/// `GET /machines/:id`: the box's vitals for `box`, a watch's facts for an
/// accessory id, a node's last report otherwise.
pub(super) async fn machine_detail(src: &dyn Source, id: &str, node: &Who) -> Result<J, Fail> {
    let found = if id == BOX {
        Some(box_detail(src).await?)
    } else if accessory(id) {
        accessory_detail(src, id).await?
    } else {
        node_detail(src, id, &node.id).await?
    };
    found.ok_or_else(|| Fail::new("not_found", "No such machine."))
}

// ── Claude ──────────────────────────────────────────────────────────────────

const TRANSCRIPTS: usize = 10;
fn agent_id(id: &str) -> bool {
    id.len() == 8 && id.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

/// `rosterParts`: background agents, the ten newest transcripts, the
/// requests in flight.
fn roster_parts(roster: Option<&J>) -> Vec<(&'static str, J)> {
    let Some(r) = present(roster) else {
        return vec![
            ("agents", J::Arr(vec![])),
            ("transcripts", J::Arr(vec![])),
            ("actions", J::Arr(vec![])),
        ];
    };
    let f = |v: &J, k: &str| get(v, k).cloned();
    let agents = items(get(r, "agents"))
        .iter()
        .filter(|a| {
            text(get(a, "kind")).as_deref() == Some("background")
                && text(get(a, "id")).as_deref().is_some_and(agent_id)
        })
        .map(|a| {
            build(vec![
                ("id", f(a, "id")),
                ("state", f(a, "state")),
                ("name", f(a, "name")),
                ("cwd", f(a, "cwd")),
                ("startedAt", f(a, "started_at")),
            ])
        })
        .collect();
    let mut transcripts: Vec<&J> = items(get(r, "transcripts")).iter().collect();
    // A stable sort, newest first (`b.modified_at - a.modified_at`).
    transcripts.sort_by(|a, b| {
        let (x, y) = (
            number_of(get(a, "modified_at")),
            number_of(get(b, "modified_at")),
        );
        (y - x)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let transcripts = transcripts
        .into_iter()
        .take(TRANSCRIPTS)
        .map(|t| {
            build(vec![
                ("id", f(t, "id")),
                ("title", f(t, "title")),
                ("project", f(t, "project")),
                ("cwd", f(t, "cwd")),
                ("modifiedAt", f(t, "modified_at")),
            ])
        })
        .collect();
    let actions = items(get(r, "actions"))
        .iter()
        .map(|a| {
            build(vec![
                ("request", f(a, "request")),
                ("action", f(a, "action")),
                ("session", f(a, "id")),
                ("state", f(a, "state")),
                ("detail", f(a, "detail")),
                ("startedAt", f(a, "started_at")),
                ("finishedAt", f(a, "finished_at")),
            ])
        })
        .collect();
    vec![
        ("agents", J::Arr(agents)),
        ("transcripts", J::Arr(transcripts)),
        ("actions", J::Arr(actions)),
    ]
}

/// `sessionsOf`: the sessions in a Remote Control report.
fn sessions_of(r: Option<&J>) -> J {
    let f = |v: &J, k: &str| get(v, k).cloned();
    J::Arr(
        items(member(present(r), "sessions"))
            .iter()
            .map(|x| {
                build(vec![
                    ("id", f(x, "transcript_id")),
                    ("remoteId", f(x, "remote_id")),
                    ("name", f(x, "name")),
                    ("cwd", f(x, "cwd")),
                    ("kind", f(x, "kind")),
                    ("status", f(x, "status")),
                    ("startedAt", f(x, "started_at")),
                    ("lastActivityAt", f(x, "last_activity_at")),
                    ("alive", f(x, "alive")),
                ])
            })
            .collect(),
    )
}

/// `serverOf`: the Remote Control server, from its report or the reason
/// there is none.
fn server_of(r: Option<&J>, state: J, detail: J) -> J {
    let r = present(r);
    obj(vec![
        ("state", or(member(r, "state"), state)),
        ("detail", or(member(r, "detail"), detail)),
        (
            "version",
            or(member(member(r, "server"), "version"), J::Null),
        ),
        ("cliVersion", or(member(r, "cli_version"), J::Null)),
        ("restarts", or(member(r, "restarts"), J::Null)),
        ("startedAt", or(member(r, "started_at"), J::Null)),
        (
            "signedIn",
            or(member(member(r, "credentials"), "present"), J::Bool(false)),
        ),
    ])
}
/// The version a machine's gap is read at: the server's, else the CLI's.
fn installed(r: Option<&J>) -> Option<String> {
    let r = present(r);
    text(present(member(member(r, "server"), "version")))
        .or_else(|| text(present(member(r, "cli_version"))))
}

/// One machine's entry, in the app's order (`note` last; an `undefined`
/// note is left out).
fn claude_machine(
    id: J,
    name: J,
    server: J,
    update: J,
    report: Option<&J>,
    roster: Option<&J>,
    note: Option<J>,
) -> J {
    let mut fields = vec![
        ("id", Some(id)),
        ("name", Some(name)),
        ("server", Some(server)),
        ("update", Some(update)),
        ("sessions", Some(sessions_of(report))),
    ];
    fields.extend(roster_parts(roster).into_iter().map(|(k, v)| (k, Some(v))));
    fields.push(("note", note));
    build(fields)
}

/// The box's Claude: its Remote Control report and its roster.
async fn box_claude(src: &dyn Source) -> Result<J, Fail> {
    let (head, (report, state, detail), roster) = tokio::join!(
        src.op("machines.box_head", Value::Null),
        controller_claude(src),
        src.api("claude.roster"),
    );
    let head = head?;
    // `readRoster`: the roster, or why there is none.
    let (roster, missing) = match roster {
        Ok(r) => match present(get(&r, "roster")) {
            Some(roster) => (Some(roster.clone()), J::Null),
            None => (
                None,
                s("the controller\u{2019}s Claude session has not reported a roster yet"),
            ),
        },
        Err(Refusal::Code(_, message)) => (None, s(&message)),
        Err(Refusal::Failed) => (None, s("the controller could not answer this request")),
    };
    let server = server_of(report.as_ref(), s(state.unwrap_or("unknown")), detail);
    let update = src.claude_gap(installed(report.as_ref())).await;
    Ok(claude_machine(
        s(BOX),
        get(&head, "hostname").cloned().unwrap_or(J::Null),
        server,
        update,
        report.as_ref(),
        roster.as_ref(),
        Some(missing),
    ))
}

/// A node's Claude: its row and its live status page.
async fn node_claude(src: &dyn Source, n: &J) -> Result<Option<J>, Fail> {
    let id = text(get(n, "id")).unwrap_or_default();
    let d = src.op("claude.node_claude", json!({ "id": id })).await?;
    if d == J::Null {
        return Ok(None);
    }
    let report = present(get(&d, "report"));
    let claude = member(present(get(&d, "status")), "claude");
    let state = or(member(present(claude), "state"), s("no-report"));
    let detail = present(get(&d, "reportError"))
        .or_else(|| present(get(&d, "error")))
        .or_else(|| present(member(present(claude), "detail")))
        .cloned()
        .unwrap_or(J::Null);
    let update = src.claude_gap(installed(report)).await;
    // `d.rosterMissing ?? d.error`.
    let note = present(get(&d, "rosterMissing"))
        .cloned()
        .or_else(|| get(&d, "error").cloned());
    Ok(Some(claude_machine(
        get(n, "id").cloned().unwrap_or(J::Null),
        get(n, "name").cloned().unwrap_or(J::Null),
        server_of(report, state, detail),
        update,
        report,
        get(&d, "roster"),
        note,
    )))
}

/// `GET /claude`: every machine that runs Claude: the box, then each
/// approved, connected machine that is not a phone.
pub(super) async fn claude(src: &dyn Source) -> Result<J, Fail> {
    let (head, rows) = tokio::join!(
        box_claude(src),
        src.op("machines.machine_nodes", Value::Null)
    );
    let rows = rows?;
    let rows: Vec<&J> = items(Some(&rows))
        .iter()
        .filter(|n| {
            text(get(n, "state")).as_deref() == Some("approved")
                && !truthy(get(n, "light"))
                && get(n, "connected") == Some(&J::Bool(true))
        })
        .collect();
    let mut machines = vec![head?];
    for n in rows {
        if let Some(m) = node_claude(src, n).await? {
            machines.push(m);
        }
    }
    Ok(obj(vec![("machines", J::Arr(machines))]))
}

// ── the overview ────────────────────────────────────────────────────────────

/// `overview`: the box at a glance, each section its own value or the
/// sentence that stopped it.
pub(super) async fn overview(src: &dyn Source, hours: f64) -> Result<J, Fail> {
    // The Loki readers one after another, as the app runs them; the rest
    // beside them.
    let loki = async {
        let alerts = src.alert_counts().await;
        let errors = src.error_counts(hours as u64).await.map(|e| {
            build(vec![
                ("containers", get(&e, "containers").cloned()),
                ("more", get(&e, "moreContainers").cloned()),
            ])
        });
        (alerts, errors)
    };
    let (head, host, memory, health, storage, jobs, updates, apply, (alerts, errors)) = tokio::join!(
        src.op("machines.box_head", Value::Null),
        src.vitals(Vitals::Host),
        src.vitals(Vitals::Memory),
        health_section(src),
        src.tool("health.storage", obj(vec![])),
        jobs_section(src),
        updates_section(src),
        apply_section(src),
        loki,
    );
    Ok(obj(vec![
        ("at", s(&iso(src.now_ms()))),
        ("hours", J::Num(hours)),
        ("head", section(head)),
        ("host", section(host)),
        ("memory", section(memory)),
        ("health", section(health)),
        ("alerts", section(alerts)),
        ("storage", section(storage)),
        ("jobs", section(jobs)),
        ("errors", section(errors)),
        ("updates", section(updates)),
        ("apply", section(apply)),
    ]))
}

/// `loadHealth`: how many probes, and which fail.
async fn health_section(src: &dyn Source) -> Result<J, Fail> {
    let h = src.tool("health", obj(vec![])).await?;
    if truthy(get(&h, "unavailable")) {
        return Err(Fail::new(
            "internal",
            "Prometheus answered no probes, so health is unknown.",
        ));
    }
    Ok(build(vec![
        (
            "probes",
            Some(J::Num(items(get(&h, "probes")).len() as f64)),
        ),
        ("failing", get(&h, "failing").cloned()),
    ]))
}

/// `jobsStatus`: the watched count and each job in trouble.
async fn jobs_section(src: &dyn Source) -> Result<J, Fail> {
    let j = src.tool("jobs.status", obj(vec![])).await?;
    let trouble = items(get(&j, "trouble"))
        .iter()
        .map(|t| {
            build(vec![
                ("unit", get(t, "unit").cloned()),
                ("result", get(t, "result").cloned()),
                ("exitStatus", get(t, "exitStatus").cloned()),
                ("status", get(t, "status").cloned()),
            ])
        })
        .collect();
    Ok(build(vec![
        ("watched", get(&j, "watched").cloned()),
        ("trouble", Some(J::Arr(trouble))),
    ]))
}

/// `pendingUpdates` and `updateStatus`, in five figures.
async fn updates_section(src: &dyn Source) -> Result<J, Fail> {
    let (pending, status) = tokio::join!(src.pending(), src.tool("updates.status", obj(vec![])));
    let (p, _) = pending?.map_err(|why| Fail::new("internal", why))?;
    let status = status?;
    let running = ["images", "engine", "claudeCode"]
        .iter()
        .any(|k| text(member(get(&status, k), "state")).as_deref() == Some("running"));
    Ok(build(vec![
        ("behind", get(&p, "behind").cloned()),
        ("engine", member(get(&p, "engine"), "verdict").cloned()),
        (
            "claudeCodeBehind",
            Some(or(member(get(&p, "claudeCode"), "behind"), J::Null)),
        ),
        (
            "queued",
            Some(J::Num(items(get(&p, "queued")).len() as f64)),
        ),
        ("running", Some(J::Bool(running))),
    ]))
}

/// `pendingApply`, as the bar counts it.
async fn apply_section(src: &dyn Source) -> Result<J, Fail> {
    let a = src.apply_bar().await.map_err(|r| match r {
        Refusal::Code(_, message) => Fail::new("internal", message),
        Refusal::Failed => Fail::failed(),
    })?;
    let changed = get(&a, "changed").cloned().unwrap_or(J::Arr(vec![]));
    let status = get(&a, "status");
    Ok(build(vec![
        ("pending", Some(J::Num(items(Some(&changed)).len() as f64))),
        ("changed", Some(changed)),
        ("state", member(status, "state").cloned()),
        ("phase", member(status, "phase").cloned()),
        (
            "rebootPending",
            Some(J::Bool(
                member(status, "rebootPending") == Some(&J::Bool(true)),
            )),
        ),
    ]))
}
