//! The recorded replies (fixtures/nodes.json) beside this code's: the fields
//! each source answers for itself, left out when a test compares the two.

use super::*;

/// Fields each side answers from its own clock or memory (spec 4, listed
/// with their reason, 2026-12-17):
///
/// - `lastSeenAgo`, on every machine row (`machines.machine_nodes`,
///   `machine.list`, `claude.node_claude`): seconds from the row's last
///   sighting to the moment that side read it, on its own clock.
/// - `machine.list` `sync`: the last desired set this process sent and its
///   answer, kept in its memory (machines_owner/tail.rs `last_sync`); since
///   6.3.6 Node sends none and answers null.
///
/// - `machine.report` `cpuSpark` and `metricsState`: at `both` Node reads the
///   box's Prometheus itself; the controller answers as Node does when it
///   selects the metric (empty, `pending`) and fills it from its own history
///   reader (daily/direct.rs).
/// - `checkedAt` of the board's, the Mac's and a phone's or watch's lists
///   (`machine.report` `releases`, `macos`, `ios`;
///   `machines.accessory_system` `accessory.releases`): when that side read
///   the vendor, each through its own cache.
/// - A watch's `at` (`machine.report` `accessories[]`,
///   `machines.accessory_system` `accessory`): the moment of the read when
///   the phone's sample does not say when the watch was read.
///
/// - `nodes.provider_models` `error`, when both say a connected machine's
///   agent has not reported for some minutes: the minutes are counted on
///   each side's clock.
///
/// The ids whose replies hold them, and the keys masked to null before the
/// two replies are compared whole.
///
/// One explained difference, where Node is the one behind (2026-12-17): a
/// connected machine's `status.policy` (`machine.report`,
/// `claude.node_claude`, `machine.list` `machines[]`) is the policy the
/// machine holds, link/wire.rs `Policy`. Node reads it through a decoder
/// written before `runners`, `agent_pin` and the Lemonade policy's `pin`,
/// `wanted`, `always_on` and `allowed_origins` (lib/agent/status.ts
/// `policy`; generated/Policy.ts declares them all), and its `obj` drops what
/// it does not list, so the page never receives them; no page reads them.
/// Rust sends the document as the machine sent it. The comparison projects
/// Rust's reply onto the keys Node's decoder keeps (`NODE_POLICY`) before
/// the rest is compared; the reply itself is not cut.
///
/// And one order (2026-12-18): `league.match` `keys` is Node's `frameKeys`,
/// a GROUP BY with no ORDER BY, so its rows come in the order PostgreSQL's
/// hash aggregate leaves them, which no page relies on; Rust lists them by
/// kind and key. Both lists are put in that order before they are compared.
pub(in super::super) fn own_fields(id: &str, rust: &[u8], legacy: &[u8]) -> bool {
    if id == "league.match" {
        return match (keys_in_order(rust), keys_in_order(legacy)) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
    }
    match node_policy_view(id, rust) {
        Some(projected) => {
            projected.as_bytes() == legacy || masked_fields(id, projected.as_bytes(), legacy)
        }
        None => masked_fields(id, rust, legacy),
    }
}
/// A `league.match` reply with `value.keys` sorted by kind, then key.
fn keys_in_order(body: &[u8]) -> Option<String> {
    let mut v = parse(std::str::from_utf8(body).ok()?)?;
    let J::Obj(f) = &mut v else { return None };
    let (_, value) = f.iter_mut().find(|(k, _)| *k == s16("value"))?;
    if let J::Obj(f) = value {
        if let Some((_, J::Arr(keys))) = f.iter_mut().find(|(k, _)| *k == s16("keys")) {
            let of = |k: &J, name: &str| match prop(Some(k), name) {
                Some(J::Str(s)) => s.clone(),
                _ => vec![],
            };
            keys.sort_by(|a, b| {
                of(a, "kind")
                    .cmp(&of(b, "kind"))
                    .then_with(|| of(a, "key").cmp(&of(b, "key")))
            });
        }
    }
    Some(stringify(Some(&v)))
}

/// The keys of a machine's policy Node's status decoder keeps, by level:
/// the policy's own, then under `providers`, then under `lemonade`.
const NODE_POLICY: [&[&str]; 3] = [
    &[
        "awake_hold",
        "claude_remote_control",
        "claude_workdir",
        "providers",
        "santree",
        "session_host",
    ],
    &["lemonade"],
    &["port"],
];
/// Rust's reply with every `status.policy` cut to `NODE_POLICY`, for the ids
/// that carry a machine's status; `None` for the others or a body that is no
/// JSON.
fn node_policy_view(id: &str, rust: &[u8]) -> Option<String> {
    fn keep(v: &mut J, level: usize) {
        let (J::Obj(fields), Some(keys)) = (v, NODE_POLICY.get(level)) else {
            return;
        };
        fields.retain(|(k, _)| keys.iter().any(|key| *k == s16(key)));
        for (_, child) in fields.iter_mut() {
            keep(child, level + 1);
        }
    }
    fn policy_of(status: &mut J) {
        if let J::Obj(f) = status {
            if let Some((_, p)) = f.iter_mut().find(|(k, _)| *k == s16("policy")) {
                keep(p, 0);
            }
        }
    }
    fn field<'a>(v: &'a mut J, key: &str) -> Option<&'a mut J> {
        match v {
            J::Obj(f) => f.iter_mut().find(|(k, _)| *k == s16(key)).map(|(_, v)| v),
            _ => None,
        }
    }
    let list = match id {
        "machine.report" | "claude.node_claude" => false,
        "machine.list" => true,
        _ => return None,
    };
    let mut v = parse(std::str::from_utf8(rust).ok()?)?;
    let value = field(&mut v, "value")?;
    if list {
        if let Some(J::Arr(machines)) = field(value, "machines") {
            for m in machines {
                if let Some(status) = field(m, "status") {
                    policy_of(status);
                }
            }
        }
    } else if let Some(status) = field(value, "status") {
        policy_of(status);
    }
    Some(stringify(Some(&v)))
}
fn masked_fields(id: &str, rust: &[u8], legacy: &[u8]) -> bool {
    if id == "nodes.provider_models" {
        const SILENT: &str = "its agent has not reported for ";
        let masked = |body: &[u8]| -> Option<String> {
            let mut v = parse(std::str::from_utf8(body).ok()?)?;
            let J::Obj(f) = &mut v else { return None };
            let (_, value) = f.iter_mut().find(|(k, _)| *k == s16("value"))?;
            let J::Obj(f) = value else { return None };
            let (_, error) = f.iter_mut().find(|(k, _)| *k == s16("error"))?;
            match error {
                J::Str(s) if String::from_utf16_lossy(s).starts_with(SILENT) => *error = J::Null,
                _ => return None,
            }
            Some(stringify(Some(&v)))
        };
        return matches!((masked(rust), masked(legacy)), (Some(a), Some(b)) if a == b);
    }
    let paths: &[&[&str]] = match id {
        "machine.report" => &[
            &["node", "lastSeenAgo"],
            &["cpuSpark"],
            &["metricsState"],
            &["releases", "checkedAt"],
            &["macos", "checkedAt"],
            &["ios", "checkedAt"],
            &["accessories", "[]", "at"],
        ],
        "machines.accessory_system" => &[
            &["phone", "lastSeenAgo"],
            &["accessory", "at"],
            &["accessory", "releases", "checkedAt"],
        ],
        _ => &[],
    };
    if !paths.is_empty() {
        let masked = |body: &[u8]| -> Option<String> {
            let mut v = parse(std::str::from_utf8(body).ok()?)?;
            if let J::Obj(f) = &mut v {
                if let Some((_, value)) = f.iter_mut().find(|(k, _)| *k == s16("value")) {
                    for path in paths {
                        mask_path(value, path);
                    }
                }
            }
            Some(stringify(Some(&v)))
        };
        return matches!((masked(rust), masked(legacy)), (Some(a), Some(b)) if a == b);
    }
    let keys: &[&str] = match id {
        "machines.machine_nodes" | "claude.node_claude" => &["lastSeenAgo"],
        "machine.list" => &["lastSeenAgo", "sync"],
        _ => return false,
    };
    let masked = |body: &[u8]| -> Option<String> {
        let mut v = parse(std::str::from_utf8(body).ok()?)?;
        mask(&mut v, keys, 0);
        Some(stringify(Some(&v)))
    };
    matches!((masked(rust), masked(legacy)), (Some(a), Some(b)) if a == b)
}
/// One listed field by its path below the envelope's value (`[]`: every
/// item): set to null where it is; `metricsState`, which one side writes and
/// the other does not, is taken out of both.
fn mask_path(v: &mut J, path: &[&str]) {
    let Some((head, rest)) = path.split_first() else {
        return;
    };
    match v {
        J::Arr(items) if *head == "[]" => items.iter_mut().for_each(|v| mask_path(v, rest)),
        J::Obj(fields) if rest.is_empty() && *head == "metricsState" => {
            fields.retain(|(k, _)| *k != s16(head));
        }
        J::Obj(fields) => {
            if let Some((_, v)) = fields.iter_mut().find(|(k, _)| *k == s16(head)) {
                if rest.is_empty() {
                    *v = J::Null;
                } else {
                    mask_path(v, rest);
                }
            }
        }
        _ => {}
    }
}
/// The listed keys of the envelope's value: `sync` at the top, `lastSeenAgo`
/// on a machine row wherever it sits (`value[]`, `value.node`,
/// `value.machines[].node`).
fn mask(v: &mut J, keys: &[&str], depth: usize) {
    if depth > 4 {
        return;
    }
    match v {
        J::Obj(fields) => {
            for (k, v) in fields.iter_mut() {
                if keys.iter().any(|key| *k == s16(key)) {
                    *v = J::Null;
                } else {
                    mask(v, keys, depth + 1);
                }
            }
        }
        J::Arr(items) => items.iter_mut().for_each(|v| mask(v, keys, depth + 1)),
        _ => {}
    }
}
