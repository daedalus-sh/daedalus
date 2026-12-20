//! Native tool projections over the same bounded queries as the phone.
use super::super::{
    daily::diagnostics::{direct, Input},
    operations::{Context, OpError},
    reports::{self, J},
};
use super::{get, text, tools::Run, Outcome};
use std::{io::Read, path::PathBuf};

pub(super) fn integer(args: &J, key: &str, default: u64, max: u64) -> Result<u64, OpError> {
    match get(args, key) {
        None => Ok(default),
        Some(J::Num(n)) if n.fract() == 0. && *n >= 1. && *n <= max as f64 => Ok(*n as u64),
        _ => Err(OpError::Failed),
    }
}

/// `network.dailyResetAt` of the committed site, the reset window a summary
/// takes out (`readCommittedSite`), empty when unset.
pub(in crate::service::web) fn reset() -> Option<String> {
    let path = PathBuf::from(std::env::var_os("DAEDALUS_CONTROLLER_SITE")?).join("site.json");
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(1_048_577)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 1_048_576 {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    Some(value["network"]["dailyResetAt"].as_str()?.to_owned())
}

async fn result(input: Input) -> Result<Outcome, OpError> {
    match direct(input).await {
        Ok(doc) => Ok(Outcome::value(
            &reports::parse(&doc.to_string()).ok_or(OpError::Failed)?,
        )),
        Err(reason) => Ok(Outcome::refuse(reason)),
    }
}

pub(super) fn summary(_: &Context, args: J, _: bool) -> Run<'_> {
    Box::pin(async move {
        result(Input::Summary {
            hours: integer(&args, "hours", 24, 168)?,
            reset: reset().unwrap_or_default(),
        })
        .await
    })
}

pub(super) fn search(_: &Context, args: J, _: bool) -> Run<'_> {
    Box::pin(async move {
        let container = text(get(&args, "container")).ok_or(OpError::Failed)?;
        let literal = match get(&args, "text") {
            None => String::new(),
            v => text(v).ok_or(OpError::Failed)?,
        };
        if !(1..=128).contains(&container.len())
            || !container.as_bytes()[0].is_ascii_alphanumeric()
            || !container
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
        {
            return Ok(Outcome::refuse("Invalid container name."));
        }
        if literal.encode_utf16().count() > 200 || literal.contains('\0') {
            return Ok(Outcome::refuse(
                "Search text must be at most 200 characters and contain no NUL.",
            ));
        }
        if container.starts_with("proton") || container.starts_with("matrix") {
            return Ok(Outcome::refuse(format!(
                "{container} carries private messages, so its logs are not readable here."
            )));
        }
        result(Input::Search {
            container,
            text: literal,
            hours: integer(&args, "hours", 24, 168)?,
            limit: integer(&args, "limit", 50, 200)? as usize,
        })
        .await
    })
}
