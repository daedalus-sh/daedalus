//! What went wrong in the last month (7.7): each time an address did not
//! answer, how much of each day each one did, and the machine's last day.
//! What was not read is null.
use super::operations::{ignored, output, Context, OpError, Reply};
use super::runs::{now, Owner, Ownership};
use super::{mcp, verdict};
use daedalus_queries::{
    broke::{Days, Outage, Query, Read, LIMIT},
    history::{Chart, History, Lines, LIMIT as LINES},
    Daily,
};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::{future::Future, pin::Pin};

#[derive(Serialize, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Broke {
    /// Seconds since 1970.
    pub checked_at: i64,
    /// The newest first; none under five minutes.
    pub times: Option<Vec<BrokeTime>>,
    pub addresses: Option<Vec<AddressDays>>,
    pub machine: Option<MachineDay>,
}
#[derive(Serialize, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrokeTime {
    pub name: String,
    pub owner: Option<Owner>,
    pub from: i64,
    /// Null while it still does not answer.
    pub to: Option<i64>,
}
#[derive(Serialize, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AddressDays {
    pub name: String,
    pub owner: Option<Owner>,
    /// Thirty days up to now, the oldest first: the share of checks it
    /// answered, null for a day it was not watched.
    pub days: Vec<Option<f64>>,
}
/// Its last 24 hours, the oldest first.
#[derive(Serialize, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MachineDay {
    /// The hottest part, in degrees.
    pub heat: Vec<Option<f64>>,
    /// Per cent.
    pub cpu: Vec<Option<f64>>,
    /// Bytes in use.
    pub memory: Vec<Option<f64>>,
    /// In and out together, in Mbit a second.
    pub network: Vec<Option<f64>>,
}

/// One that ended less than this long ago is not known to be over.
const FRESH: i64 = 600;

fn times(out: Vec<Outage>, now: i64, whose: impl Fn(&str) -> Option<Owner>) -> Vec<BrokeTime> {
    out.into_iter()
        .map(|o| BrokeTime {
            owner: whose(&o.name),
            name: o.name,
            from: o.from as i64,
            to: (now - o.to as i64 > FRESH).then_some(o.to as i64),
        })
        .collect()
}

async fn ask<T: DeserializeOwned>(read: Read, time: Daily) -> Option<T> {
    let socket = mcp::ops::socket("DAEDALUS_METRICS_SOCKET")?;
    let body = super::daily::read_fixed(socket, Query::new(read, time).encode(), LIMIT);
    serde_json::from_slice(&body.await.ok()?).ok()
}
async fn machine(time: Daily) -> Option<MachineDay> {
    let q = History::new(Chart::Vitals, time);
    let socket = mcp::ops::socket("DAEDALUS_METRICS_SOCKET")?;
    let body = super::daily::read_fixed(socket, q.encode(), LINES)
        .await
        .ok()?;
    let mut lines: Lines = q.reply(&body)?;
    let mut line = |k: &str| lines.remove(k).unwrap_or_default();
    Some(MachineDay {
        heat: line("heat"),
        cpu: line("cpu"),
        memory: line("memory"),
        network: line("network"),
    })
}

pub(super) async fn list(ctx: &Context) -> Result<Broke, OpError> {
    let time = mcp::ops::time().ok_or(OpError::Failed)?;
    let own = Ownership::read(ctx).await.ok_or(OpError::Unavailable)?;
    let (published, out, days, machine) = tokio::join!(
        verdict::published(ctx),
        ask::<Vec<Outage>>(Read::Outages, time),
        ask::<Days>(Read::Days, time),
        machine(time),
    );
    let whose = |name: &str| verdict::whose(&own, &published, name);
    let now = now();
    Ok(Broke {
        checked_at: now,
        times: out.map(|o| times(o, now, whose)),
        addresses: days.map(|d| {
            d.into_iter()
                .map(|(name, days)| AddressDays {
                    owner: whose(&name),
                    name,
                    days,
                })
                .collect()
        }),
        machine,
    })
}

pub(super) fn list_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(async move {
        ignored(input);
        output(&list(ctx).await?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_that_goes_on_has_no_end() {
        let now = 1_800_000_000;
        let of = |name: &str, ago: u64| Outage {
            name: name.into(),
            from: now as u64 - ago - 600,
            to: now as u64 - ago,
        };
        let said = times(vec![of("notes", 60), of("photos", 7200)], now, |_| None);
        assert_eq!(said[0].to, None);
        assert_eq!(said[1].to, Some(now - 7200));
    }
}
