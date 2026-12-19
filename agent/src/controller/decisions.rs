//! The decisions about a machine that no other planner here takes:
//! approve, revoke and forget a machine, change its policy, name a phone's
//! watch, turn santree on, restart the session host, run the gateway sync,
//! save this box's own provider policy, and teach a name to the Age of
//! Empires catalogue. Node takes them today (`server/nodes.ts`,
//! `server/aoe.ts`, `core/nodes.ts`); the controller runs them from 6.3.4.
//!
//! Pure, like `machines.rs` and `providers.rs`: `decode` reads an operation's
//! input exactly as Node's validator does (the recorded cases in
//! `decisions/recorded.json` hold the two equal), and `plan` turns it, with
//! what the caller read of the row, into the reply Node gives without a
//! write, or the ordered steps Node takes and the reply they end in. No
//! store, transport or root verb here: the executor that runs the steps
//! lands with the ownership transfer. A role is never checked here; every
//! one of these is an administrator's, checked before the input is read.
//!
//! Two of Node's own decisions about the input are kept as they are: an
//! object key Node does not read is ignored (its `obj` decoder never refuses
//! one), and a key `"__proto__"` in a model list vanishes, as it does when
//! JavaScript assigns it. The order of the keys a patch clears may differ
//! from Node's (the input's own order is gone once parsed); clearing keys
//! commutes.
use crate::api::wire::valid_node_id;
use serde_json::{json, Map, Value};

/// `CHOSEN_KINDS` and the ids `lib/hardware/catalog.ts` lists for them, and
/// its finishes. The recorded cases carry the catalog's own lists, and a
/// test holds these equal to them.
pub const HARDWARE: &[(&str, &[&str])] = &[
    ("case", &["jonsbo-n4", "nzxt-s340"]),
    (
        "cooler",
        &["noctua-nh-l9x65", "thermalright-phantom-spirit-120-se"],
    ),
    ("psu", &["evga-supernova-650-gm", "msi-mpg-a1000g-pcie5"]),
];
pub const FINISHES: &[&str] = &["space-black", "silver"];
/// `PROVIDER_KINDS` (lib/providers/kinds.ts).
const PROVIDER_KINDS: &[&str] = &["lemonade", "subgen"];
/// `MODEL_MODES` (lib/providers/policy.ts).
const MODEL_MODES: &[&str] = &[
    "chat",
    "embedding",
    "rerank",
    "audio_transcription",
    "audio_speech",
    "image_generation",
    "image_edit",
    "decisions",
];
/// `POLICY_KEYS` (lib/agent/policy-patch.ts): what a page may set or clear.
const POLICY_KEYS: &[&str] = &[
    "displayName",
    "name",
    "pinAddress",
    "providers",
    "claudeWorkdir",
    "hardware",
    "awakeHold",
    "claudeRemoteControl",
    "santree",
    "alertLinkDown",
    "runners",
    "runnersParallel",
    "gameReaders",
    "agentPin",
];
/// `LIFECYCLE_KEYS`: a provider's keys the install and power flows own.
const LIFECYCLE_KEYS: &[&str] = &["pin", "wanted", "alwaysOn"];
/// `LEMONADE_RELEASES` (lib/providers/lemonade-release.ts).
const LEMONADE_RELEASES: &str = "https://github.com/lemonade-sdk/lemonade/releases/download/";
/// `MAX_INSTALLER`: 2^31 bytes.
const MAX_INSTALLER: f64 = 2_147_483_648.0;
/// `MAX_PARALLEL` (lib/runners.ts).
const MAX_PARALLEL: f64 = 4.0;
/// `NAME_MAX` of a display name and of a watch's name.
const NAME_MAX: usize = 40;
/// `PATH_MAX` of `claudeWorkdir`.
const PATH_MAX: usize = 260;
/// `BOX_PROVIDERS_KEY` (lib/providers/policy.ts): the settings row.
pub const BOX_PROVIDERS_KEY: &str = "providers.box";
/// `AGENT_PIN_FLOOR` (lib/agent/policy-patch.ts): the first agent release
/// that reads the box's apply (node/update/ `PIN_FLOOR`).
const AGENT_PIN_FLOOR: [u64; 3] = [0, 39, 0];

// ── JavaScript's strings ────────────────────────────────────────────────────

/// `\s`, and what `trim()` strips: ECMAScript's WhiteSpace and
/// LineTerminator. Not Rust's `char::is_whitespace`, which takes U+0085 and
/// leaves U+FEFF.
fn js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}
fn trim(s: &str) -> &str {
    s.trim_matches(js_space)
}
/// `s.trim().replace(/\s+/g, ' ')`.
fn one_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut gap = false;
    for c in trim(s).chars() {
        if js_space(c) {
            gap = true;
        } else {
            if gap {
                out.push(' ');
                gap = false;
            }
            out.push(c);
        }
    }
    out
}
/// `.length`: UTF-16 code units.
fn units(s: &str) -> usize {
    s.encode_utf16().count()
}
/// `hasControlChar` (lib/agent/policy.ts): C0, DEL and C1.
fn control(s: &str) -> bool {
    s.chars()
        .any(|c| (c as u32) <= 0x1f || (0x7f..=0x9f).contains(&(c as u32)))
}
/// `Number.isInteger`.
fn integer(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite() && n.trunc() == *n)
}
fn text<'a>(v: Option<&'a Value>, what: &str) -> Result<&'a str, String> {
    v.and_then(Value::as_str)
        .ok_or_else(|| format!("{what} must be text"))
}
/// `typeof v === 'object' && v !== null`: an array is one too. Its keys are
/// its indices, which no key read here ever is, so it reads as empty.
fn object(v: &Value) -> Option<Map<String, Value>> {
    match v {
        Value::Object(o) => Some(o.clone()),
        Value::Array(items) => Some(
            (0..items.len())
                .map(|i| (i.to_string(), items[i].clone()))
                .collect(),
        ),
        _ => None,
    }
}
/// A JSON object proper: `obj`'s check, which refuses an array.
fn record(v: &Value) -> Option<&Map<String, Value>> {
    v.as_object()
}

// ── the fields ──────────────────────────────────────────────────────────────

/// `nodeIdField`.
fn node_id(v: Option<&Value>) -> Result<String, String> {
    match v.and_then(Value::as_str) {
        Some(id) if valid_node_id(id) => Ok(id.to_owned()),
        _ => Err("expected a node id".into()),
    }
}
/// `NODE_NAME_RE` (lib/nodes-file.ts): `^[a-z0-9]([a-z0-9-]{0,30}[a-z0-9])?$`.
fn node_name(s: &str) -> bool {
    let b = s.as_bytes();
    let edge = |c: &u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    (1..=32).contains(&b.len())
        && edge(&b[0])
        && edge(&b[b.len() - 1])
        && b.iter().all(|c| edge(c) || *c == b'-')
}
/// `ALIAS_RE` (lib/providers/policy.ts): `^[a-z0-9][a-z0-9._-]{0,62}$`.
fn alias(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=63).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(c))
}
/// `CALENDAR_TAG` (lib/release-tags.ts): `^v(\d{4}\.\d{1,2}\.\d+)$`.
fn calendar_tag(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('v') else {
        return false;
    };
    let parts: Vec<&str> = rest.split('.').collect();
    matches!(parts.as_slice(), [y, w, n]
        if y.len() == 4 && (1..=2).contains(&w.len()) && !n.is_empty()
            && [y, w, n].iter().all(|p| p.bytes().all(|b| b.is_ascii_digit())))
}

/// `modelPolicies` (lib/providers/policy.ts).
pub fn model_policies(v: &Value) -> Result<Map<String, Value>, String> {
    let Value::Object(models) = v else {
        return Err("models must be an object keyed by model id".into());
    };
    let mut out = Map::new();
    for (id, raw) in models {
        if id.is_empty() || units(id) > 200 {
            return Err("a model id must be 1 to 200 characters".into());
        }
        let r = object(raw).ok_or_else(|| format!("models.{id} must be an object"))?;
        let mut p = Map::new();
        if let Some(a) = r.get("alias") {
            let a = text(Some(a), &format!("models.{id}.alias"))?;
            let a = trim(a).to_lowercase();
            if !a.is_empty() {
                if !alias(&a) {
                    return Err(format!("models.{id}.alias is not an alias"));
                }
                p.insert("alias".into(), Value::String(a));
            }
        }
        if let Some(offer) = r.get("offer") {
            let offer = offer
                .as_bool()
                .ok_or_else(|| format!("models.{id}.offer must be true or false"))?;
            p.insert("offer".into(), Value::Bool(offer));
        }
        if let Some(mode) = r.get("mode") {
            match mode.as_str() {
                Some(m) if MODEL_MODES.contains(&m) => {
                    p.insert("mode".into(), mode.clone());
                }
                _ => return Err(format!("models.{id}.mode is not a mode the gateway knows")),
            }
        }
        // `out[id] = p` with id `__proto__` sets the prototype: no key.
        if !p.is_empty() && id != "__proto__" {
            out.insert(id.clone(), Value::Object(p));
        }
    }
    Ok(out)
}

/// `checkPin` (lib/providers/lemonade-release.ts).
fn provider_pin(v: &Value, path: &str) -> Result<Value, String> {
    let p = object(v).ok_or_else(|| format!("{path} must be an object"))?;
    let version = p
        .get("version")
        .and_then(Value::as_str)
        .filter(|v| calendar_tag(v))
        .ok_or_else(|| format!("{path}.version is not a release tag"))?;
    let asset = p
        .get("url")
        .and_then(Value::as_str)
        .and_then(|u| {
            u.strip_prefix(LEMONADE_RELEASES)?
                .strip_prefix(version)?
                .strip_prefix('/')
        })
        .filter(|a| {
            let b = a.as_bytes();
            !b.is_empty()
                && (b[0].is_ascii_alphanumeric() || b"_+-".contains(&b[0]))
                && b.iter()
                    .all(|c| c.is_ascii_alphanumeric() || b"._+-".contains(c))
        });
    if asset.is_none() {
        return Err(format!("{path}.url is not one of {version}'s assets"));
    }
    let size = p
        .get("size")
        .and_then(integer)
        .filter(|s| *s > 0.0 && *s <= MAX_INSTALLER)
        .ok_or_else(|| format!("{path}.size is not an installer's size"))?;
    let sha256 = p
        .get("sha256")
        .and_then(Value::as_str)
        .filter(|h| h.len() == 64 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .ok_or_else(|| format!("{path}.sha256 is not 64 lowercase hex characters"))?;
    Ok(json!({
        "version": version,
        "url": p["url"],
        "size": size as u64,
        "sha256": sha256,
    }))
}

/// A hardware choice that is given: `undefined`, `null` and `''` are none.
fn chosen(v: Option<&Value>) -> Option<&Value> {
    match v {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.is_empty() => None,
        other => other,
    }
}

/// `releaseVersion` (lib/agent/policy-patch.ts): `<major>.<minor>.<patch>`,
/// each a number without a leading zero, as a release's tag names it.
pub fn release_version(s: &str) -> Option<[u64; 3]> {
    if s.len() > 32 {
        return None;
    }
    let parts: Vec<&str> = s.split('.').collect();
    let [a, b, c] = parts.as_slice() else {
        return None;
    };
    let n = |p: &str| -> Option<u64> {
        let leading = p.len() > 1 && p.starts_with('0');
        (!p.is_empty() && !leading && p.bytes().all(|b| b.is_ascii_digit()))
            .then(|| p.parse().ok())
            .flatten()
    };
    Some([n(a)?, n(b)?, n(c)?])
}

/// `checkedPolicy` (lib/agent/policy-patch.ts): the checked values of the
/// keys a page sent.
fn checked_policy(o: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut policy = Map::new();
    if let Some(v) = o.get("displayName") {
        let name = one_line(text(Some(v), "displayName")?);
        if units(&name) > NAME_MAX {
            return Err(format!("displayName is longer than {NAME_MAX}"));
        }
        if control(&name) {
            return Err("displayName has a control character".into());
        }
        if !name.is_empty() {
            policy.insert("displayName".into(), Value::String(name));
        }
    }
    if let Some(v) = o.get("name") {
        let label = trim(text(Some(v), "name")?).to_lowercase();
        if !label.is_empty() {
            if !node_name(&label) {
                return Err("name must be a DNS label".into());
            }
            policy.insert("name".into(), Value::String(label));
        }
    }
    if let Some(v) = o.get("pinAddress") {
        match v {
            Value::Bool(true) => {
                policy.insert("pinAddress".into(), Value::Bool(true));
            }
            Value::Bool(false) => {}
            _ => return Err("pinAddress must be true or false".into()),
        }
    }
    if let Some(v) = o.get("providers") {
        let given = object(v).ok_or("providers must be an object")?;
        let mut providers = Map::new();
        for (kind, raw) in &given {
            if !PROVIDER_KINDS.contains(&kind.as_str()) {
                return Err(format!("providers.{kind} is not a provider kind"));
            }
            let r = object(raw).ok_or_else(|| format!("providers.{kind} must be an object"))?;
            let port = r
                .get("port")
                .and_then(integer)
                .filter(|p| (1.0..=65535.0).contains(p))
                .ok_or_else(|| format!("providers.{kind}.port must be a port number"))?;
            let offer = r
                .get("offer")
                .and_then(Value::as_bool)
                .ok_or_else(|| format!("providers.{kind}.offer must be true or false"))?;
            let wanted = r.get("wanted");
            if wanted.is_some_and(|w| w != "start" && w != "stop") {
                return Err(format!("providers.{kind}.wanted must be start or stop"));
            }
            let always_on = r.get("alwaysOn");
            if always_on.is_some_and(|a| !a.is_boolean()) {
                return Err(format!("providers.{kind}.alwaysOn must be true or false"));
            }
            let mut p = Map::new();
            p.insert("port".into(), json!(port as u16));
            p.insert("offer".into(), Value::Bool(offer));
            if let Some(models) = r.get("models") {
                p.insert("models".into(), Value::Object(model_policies(models)?));
            }
            if let Some(pin) = r.get("pin") {
                p.insert(
                    "pin".into(),
                    provider_pin(pin, &format!("providers.{kind}.pin"))?,
                );
            }
            if let Some(w) = wanted {
                p.insert("wanted".into(), w.clone());
            }
            if let Some(a) = always_on {
                p.insert("alwaysOn".into(), a.clone());
            }
            providers.insert(kind.clone(), Value::Object(p));
        }
        if !providers.is_empty() {
            policy.insert("providers".into(), Value::Object(providers));
        }
    }
    if let Some(v) = o.get("claudeWorkdir") {
        let dir = trim(text(Some(v), "claudeWorkdir")?);
        if units(dir) > PATH_MAX {
            return Err(format!("claudeWorkdir is longer than {PATH_MAX}"));
        }
        if dir.contains(['\r', '\n']) {
            return Err("claudeWorkdir must be one line".into());
        }
        if !dir.is_empty() {
            policy.insert("claudeWorkdir".into(), Value::String(dir.to_owned()));
        }
    }
    if let Some(v) = o.get("hardware") {
        let h = object(v).ok_or("hardware must be an object")?;
        let mut hardware = Map::new();
        for (kind, parts) in HARDWARE {
            if let Some(id) = chosen(h.get(*kind)) {
                match id.as_str() {
                    Some(id) if parts.contains(&id) => {
                        hardware.insert((*kind).into(), Value::String(id.into()));
                    }
                    _ => return Err(format!("{kind}: not a part the catalog knows")),
                }
            }
        }
        if let Some(finish) = chosen(h.get("finish")) {
            match finish.as_str() {
                Some(f) if FINISHES.contains(&f) => {
                    hardware.insert("finish".into(), Value::String(f.into()));
                }
                _ => return Err("finish: not a colour the catalog knows".into()),
            }
        }
        if !hardware.is_empty() {
            policy.insert("hardware".into(), Value::Object(hardware));
        }
    }
    if let Some(v) = o.get("agentPin") {
        let pin = trim(text(Some(v), "agentPin")?);
        if !pin.is_empty() {
            let n = release_version(pin)
                .ok_or("agentPin must be a release's version: <major>.<minor>.<patch>")?;
            if n < AGENT_PIN_FLOOR {
                return Err(
                    "agentPin is older than 0.39.0, the first release that reads it".into(),
                );
            }
            policy.insert("agentPin".into(), Value::String(pin.to_owned()));
        }
    }
    if let Some(v) = o.get("runnersParallel") {
        let n = integer(v)
            .filter(|n| (1.0..=MAX_PARALLEL).contains(n))
            .ok_or("runnersParallel must be 1 to 4")?;
        policy.insert("runnersParallel".into(), json!(n as u8));
    }
    for k in [
        "awakeHold",
        "claudeRemoteControl",
        "santree",
        "alertLinkDown",
        "runners",
        "gameReaders",
    ] {
        if let Some(v) = o.get(k) {
            let b = v
                .as_bool()
                .ok_or_else(|| format!("{k} must be true or false"))?;
            policy.insert(k.into(), Value::Bool(b));
        }
    }
    Ok(policy)
}

/// `keepLifecycle`: a providers value about to be stored, with each kind's
/// lifecycle keys the patch leaves out kept from the row, so a port edit
/// never undoes an install or a power change made since the page loaded.
pub fn keep_lifecycle(stored: Option<&Value>, set: &Value) -> Value {
    let (Some(Value::Object(stored)), Value::Object(set)) = (stored, set) else {
        return set.clone();
    };
    let mut out = set.clone();
    for (kind, next) in set {
        let (Some(Value::Object(was)), Value::Object(next)) = (stored.get(kind), next) else {
            continue;
        };
        let mut kept = next.clone();
        for k in LIFECYCLE_KEYS {
            if !next.contains_key(*k) {
                if let Some(v) = was.get(*k) {
                    kept.insert((*k).into(), v.clone());
                }
            }
        }
        out.insert(kind.clone(), Value::Object(kept));
    }
    Value::Object(out)
}

// ── the operations ──────────────────────────────────────────────────────────

/// An operation's input, as Node's validator leaves it.
#[derive(Debug, Clone, PartialEq)]
pub enum Decoded {
    Approve {
        id: String,
    },
    Revoke {
        id: String,
    },
    Forget {
        id: String,
    },
    /// `nodePolicyPatch`: the keys to set, checked, and the keys to clear.
    Policy {
        id: String,
        set: Map<String, Value>,
        unset: Vec<String>,
    },
    /// `accessoryNamePatch`: an empty name goes back to the reported one.
    WatchName {
        phone: String,
        name: String,
    },
    GrantSantree {
        id: String,
        fingerprint: String,
    },
    /// Answered without a write: santree's over-long key.
    Answer(Value),
    RestartSessionHost,
    GatewaySync,
    /// `boxProviders`: subgen offered or not, and its alias.
    BoxProviders {
        offer: bool,
        alias: String,
    },
    /// `teachAoeNameFn`: an id the community datasets do not name.
    AoeName {
        kind: String,
        id: u64,
        name: String,
    },
}

/// The operations of this file, by id.
pub const OPERATIONS: &[&str] = &[
    "nodes.approve_node",
    "nodes.revoke_node",
    "nodes.forget_node",
    "machine.policy",
    "nodes.save_accessory_name",
    "nodes.grant_santree",
    "nodes.restart_session_host",
    "nodes.run_gateway_sync",
    "nodes.save_box_providers",
    "aoe.name",
];

/// The input of operation `id`, as Node's validator reads it; `Err` is
/// Node's refusal (the reply is then the empty 500).
pub fn decode(id: &str, input: &Value) -> Result<Decoded, String> {
    match id {
        "nodes.approve_node" | "nodes.revoke_node" | "nodes.forget_node" => {
            let o = record(input).ok_or("expected a node id")?;
            let node = node_id(o.get("id"))?;
            Ok(match id {
                "nodes.approve_node" => Decoded::Approve { id: node },
                "nodes.revoke_node" => Decoded::Revoke { id: node },
                _ => Decoded::Forget { id: node },
            })
        }
        "machine.policy" => policy_patch(input),
        "nodes.save_accessory_name" => watch_name(input),
        "nodes.grant_santree" => {
            let o = record(input).ok_or("expected a node id and its key")?;
            let node = node_id(o.get("id"))?;
            let fingerprint = text(o.get("fingerprint"), "fingerprint")?;
            if units(fingerprint) > 100 {
                return Ok(Decoded::Answer(
                    json!({"ok": false, "reason": "That is not a key."}),
                ));
            }
            Ok(Decoded::GrantSantree {
                id: node,
                fingerprint: fingerprint.to_owned(),
            })
        }
        // No validator: the input is never read.
        "nodes.restart_session_host" => Ok(Decoded::RestartSessionHost),
        "nodes.run_gateway_sync" => Ok(Decoded::GatewaySync),
        "nodes.save_box_providers" => box_providers(input),
        "aoe.name" => aoe_name(input),
        _ => Err("not an operation of this planner".into()),
    }
}

fn policy_patch(data: &Value) -> Result<Decoded, String> {
    let get = |k: &str| data.as_object().and_then(|o| o.get(k));
    let id = node_id(get("id"))?;
    let raw = match get("set") {
        None | Some(Value::Null) => Map::new(),
        Some(v) => object(v).ok_or("expected the keys to set")?,
    };
    let raw_unset = match get("unset") {
        None | Some(Value::Null) => vec![],
        Some(Value::Array(keys)) => keys.clone(),
        Some(_) => return Err("unset must be a list of keys".into()),
    };
    let mut unset: Vec<String> = vec![];
    for k in &raw_unset {
        match k.as_str() {
            Some(k) if POLICY_KEYS.contains(&k) => unset.push(k.to_owned()),
            _ => return Err("unset: not a policy key".into()),
        }
    }
    if let Some(k) = raw.keys().find(|k| !POLICY_KEYS.contains(&k.as_str())) {
        return Err(format!("{k} is not a policy key"));
    }
    let set = checked_policy(&raw)?;
    if set.get("santree") == Some(&Value::Bool(true)) {
        return Err("santree is turned on through its confirmation, never a policy patch".into());
    }
    // A key given and emptied (a name cleared) goes back to its default.
    unset.extend(raw.keys().filter(|k| !set.contains_key(*k)).cloned());
    let mut seen = std::collections::HashSet::new();
    unset.retain(|k| seen.insert(k.clone()) && !set.contains_key(k));
    if set.is_empty() && unset.is_empty() {
        return Err("nothing to change".into());
    }
    Ok(Decoded::Policy { id, set, unset })
}

/// `accessoryNamePatch` (lib/agent/accessory.ts): a watch's id is its
/// phone's node id and `.watch`.
fn watch_name(data: &Value) -> Result<Decoded, String> {
    let get = |k: &str| data.as_object().and_then(|o| o.get(k));
    let phone = get("id")
        .and_then(Value::as_str)
        .and_then(|id| id.strip_suffix(".watch"))
        .filter(|p| valid_node_id(p))
        .ok_or("expected a watch’s id")?;
    let name = one_line(text(get("name"), "name")?);
    if units(&name) > NAME_MAX {
        return Err(format!("name is longer than {NAME_MAX}"));
    }
    if control(&name) {
        return Err("name has a control character".into());
    }
    Ok(Decoded::WatchName {
        phone: phone.to_owned(),
        name,
    })
}

/// `boxProviders` (server/nodes.ts).
fn box_providers(data: &Value) -> Result<Decoded, String> {
    let s = object(data)
        .ok_or("expected a policy")?
        .get("subgen")
        .and_then(object)
        .ok_or("expected subgen")?;
    let offer = s
        .get("offer")
        .and_then(Value::as_bool)
        .ok_or("subgen.offer must be true or false")?;
    let a = trim(text(s.get("alias"), "subgen.alias")?).to_lowercase();
    let checked = model_policies(&json!({"whisper": {"alias": a}}))?;
    let alias = checked
        .get("whisper")
        .and_then(|w| w.get("alias"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    Ok(Decoded::BoxProviders { offer, alias })
}

/// `teachAoeNameFn`'s validator, `obj({kind, id: int, name: str})`, and its
/// handler's own check.
fn aoe_name(data: &Value) -> Result<Decoded, String> {
    let o = record(data).ok_or("expected { kind, id, name }")?;
    let kind = match o.get("kind").and_then(Value::as_str) {
        Some(k @ ("unit" | "building" | "tech" | "civ" | "map")) => k.to_owned(),
        _ => return Err("expected { kind, id, name }".into()),
    };
    // `int`: a safe integer, -0 read as 0; the handler refuses a negative.
    let id = o
        .get("id")
        .and_then(integer)
        .filter(|n| n.abs() <= 9_007_199_254_740_991.0)
        .ok_or("expected { kind, id, name }")?;
    let name = text(o.get("name"), "name")?;
    if id < 0.0 || units(name) > 80 {
        return Err("an id and a name up to 80 letters".into());
    }
    Ok(Decoded::AoeName {
        kind,
        id: id as u64,
        name: name.to_owned(),
    })
}

// ── the plan ────────────────────────────────────────────────────────────────

/// What the caller read before planning: the row the operation names, and
/// the facts Node reads beside it.
#[derive(Debug, Clone, Default)]
pub struct View {
    pub row: Option<Row>,
    /// Whether the machine logged in with a tunnel of its own (`hasTunnel`).
    pub tunnel: bool,
    /// The hostname of another approved machine already called the name a
    /// patch sets (`netNameTakenBy`).
    pub name_taken_by: Option<String>,
    /// Whether this box runs a session host (`readSessionHost` not null).
    pub session_host: bool,
}
/// One `nodes` row, as far as a decision reads it.
#[derive(Debug, Clone)]
pub struct Row {
    pub approved: bool,
    /// A phone or tablet (`isLightOs`).
    pub light: bool,
    /// `fingerprintOf(publicKey)`.
    pub fingerprint: String,
    pub public_key: String,
    pub santree: bool,
    /// The row's `policy.providers`, for `keepLifecycle`.
    pub providers: Option<Value>,
    /// Its kept device facts list a watch (`watchOf(keptDeviceFacts(…))`).
    pub watch: bool,
    /// The agent release the machine last said it runs (its hello's
    /// `agent_version`), without build metadata; None when unknown.
    pub agent_version: Option<String>,
}

/// One thing Node does, in the order it does them.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// `dropNodeToken`: a phone's API token, the credential first. A table
    /// that cannot be written is logged and the decision goes on.
    DropToken { id: String },
    /// `setApproved`: approved, by whom and when, `revokedAt` cleared.
    SetApproved { id: String },
    /// `nodes.get` of the key the controller holds pending, then
    /// `insertEnrolled` from it: a new approved row, unless the key has one
    /// (it answers false then).
    Enroll { id: String },
    /// `setRevoked`.
    SetRevoked { id: String },
    /// `syncDesired`, its answer awaited: the machine hears it first.
    SyncNow,
    /// `releaseTunnel`: its wg-easy client and its enrollment's tunnel.
    ReleaseTunnel { id: String },
    /// `deleteNode`.
    DeleteNode { id: String },
    /// `writePolicy`: `(policy - unset…) || set`, recorded under the actor.
    WritePolicy {
        id: String,
        set: Map<String, Value>,
        unset: Vec<String>,
    },
    /// `writeSantreeOn`: only while the row is approved and holds this key.
    SantreeOn { id: String, public_key: String },
    /// `refreshRunnerPins`: a machine just given runners holds no release
    /// of GitHub's runner yet. A failure is ignored.
    RefreshRunnerPins,
    /// `afterDecision`: the DHCP lines, then a desired sync and a gateway
    /// sync asked for, neither awaited.
    AfterDecision,
    /// The root helper's `session-host-restart`, awaited; its answer is the
    /// reply.
    RestartSessionHost,
    /// `syncGateway`, awaited; its summary is the reply.
    GatewaySync,
    /// The settings row `providers.box`, whole.
    WriteSetting { key: &'static str, value: Value },
    /// `requestGatewaySync`: one sync, debounced, not awaited.
    RequestGatewaySync,
    /// `teach`: the name saved for every game from now on; an empty name
    /// forgets the one saved.
    TeachAoeName { kind: String, id: u64, name: String },
    /// A request to the controller's own API, as Node's `controller.call`
    /// names it: a verb the registry delivers to a machine, or the
    /// controller's own (machines.rs, providers.rs).
    Forward { method: &'static str, params: Value },
}

/// What a plan answers once its steps ran.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// This value.
    Is(Value),
    /// `{ ok }`, `ok` the answer of the write at this index of the steps
    /// (whether it changed a row).
    OkOf(usize),
    /// The own answer of the step at this index (the root helper's, the
    /// gateway sync's summary).
    AnswerOf(usize),
}

/// A decision's plan: the steps in order and what Node answers after them.
/// The executor reads the view and runs the writes in one transaction, so a
/// write the view says will change a row does; should one change none all
/// the same (a row gone between the read and the write), the reply is
/// `if_gone` when there is one.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub steps: Vec<Step>,
    pub reply: Reply,
    pub if_gone: Option<Value>,
}
impl Plan {
    fn answer(value: Value) -> Self {
        Self {
            steps: vec![],
            reply: Reply::Is(value),
            if_gone: None,
        }
    }
}

/// The plan for a decoded operation, from what the caller read. `Err` is a
/// refusal Node throws (an empty 500); a refusal Node answers is a plan
/// without steps.
pub fn plan(op: Decoded, view: &View) -> Result<Plan, String> {
    let ok = |b: bool| json!({ "ok": b });
    let exists = view.row.is_some();
    Ok(match op {
        Decoded::Answer(v) => Plan::answer(v),
        Decoded::Approve { id } => {
            // A revoke deleted a phone's tunnel and token: approval alone
            // brings back neither.
            if view.row.as_ref().is_some_and(|r| r.light) {
                return Err("Pair the device again with “Add a phone or tablet”.".into());
            }
            let mut steps = vec![Step::SetApproved { id: id.clone() }, Step::AfterDecision];
            // A row approves; with none, the key the controller holds
            // pending becomes one, and whether it did is the answer.
            let reply = if exists {
                Reply::Is(ok(true))
            } else {
                steps.extend([Step::Enroll { id }, Step::AfterDecision]);
                Reply::OkOf(2)
            };
            Plan {
                steps,
                reply,
                if_gone: None,
            }
        }
        Decoded::Revoke { id } => {
            let mut steps = vec![
                Step::DropToken { id: id.clone() },
                Step::SetRevoked { id: id.clone() },
                Step::AfterDecision,
            ];
            if exists && view.tunnel {
                // Told first, through the tunnel, so the machine forgets its
                // log-in rather than dialling a tunnel that is gone.
                steps.extend([Step::SyncNow, Step::ReleaseTunnel { id }]);
            }
            Plan {
                steps,
                reply: Reply::Is(ok(exists)),
                if_gone: None,
            }
        }
        Decoded::Forget { id } => {
            let mut steps = vec![Step::DropToken { id: id.clone() }];
            if view.tunnel {
                if exists {
                    steps.extend([Step::SetRevoked { id: id.clone() }, Step::SyncNow]);
                }
                steps.push(Step::ReleaseTunnel { id: id.clone() });
            }
            steps.extend([Step::DeleteNode { id }, Step::AfterDecision]);
            Plan {
                steps,
                reply: Reply::Is(ok(exists)),
                if_gone: None,
            }
        }
        Decoded::Policy { id, mut set, unset } => {
            // An apply never downgrades (node/update/): never older than the
            // release the machine last said it runs.
            if let (Some(Value::String(pin)), Some(running)) = (
                set.get("agentPin"),
                view.row
                    .as_ref()
                    .and_then(|r| r.agent_version.as_deref())
                    .and_then(release_version),
            ) {
                if release_version(pin).is_some_and(|p| p < running) {
                    return Err(format!(
                        "agentPin {pin} is older than the release this machine runs: an apply never downgrades"
                    ));
                }
            }
            if let Some(Value::String(name)) = set.get("name") {
                if let Some(taken) = &view.name_taken_by {
                    return Err(format!(
                        "\"{name}\" is already {taken}'s name on the network"
                    ));
                }
            }
            if let Some(providers) = set.get("providers") {
                let kept = keep_lifecycle(
                    view.row.as_ref().and_then(|r| r.providers.as_ref()),
                    providers,
                );
                set.insert("providers".into(), kept);
            }
            let runners = set.get("runners") == Some(&Value::Bool(true));
            let mut steps = vec![Step::WritePolicy { id, set, unset }];
            if runners {
                steps.push(Step::RefreshRunnerPins);
            }
            steps.push(Step::AfterDecision);
            Plan {
                steps,
                reply: Reply::Is(ok(exists)),
                if_gone: Some(ok(false)),
            }
        }
        Decoded::WatchName { phone, name } => {
            let none = || json!({"ok": false, "reason": "No such watch: its iPhone reports none."});
            match &view.row {
                Some(r) if r.approved && r.light && r.watch => {}
                _ => return Ok(Plan::answer(none())),
            }
            let (set, unset) = if name.is_empty() {
                (Map::new(), vec!["watchName".to_owned()])
            } else {
                let mut set = Map::new();
                set.insert("watchName".into(), Value::String(name));
                (set, vec![])
            };
            Plan {
                steps: vec![Step::WritePolicy {
                    id: phone,
                    set,
                    unset,
                }],
                reply: Reply::Is(json!({"ok": true, "value": true})),
                if_gone: Some(json!({"ok": false, "reason": "No such watch: its iPhone is gone."})),
            }
        }
        Decoded::GrantSantree { id, fingerprint } => {
            let refuse = |reason: &str| Ok(Plan::answer(json!({"ok": false, "reason": reason})));
            let Some(r) = view.row.as_ref().filter(|r| r.approved) else {
                return refuse("This machine is not approved.");
            };
            if r.light {
                return refuse("A phone or tablet runs no santree.");
            }
            if r.fingerprint != fingerprint {
                return refuse("This machine has another key now; reload the page.");
            }
            if r.santree {
                return Ok(Plan::answer(json!({"ok": true, "already": true})));
            }
            if !view.session_host {
                return refuse("This box runs no session host, so santree has nowhere to go.");
            }
            Plan {
                steps: vec![
                    Step::SantreeOn {
                        id,
                        public_key: r.public_key.clone(),
                    },
                    Step::SyncNow,
                ],
                reply: Reply::Is(json!({"ok": true, "already": false})),
                if_gone: Some(
                    json!({"ok": false, "reason": "This machine changed; reload the page."}),
                ),
            }
        }
        Decoded::RestartSessionHost => Plan {
            steps: vec![Step::RestartSessionHost],
            reply: Reply::AnswerOf(0),
            if_gone: None,
        },
        Decoded::GatewaySync => Plan {
            steps: vec![Step::GatewaySync],
            reply: Reply::AnswerOf(0),
            if_gone: None,
        },
        Decoded::BoxProviders { offer, alias } => {
            let models = if alias.is_empty() {
                json!({})
            } else {
                json!({"whisper": {"alias": alias}})
            };
            Plan {
                steps: vec![
                    Step::WriteSetting {
                        key: BOX_PROVIDERS_KEY,
                        value: json!({"subgen": {"offer": offer, "models": models}}),
                    },
                    Step::RequestGatewaySync,
                ],
                reply: Reply::Is(ok(true)),
                if_gone: None,
            }
        }
        Decoded::AoeName { kind, id, name } => Plan {
            steps: vec![Step::TeachAoeName { kind, id, name }],
            reply: Reply::Is(ok(true)),
            if_gone: None,
        },
    })
}

pub mod exec;
#[cfg(test)]
mod tests;
