//! The feed reader's vendor answers as tab inputs: the Minecraft and
//! Factorio tabs' public feeds (`gaming/data/{minecraft,factorio}.ts`) and
//! the DNS tab's registration (`network/data/dns-registration.ts`). Each
//! reads the pin or domain the app's own reply carries and asks the reader;
//! a reader with no answer is a failed fill, which keeps the app's value.
use super::{feed, without_partial};
use anyhow::{Context, Result};
use daedalus_queries::release::wire::{Request, VendorQuery};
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
