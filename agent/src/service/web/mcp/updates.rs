//! The update tools read the queue the browser reads: the store's.
use super::super::{
    machines,
    operations::{Context, OpError},
    reports::{self, J},
};
use super::{get, tools::Run, Outcome};
use crate::api::wire::ApiRequest;
use serde_json::Value;

pub(super) fn items(snapshot: &Value) -> Result<J, &'static str> {
    let text = snapshot["queue"]
        .as_str()
        .ok_or("missing controller queue")?;
    let parsed = reports::parse(text).ok_or("invalid controller queue")?;
    let valid = |row: &J| {
        ["container", "tag", "typed"]
            .iter()
            .all(|k| matches!(get(row, k), Some(J::Str(_))))
            && ["toTag", "ceremony"]
                .iter()
                .all(|k| matches!(get(row, k), Some(J::Null | J::Str(_))))
            && matches!(get(row,"lockstep"),Some(J::Arr(v)) if v.iter().all(|s|matches!(s,J::Str(_))))
    };
    if !matches!(&parsed,J::Arr(v) if v.iter().all(valid)) {
        return Err("the store holds a queue this app cannot read");
    }
    Ok(parsed)
}

pub(super) async fn entries() -> Result<Result<J, &'static str>, OpError> {
    let raw = machines::call(ApiRequest::UpdatesQueueRead).await??;
    let snap = serde_json::from_str(raw.get()).map_err(|_| OpError::Failed)?;
    Ok(items(&snap))
}

/// What a queue that cannot be read is answered with.
pub(super) fn unreadable_text(why: &str) -> String {
    format!("The update queue cannot be read ({why}).")
}
pub(super) fn unreadable(why: &str) -> Outcome {
    Outcome::refuse(unreadable_text(why))
}

pub(super) fn queue(_: &Context, _: J, _: bool) -> Run<'_> {
    Box::pin(async move {
        Ok(match entries().await? {
            Ok(entries) => Outcome::value(&entries),
            Err(why) => unreadable(why),
        })
    })
}

// The whole list is retained only as an observation. An unavailable cache
// never substitutes stale data for a failed live read.
pub(super) async fn keep_list(name: &str, doc: &J) {
    let write = crate::api::wire::UpdatesListWrite {
        name: name.to_owned(),
        body: reports::stringify(Some(doc)),
        checked_at: chrono::Utc::now().timestamp(),
    };
    if !matches!(
        machines::call(ApiRequest::UpdatesListWrite(write)).await,
        Ok(Ok(_))
    ) {
        tracing::warn!(list = name, "update observation could not be retained");
    }
}

pub(super) fn freshness(_: &Context, args: J, _: bool) -> Run<'_> {
    Box::pin(async move {
        let wanted = match get(&args, "container") {
            None => None,
            v => Some(super::text(v).ok_or(OpError::Invalid)?),
        };
        let filter = wanted.clone();
        let raw = tokio::task::spawn_blocking(move || {
            super::super::deploy::builder::digest_pins(filter.as_deref())
        })
        .await
        .map_err(|_| OpError::Failed)?;
        let list = reports::parse(&raw).ok_or(OpError::Failed)?;
        if let Some(name) = wanted {
            if get(&list, &name).is_none() {
                return Ok(Outcome::refuse(format!(
                    "{name} has no digest pin — nothing to compare."
                )));
            }
        } else {
            keep_list("images.freshness", &list).await;
        }
        Ok(Outcome::value(&list))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn queue_preserves_order_and_refuses_incomplete_snapshots() {
        let entries = r#"[{"container":"example","toTag":null,"tag":"1","lockstep":[],"ceremony":null,"typed":""}]"#;
        let mut snap = json!({"queue":entries});
        assert_eq!(reports::stringify(Some(&items(&snap).unwrap())), entries);
        for bad in [json!(null), json!("{}"), json!("[{}]"), json!("partial")] {
            snap["queue"] = bad;
            assert!(items(&snap).is_err());
        }
    }
}
