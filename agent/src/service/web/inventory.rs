//! `machines.inventory`: what one computer has set up, ours or not
//! (node/inventory/). Asked when a page is open and handed on as it came; no
//! table, log or metric holds any of it.

use serde::Deserialize;
use serde_json::Value;

use super::machines::{call, node_id};
use super::operations::{input, output, Context, OpError, Reply};
use crate::api::wire::{ApiRequest, NodeId};
use crate::ipc::rpc::ErrorCode;
use crate::node::inventory::{look, Inventory, Known, Look};

/// `{ id }`; null is the server itself.
async fn inventory(ctx: &Context, value: Value) -> Reply {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct In {
        id: Option<String>,
    }
    let In { id } = input(value)?;
    let Some(id) = id else {
        let export = ctx.export.clone();
        let own = move || look(&Known::server(export.as_deref()));
        let own = tokio::task::spawn_blocking(own).await;
        return output(&Look::Read(own.map_err(|_| OpError::Failed)?));
    };
    if !node_id(&id) {
        return Err(OpError::Invalid);
    }
    output(
        &match call(ApiRequest::NodesInventory(NodeId { id })).await? {
            Ok(said) => {
                let all: Inventory =
                    serde_json::from_str(said.get()).map_err(|_| OpError::Failed)?;
                Look::Read(all)
            }
            Err(e) => match e.code {
                ErrorCode::Refused => Look::Off,
                ErrorCode::Unsupported => Look::Older,
                ErrorCode::Unavailable => Look::Away,
                ErrorCode::NotFound => return Err(OpError::Missing),
                _ => return Err(OpError::Failed),
            },
        },
    )
}

pub(super) fn entry(
    ctx: &Context,
    v: Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Reply> + Send + '_>> {
    Box::pin(inventory(ctx, v))
}

#[cfg(test)]
mod tests {
    use super::super::machines::{Fake, FAKE};
    use super::*;
    use crate::ipc::rpc::ApiError;
    use serde_json::json;

    const ID: &str = "0123456789abcdef";

    async fn asked(answer: Result<Value, ErrorCode>) -> Result<Value, OpError> {
        let fake = Fake {
            answer: Box::new(move |r: &ApiRequest| {
                assert!(matches!(r, ApiRequest::NodesInventory(n) if n.id == ID));
                match &answer {
                    Ok(v) => Ok(serde_json::value::to_raw_value(v).unwrap()),
                    Err(code) => Err(ApiError::new(*code, "words for a log")),
                }
            }),
            vendor: Box::new(|_| None),
            store: "/nowhere".into(),
        };
        let ctx = Context::configured();
        let reply = FAKE
            .scope(fake, inventory(&ctx, json!({ "id": ID })))
            .await?;
        Ok(serde_json::from_str(reply.get()).unwrap())
    }

    #[tokio::test]
    async fn each_reason_a_computer_shows_nothing_has_its_own_word() {
        let says = |word: &str| Ok(json!({ "state": word }));
        assert_eq!(asked(Err(ErrorCode::Refused)).await, says("off"));
        assert_eq!(asked(Err(ErrorCode::Unsupported)).await, says("older"));
        assert_eq!(asked(Err(ErrorCode::Unavailable)).await, says("away"));
        assert_eq!(asked(Err(ErrorCode::NotFound)).await, Err(OpError::Missing));
        let read = asked(Ok(json!({ "parts": [] }))).await;
        assert_eq!(read, Ok(json!({ "state": "read", "parts": [] })));
    }

    #[tokio::test]
    async fn the_server_reads_itself_and_a_wrong_id_asks_nobody() {
        let ctx = Context::configured();
        let own = inventory(&ctx, json!({ "id": null })).await.unwrap();
        let own: Look = serde_json::from_str(own.get()).unwrap();
        assert!(matches!(own, Look::Read(all) if all.parts.len() == 5));
        let wrong = inventory(&ctx, json!({ "id": "../x" })).await;
        assert_eq!(wrong.err(), Some(OpError::Invalid));
    }
}
