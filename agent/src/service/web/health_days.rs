//! How one service was (7.7): thirty days of whether it answered, and the
//! last day of how fast, how often, and with how much memory and processor.
//! The page asks by the names it already has: the address's and the containers'.
use super::daily::read_fixed;
use super::mcp::ops;
use super::operations::{input, output, Context, OpError, Reply};
use super::runs::now;
use daedalus_queries::health::{Health, LIMIT};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{future::Future, pin::Pin};

const DAY: i64 = 86400;
/// A restart takes a minute or two: less than this is no outage.
const OUTAGE: u32 = 5;
const LONG: u32 = 60;

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HealthAsk {
    /// The address that is asked whether it answers, by its name.
    #[serde(default)]
    probe: Option<String>,
    containers: Vec<String>,
    /// When today ends for the person who looks, in seconds since 1970.
    day_end: i64,
}

#[derive(Serialize, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HealthDays {
    pub checked_at: i64,
    /// "No outage in 30 days". Null when nothing asks whether it answers.
    pub says: Option<String>,
    /// Oldest first, today last. Empty when nothing asks.
    pub days: Vec<HealthDay>,
    /// Every 15 minutes of the last day, oldest first, null where nothing was measured.
    pub hours: HealthHours,
}

#[derive(Serialize, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HealthDay {
    /// When the day began.
    pub at: i64,
    pub went: DayWent,
    /// Minutes it did not answer.
    pub down: Option<u32>,
}

#[derive(Serialize, Debug, PartialEq, Clone, Copy)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum DayWent {
    Fine,
    Short,
    Long,
    Unknown,
}

#[derive(Serialize, Debug, Default)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HealthHours {
    /// In milliseconds.
    pub answers: Option<Vec<Option<f64>>>,
    /// A minute.
    pub requests: Option<Vec<Option<f64>>>,
    /// In bytes, of all its containers.
    pub memory: Option<Vec<Option<f64>>>,
    /// Percent of the whole processor.
    pub cpu: Option<Vec<Option<f64>>>,
}

fn day(at: i64, up: Option<f64>) -> HealthDay {
    let down = up.map(|v| ((1. - v.min(1.)) * 1440.).round() as u32);
    HealthDay {
        at,
        went: match down {
            None => DayWent::Unknown,
            Some(m) if m < OUTAGE => DayWent::Fine,
            Some(m) if m < LONG => DayWent::Short,
            Some(_) => DayWent::Long,
        },
        down,
    }
}

fn says(days: &[HealthDay]) -> Option<String> {
    let measured = days.iter().filter(|d| d.down.is_some()).count();
    let bad: Vec<_> = days
        .iter()
        .filter(|d| matches!(d.went, DayWent::Short | DayWent::Long))
        .collect();
    let of = match measured {
        0 => return None,
        1 => "today".to_owned(),
        n => format!("in {n} days"),
    };
    Some(match bad.len() {
        0 => format!("No outage {of}"),
        1 => format!("Down on one day {of}"),
        n => format!("Down on {n} days {of}"),
    })
}

async fn read(ask: HealthAsk) -> Result<HealthDays, OpError> {
    let time = ops::time().ok_or(OpError::Failed)?;
    let end = u64::try_from(ask.day_end).map_err(|_| OpError::Invalid)?;
    let q =
        Health::new(time, end, ask.probe.as_deref(), &ask.containers).ok_or(OpError::Invalid)?;
    let part = |days: bool| {
        let q = &q;
        async move {
            // Nothing to ask is an empty answer, not a failed one.
            if q.path(days).is_none() {
                return Some(Default::default());
            }
            let socket = ops::socket("DAEDALUS_METRICS_SOCKET")?;
            q.reply(days, &read_fixed(socket, q.frame(days), LIMIT).await.ok()?)
        }
    };
    let (days, hours) = tokio::join!(part(true), part(false));
    let (days, mut hours) = days.zip(hours).ok_or(OpError::Failed)?;
    let up = days.get("up").map_or(&[][..], Vec::as_slice);
    let first = ask.day_end - up.len() as i64 * DAY;
    let days: Vec<_> = (0i64..)
        .zip(up)
        .map(|(i, v)| day(first + i * DAY, *v))
        .collect();
    Ok(HealthDays {
        checked_at: now(),
        says: says(&days),
        days,
        hours: HealthHours {
            answers: hours.remove("answers"),
            requests: hours.remove("requests"),
            memory: hours.remove("memory"),
            cpu: hours.remove("cpu"),
        },
    })
}

pub(super) fn health_entry(
    _: &Context,
    asked: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(async move { output(&read(input(asked)?).await?) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restart_is_no_outage() {
        assert_eq!(day(0, Some(1. - 2. / 1440.)).went, DayWent::Fine);
        assert_eq!(day(0, Some(1. - 14. / 1440.)).down, Some(14));
        assert_eq!(day(0, Some(1. - 14. / 1440.)).went, DayWent::Short);
        assert_eq!(day(0, Some(0.5)).went, DayWent::Long);
        assert_eq!(day(0, None).went, DayWent::Unknown);
    }

    #[test]
    fn it_says_what_the_days_show() {
        let days = |v: &[Option<f64>]| v.iter().map(|v| day(0, *v)).collect::<Vec<_>>();
        assert_eq!(says(&days(&[None, None])), None);
        assert_eq!(
            says(&days(&[Some(1.), Some(1.)])).unwrap(),
            "No outage in 2 days"
        );
        assert_eq!(
            says(&days(&[Some(0.5), Some(1.)])).unwrap(),
            "Down on one day in 2 days"
        );
    }
}
