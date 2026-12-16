//! Operator-only comparison from the monitoring reader. The target list is
//! fixed by the generation, never supplied by a web or CLI parameter.
use crate::outbound::{fetch, Endpoint};
use daedalus_queries::{observed::Component, scope::Name, Daily};
use std::{
    io,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
pub(crate) fn check() -> io::Result<()> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs();
    let time = Daily::now(now).ok_or_else(|| io::Error::other("clock"))?;
    let mut sources = vec![Component::Zot, Component::Garage, Component::Searxng];
    if let Ok(name) = std::env::var("DAEDALUS_GLUE_BANNER") {
        sources.push(Component::Gluetun(
            Name::parse(&name).ok_or_else(|| io::Error::other("invalid tunnel binding"))?,
        ));
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let mut result = serde_json::Map::new();
            for source in sources {
                let body = tokio::time::timeout(
                    Duration::from_secs(10),
                    fetch(source.address(), Endpoint::Observed(source, time)),
                )
                .await
                .ok()
                .flatten();
                let reading = source.read(time, body.as_deref());
                result.insert(source.name().into(), serde_json::to_value(reading)?);
            }
            println!(
                "{}",
                serde_json::json!({"asOf":time.as_of(),"results":result})
            );
            Ok(())
        })
}
