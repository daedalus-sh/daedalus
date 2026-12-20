//! Update tools share the store owner with the browser. A read may
//! observe a transfer but never starts or resumes one.
use super::super::{
    feeds::snapshot,
    machines,
    operations::{Context, OpError},
    reports::{self, J},
};
use super::{get, tools::Run, Outcome};
use crate::api::wire::ApiRequest;
use serde_json::Value;

pub(super) async fn store_selected(ctx: &Context) -> bool {
    let Some(dir) = &ctx.export else { return false };
    snapshot(&dir.join("updates.json"), Some(&[1.0]), |data| {
        Some(data?.get("queue")?.as_str()? == "store")
    })
    .await
        == Some(true)
}

pub(super) fn items(snapshot: &Value) -> Result<J, &'static str> {
    if snapshot["owner"] != "rust" || snapshot["paused"] != false {
        return Err(match snapshot["owner"].as_str() {
            Some("legacy") => "the store is legacy",
            Some("rust") => "the store is rust",
            _ => "the store is none",
        });
    }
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

pub(super) async fn entries(ctx: &Context) -> Result<Result<J, &'static str>, OpError> {
    if !store_selected(ctx).await {
        return Err(OpError::Failed);
    }
    let raw = machines::call(ApiRequest::UpdatesQueueRead)
        .await?
        .map_err(|_| OpError::Failed)?;
    let snap = serde_json::from_str(raw.get()).map_err(|_| OpError::Failed)?;
    Ok(items(&snap))
}

/// `QueueMoving`'s sentence.
pub(super) fn moving_text(why: &str) -> String {
    format!("The update queue is moving between the app and the controller ({why}); try again in a moment.")
}
pub(super) fn moving(why: &str) -> Outcome {
    Outcome::refuse(moving_text(why))
}

pub(super) fn queue(ctx: &Context, _: J, _: bool) -> Run<'_> {
    Box::pin(async move {
        Ok(match entries(ctx).await? {
            Ok(entries) => Outcome::value(&entries),
            Err(why) => moving(why),
        })
    })
}

// The whole list is retained only as an observation. An unavailable cache
// never substitutes stale data for a failed live read.
pub(super) async fn keep_list(ctx: &Context, name: &str, doc: &J) {
    if !store_selected(ctx).await {
        return;
    }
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

pub(super) fn freshness(ctx: &Context, args: J, _: bool) -> Run<'_> {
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
            keep_list(ctx, "images.freshness", &list).await;
        }
        Ok(Outcome::value(&list))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn queue_preserves_order_and_refuses_stale_or_incomplete_snapshots() {
        let entries = r#"[{"container":"example","toTag":null,"tag":"1","lockstep":[],"ceremony":null,"typed":""}]"#;
        let mut snap = json!({"owner":"rust","paused":false,"queue":entries});
        assert_eq!(reports::stringify(Some(&items(&snap).unwrap())), entries);
        snap["paused"] = json!(true);
        assert!(items(&snap).is_err());
        snap["paused"] = json!(false);
        snap["owner"] = json!("legacy");
        assert!(items(&snap).is_err());
        snap["owner"] = json!("rust");
        for bad in [json!(null), json!("{}"), json!("[{}]"), json!("partial")] {
            snap["queue"] = bad;
            assert!(items(&snap).is_err());
        }
    }
}
