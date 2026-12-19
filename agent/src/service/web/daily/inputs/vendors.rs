//! The feed reader's vendor answers as tab inputs: the Minecraft and
//! Factorio tabs' public feeds (`gaming/data/{minecraft,factorio}.ts`), the
//! DNS tab's registration (`network/data/dns-registration.ts`) and the
//! Minecraft roster's profiles (`core/site/players.ts` `profileOf`). Each
//! reads the pin or domain the app's own reply carries and asks the reader;
//! a reader with no answer is a failed fill, which keeps the app's value.
use super::{feed, without_partial};
use anyhow::{Context, Result};
use daedalus_queries::release::wire::{Request, VendorQuery, PROFILES};
use serde_json::Value;
use std::path::Path;

async fn vendor(query: VendorQuery) -> Result<Value> {
    let reply = feed(&Request::Vendor(query)).await?;
    anyhow::ensure!(reply.is_object(), "no vendor answer");
    Ok(without_partial(reply))
}

fn text(data: &Value, pointer: &str) -> Result<String> {
    data.pointer(pointer)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .with_context(|| format!("no {pointer}"))
}

/// `latestRelease()`, `paperBuilds(version, build)` and
/// `loadMinecraftUpdate`, for the pinned game and Paper build.
pub(super) async fn minecraft(data: &mut Value, _socket: &Path) -> Result<()> {
    let version = text(data, "/minecraft/version")?;
    let build = text(data, "/minecraft/build")?;
    let reply = vendor(VendorQuery::Minecraft { version, build }).await?;
    data["minecraft"]["latestVersion"] = reply["minecraft"]["latestVersion"].clone();
    data["builds"] = reply["builds"].clone();
    data["update"] = reply["update"].clone();
    Ok(())
}

/// `loadFactorio`'s feed half: Wube's stable headless, the upgrade path,
/// the options, the devs' feed and the wiki's notes.
pub(super) async fn factorio(data: &mut Value, _socket: &Path) -> Result<()> {
    let installed = text(data, "/factorio/installed")?;
    let reply = vendor(VendorQuery::Factorio { installed }).await?;
    data["factorio"]["stable"] = reply["factorio"]["stable"].clone();
    data["factorio"]["behind"] = reply["factorio"]["behind"].clone();
    for key in ["options", "news", "changelog"] {
        data[key] = reply[key].clone();
    }
    Ok(())
}

/// `rdap(domain)`; `expiresOn` is the day in the controller's own zone, as
/// Node's `localDay` is the app's.
pub(super) async fn registration(data: &mut Value, _socket: &Path) -> Result<()> {
    let domain = text(data, "/zone/domain")?;
    let offset_minutes = chrono::Local::now().offset().local_minus_utc() / 60;
    let reply = vendor(VendorQuery::Registration {
        domain,
        offset_minutes,
    })
    .await?;
    data["zone"]["registration"] = reply;
    Ok(())
}

/// `minecraftRoster`'s profile half: `profileOf(uuid)` for every row, asked
/// `PROFILES` at a time, then what the row reads from it. The app leaves
/// each row as a profile of `null` gives (`renamed`, `model` and `head` null,
/// `cape` false).
pub(super) async fn profiles(data: &mut Value, _socket: &Path) -> Result<()> {
    let uuids = data["roster"]
        .as_array()
        .context("no /roster")?
        .iter()
        .map(|row| {
            row["uuid"]
                .as_str()
                .map(str::to_owned)
                .context("a row with no uuid")
        })
        .collect::<Result<Vec<_>>>()?;
    let mut found = Vec::with_capacity(uuids.len());
    for batch in uuids.chunks(PROFILES) {
        let reply = vendor(VendorQuery::Profiles {
            uuids: batch.to_vec(),
        })
        .await?;
        let got = reply["profiles"].as_array().context("no profiles")?;
        anyhow::ensure!(got.len() == batch.len(), "a profile short");
        found.extend(got.iter().cloned());
    }
    apply_profiles(data, &found)
}

/// Each row's `renamed`, `model`, `cape` and `head` from its profile, as
/// `minecraftRoster` maps them.
fn apply_profiles(data: &mut Value, found: &[Value]) -> Result<()> {
    let rows = data["roster"].as_array_mut().context("no /roster")?;
    anyhow::ensure!(rows.len() == found.len(), "a profile short");
    for (row, prof) in rows.iter_mut().zip(found) {
        let now = prof["name"].as_str();
        row["renamed"] = match now {
            Some(n) if row["name"].as_str() != Some(n) => Value::from(n),
            _ => Value::Null,
        };
        row["model"] = prof["model"].clone();
        row["cape"] = Value::Bool(prof["cape"].as_bool().unwrap_or(false));
        row["head"] = prof["head"].clone();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::apply_profiles;
    use serde_json::json;

    #[test]
    fn a_row_reads_its_profile_as_node_does() {
        let mut data = json!({"roster": [
            {"name": "Notch", "uuid": "a", "renamed": null, "model": null, "cape": false, "head": null, "lastSeen": null},
            {"name": "old", "uuid": "b", "renamed": null, "model": null, "cape": false, "head": null, "lastSeen": null},
            {"name": "gone", "uuid": "c", "renamed": null, "model": null, "cape": false, "head": null, "lastSeen": null},
        ]});
        let found = [
            json!({"name": "Notch", "model": "classic", "cape": false, "head": "data:x"}),
            json!({"name": "new", "model": "slim", "cape": true, "head": null}),
            json!(null),
        ];
        apply_profiles(&mut data, &found).unwrap();
        assert_eq!(
            data["roster"],
            json!([
                {"name": "Notch", "uuid": "a", "renamed": null, "model": "classic", "cape": false, "head": "data:x", "lastSeen": null},
                {"name": "old", "uuid": "b", "renamed": "new", "model": "slim", "cape": true, "head": null, "lastSeen": null},
                {"name": "gone", "uuid": "c", "renamed": null, "model": null, "cape": false, "head": null, "lastSeen": null},
            ])
        );
        assert!(apply_profiles(&mut data, &found[..2]).is_err());
    }
}
