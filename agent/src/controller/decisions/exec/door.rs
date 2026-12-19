//! 6.3.4, dormant: the writes Node makes to a machine's row by itself, not
//! on anyone's decision, through the controller once Rust owns the family
//! (`machines.write`, api/wire.rs). Each is the one Node's repository runs
//! on `nodes` today, done on the registry instead, so that at `rust` the
//! controller is the only writer: the controller's sightings
//! (lib/repo/nodes.ts `writeObserved`), a machine's own policy request
//! (`writePolicyRequest`), a phone's device facts (`writeDevice`), and the
//! `nodes` rows of a Mac's log-in and a phone's pairing (lib/repo/enroll.ts
//! `approve`/`restore`, lib/repo/pair.ts `setFacts`). Their tunnels, codes,
//! tickets and tokens stay Node's until 6.4.3.
//!
//! Every write is one run under the owner's fence: admitted, begun, the
//! registry written and journalled for the `nodes` copy, settled. Nothing
//! here is an effect outside the store, so a write either lands whole or
//! answers an error, and its run is settled either way.
use super::{text, Executor, Fence, Image, Request, Store, FAMILY};
use anyhow::{bail, ensure, Context, Result};
use daedalus_store::ownership::Admission;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

/// The kinds of write, as `machines.write` names them.
pub const KINDS: [&str; 7] = [
    "observed",
    "policy_request",
    "runner_pin",
    "device",
    "approve",
    "restore",
    "pair_facts",
];

/// The columns a sighting may move (host/controller/nodes.ts
/// `observedFacts`), by their name in the row.
const OBSERVED: [&str; 7] = [
    "hostname",
    "os",
    "arch",
    "agent_version",
    "mac",
    "lan_ip",
    "last_seen_at",
];

/// A write's caller and moment: who it is recorded under, the request's
/// own key (never reused), and now, as RFC 3339.
pub struct Call<'a> {
    pub fence: Fence<'a>,
    pub principal: &'a str,
    pub key: &'a str,
    pub now: &'a str,
}

/// Runs one write of `kind` on the registry and answers what Node's
/// repository function answers.
pub fn write(store: &mut Store, c: &Call<'_>, kind: &str, input: &Value) -> Result<Value> {
    ensure!(
        c.fence.family == FAMILY && c.fence.executor == Executor::Rust,
        "Rust does not own the machines"
    );
    ensure!(KINDS.contains(&kind), "no write `{kind}`");
    let o = input.as_object().context("the input is an object")?;
    let all = store.machines()?;
    let (rows, answer) = plan(kind, o, &all, c.now)?;
    let operation = format!("machines.write.{kind}");
    let target = match &rows[..] {
        [(id, _)] => id.clone(),
        _ => "box".to_owned(),
    };
    let intent: [u8; 32] =
        Sha256::digest(serde_json::to_vec(&json!({"kind": kind, "input": input}))?).into();
    let request = Request {
        principal: c.principal,
        operation: &operation,
        target: &target,
        key: c.key,
        intent: &intent,
    };
    let run = match store.admit(c.fence, request, true)? {
        Admission::New(run) => run,
        Admission::Existing(_) => bail!("this write ran already"),
    };
    store.begin_effect(c.fence, run, request, true)?;
    let written = if rows.is_empty() {
        Ok(())
    } else {
        crate::controller::link::write_machines(store, c.fence, run, &rows)
    };
    let outcome = if written.is_ok() && !rows.is_empty() {
        daedalus_store::ownership::machines::Settled::Applied
    } else {
        daedalus_store::ownership::machines::Settled::Cancelled
    };
    store.settle(c.fence, run, outcome)?;
    written?;
    Ok(answer)
}

fn find<'a>(all: &'a [Image], id: &str) -> Option<&'a Image> {
    all.iter().find(|i| text(i, "id").as_deref() == Some(id))
}

fn id_of(o: &Map<String, Value>) -> Result<String> {
    let id = o.get("id").and_then(Value::as_str).context("an id")?;
    ensure!(
        id.len() == 16 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
        "an id is 16 lowercase hex digits"
    );
    Ok(id.to_owned())
}

fn string(o: &Map<String, Value>, k: &str) -> Result<String> {
    o.get(k)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .with_context(|| format!("`{k}` is a string"))
}

/// A time as the registry keeps it (decisions' `now`), from any RFC 3339.
fn instant(v: &Value) -> Result<Value> {
    let s = v.as_str().context("a time is a string")?;
    let t = chrono::DateTime::parse_from_rfc3339(s).context("a time is RFC 3339")?;
    Ok(json!(t
        .with_timezone(&chrono::Utc)
        .to_rfc3339_opts(chrono::SecondsFormat::Micros, false)))
}

fn later(a: &Value, b: Option<&Value>) -> bool {
    let at = |v: &Value| {
        v.as_str()
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
    };
    match (at(a), b.and_then(at)) {
        (Some(a), Some(b)) => a > b,
        (Some(_), None) => true,
        _ => false,
    }
}

/// The standing Node's log-in reads and restores: four columns.
const STANDING: [&str; 4] = ["state", "approved_at", "approved_by", "revoked_at"];

/// The rows a write changes (None deletes one) and its answer.
#[allow(clippy::type_complexity)]
fn plan(
    kind: &str,
    o: &Map<String, Value>,
    all: &[Image],
    now: &str,
) -> Result<(Vec<(String, Option<Image>)>, Value)> {
    Ok(match kind {
        // `writeObserved`: each row's moved columns, in one transaction. A
        // sighting older than the row's own is no move.
        "observed" => {
            let rows = o
                .get("rows")
                .and_then(Value::as_array)
                .context("`rows` is a list")?;
            let mut out = vec![];
            for r in rows {
                let r = r.as_object().context("a row is an object")?;
                let id = id_of(r)?;
                let facts = r
                    .get("facts")
                    .and_then(Value::as_object)
                    .context("`facts` is an object")?;
                let Some(mut image) = find(all, &id).cloned() else {
                    continue;
                };
                let mut moved = false;
                for (k, v) in facts {
                    ensure!(
                        OBSERVED.contains(&k.as_str()),
                        "a sighting does not move `{k}`"
                    );
                    if k == "last_seen_at" {
                        if later(v, image.get(k)) {
                            image.insert(k.clone(), instant(v)?);
                            moved = true;
                        }
                        continue;
                    }
                    ensure!(v.is_string(), "`{k}` is a string");
                    if image.get(k) != Some(v) {
                        image.insert(k.clone(), v.clone());
                        moved = true;
                    }
                }
                if moved {
                    out.push((id, Some(image)));
                }
            }
            (out, Value::Null)
        }
        // `writePolicyRequest`: the keys, as the machine, only into an
        // approved row that does not hold them all already.
        "policy_request" => {
            let id = id_of(o)?;
            let set = o
                .get("set")
                .and_then(Value::as_object)
                .context("`set` is an object")?;
            let Some(mut image) = find(all, &id).cloned() else {
                return Ok((vec![], Value::Null));
            };
            let mut policy = image
                .get("policy")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let holds = set.iter().all(|(k, v)| policy.get(k) == Some(v));
            if text(&image, "state").as_deref() != Some("approved") || holds {
                return Ok((vec![], Value::Null));
            }
            policy.extend(set.clone());
            image.insert("policy".into(), Value::Object(policy.clone()));
            image.insert("policy_changed_by".into(), json!(format!("node:{id}")));
            image.insert("policy_changed_at".into(), json!(now));
            let answer = json!({"id": id, "hostname": image.get("hostname"), "policy": policy});
            (vec![(id, Some(image))], answer)
        }
        // Refresh only the archive for a still-enabled runner. A stale
        // replica cannot revive a machine or change its policy switches.
        "runner_pin" => {
            let id = id_of(o)?;
            let Some(mut image) = find(all, &id).cloned() else {
                return Ok((vec![], json!(false)));
            };
            if text(&image, "state").as_deref() != Some("approved")
                || image.get("policy").and_then(|p| p.get("runners")) != Some(&Value::Bool(true))
            {
                return Ok((vec![], json!(false)));
            }
            let pin: crate::link::wire::ProviderPin =
                serde_json::from_value(o.get("pin").context("missing runner pin")?.clone())?;
            crate::node::runners::check_pin(&pin)
                .map_err(|_| anyhow::anyhow!("invalid runner pin"))?;
            let (os, ext) = match text(&image, "os").as_deref() {
                Some("windows") => ("win", "zip"),
                Some("macos") => ("osx", "tar.gz"),
                Some("linux") => ("linux", "tar.gz"),
                _ => bail!("unknown runner platform"),
            };
            let cpu = match text(&image, "arch").as_deref() {
                Some("aarch64" | "arm64") => "arm64",
                Some("amd64" | "x86_64") => "x64",
                _ => bail!("unknown runner architecture"),
            };
            let version = pin
                .version
                .strip_prefix('v')
                .context("invalid runner tag")?;
            ensure!(
                version.split('.').count() == 3
                    && version
                        .split('.')
                        .all(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())),
                "invalid runner version"
            );
            ensure!(
                crate::node::runners::pin_file(&pin)
                    == format!("actions-runner-{os}-{cpu}-{version}.{ext}"),
                "wrong runner archive"
            );
            let policy = image
                .get_mut("policy")
                .and_then(Value::as_object_mut)
                .context("missing policy")?;
            let value = serde_json::to_value(pin)?;
            if policy.get("runnersPin") == Some(&value) {
                return Ok((vec![], json!(false)));
            }
            policy.insert("runnersPin".into(), value);
            image.insert(
                "policy_changed_by".into(),
                json!("daedalus (runner release)"),
            );
            image.insert("policy_changed_at".into(), json!(now));
            (vec![(id, Some(image))], json!(true))
        }
        // `writeDevice`: what a light node last said about itself.
        "device" => {
            let id = id_of(o)?;
            let device = o.get("device").context("`device`")?;
            ensure!(device.is_object(), "`device` is an object");
            let Some(mut image) = find(all, &id).cloned() else {
                return Ok((vec![], Value::Null));
            };
            image.insert("device".into(), device.clone());
            (vec![(id, Some(image))], Value::Null)
        }
        // `enrollStore.approve`: the row approved, answering its standing
        // before; or a new row with the page's facts, answering null.
        "approve" => {
            let id = id_of(o)?;
            let by = string(o, "by")?;
            if let Some(current) = find(all, &id) {
                let prior: Map<String, Value> = STANDING
                    .iter()
                    .map(|k| {
                        (
                            (*k).to_owned(),
                            current.get(*k).cloned().unwrap_or(Value::Null),
                        )
                    })
                    .collect();
                let mut image = current.clone();
                image.insert("state".into(), json!("approved"));
                image.insert("approved_at".into(), json!(now));
                image.insert("approved_by".into(), json!(by));
                image.insert("revoked_at".into(), Value::Null);
                return Ok((vec![(id, Some(image))], Value::Object(prior)));
            }
            let key = string(o, "public_key")?;
            // The key is unique too: Node's insert throws on it.
            ensure!(
                !all.iter()
                    .any(|r| text(r, "public_key").as_deref() == Some(&key)),
                "another machine holds this key"
            );
            let mut image = Image::new();
            image.insert("id".into(), json!(id));
            image.insert("public_key".into(), json!(key));
            image.insert("state".into(), json!("approved"));
            for k in ["hostname", "os", "arch", "agent_version"] {
                image.insert(k.into(), json!(string(o, k)?));
            }
            for k in ["first_seen_at", "last_seen_at", "approved_at"] {
                image.insert(k.into(), json!(now));
            }
            image.insert("approved_by".into(), json!(by));
            image.insert("policy".into(), json!({}));
            for k in [
                "mac",
                "lan_ip",
                "revoked_at",
                "policy_changed_by",
                "policy_changed_at",
                "device",
            ] {
                image.insert(k.into(), Value::Null);
            }
            (vec![(id, Some(image))], Value::Null)
        }
        // `enrollStore.restore`: the standing before a log-in that failed
        // after it, or no row when it made one.
        "restore" => {
            let id = id_of(o)?;
            match o.get("prior") {
                None | Some(Value::Null) => match find(all, &id) {
                    Some(_) => (vec![(id, None)], Value::Null),
                    None => (vec![], Value::Null),
                },
                Some(Value::Object(prior)) => {
                    let Some(mut image) = find(all, &id).cloned() else {
                        return Ok((vec![], Value::Null));
                    };
                    for k in STANDING {
                        let v = prior.get(k).cloned().unwrap_or(Value::Null);
                        let v = match (k, &v) {
                            ("approved_at" | "revoked_at", Value::String(_)) => instant(&v)?,
                            _ => v,
                        };
                        image.insert(k.into(), v);
                    }
                    ensure!(
                        matches!(
                            text(&image, "state").as_deref(),
                            Some("approved" | "revoked")
                        ),
                        "a standing is approved or revoked"
                    );
                    (vec![(id, Some(image))], Value::Null)
                }
                Some(_) => bail!("`prior` is an object or null"),
            }
        }
        // `pairStore.setFacts`: what the phone said at its pairing.
        "pair_facts" => {
            let id = id_of(o)?;
            let Some(mut image) = find(all, &id).cloned() else {
                return Ok((vec![], Value::Null));
            };
            for (k, from) in [
                ("hostname", "hostname"),
                ("os", "os"),
                ("arch", "arch"),
                ("agent_version", "version"),
            ] {
                image.insert(k.into(), json!(string(o, from)?));
            }
            let device = o.get("device").cloned().unwrap_or(Value::Null);
            ensure!(
                device.is_object() || device.is_null(),
                "`device` is an object or null"
            );
            image.insert("device".into(), device);
            (vec![(id, Some(image))], Value::Null)
        }
        _ => bail!("no write `{kind}`"),
    })
}

#[cfg(test)]
mod tests;
