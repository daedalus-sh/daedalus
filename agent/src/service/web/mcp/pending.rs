//! host/mcp/ops.ts pendingUpdates. The daily report reads the same
//! projection, but only the dedicated tool keeps a queue observation.
use super::super::{
    deploy::builder::pending as local,
    feeds, machines,
    operations::{Context, OpError},
    reports::{self, J},
};
use super::{get, tools::Run, updates, Outcome};
use crate::api::wire::ApiRequest;
use daedalus_deploy::ojson::OJson;
use daedalus_queries::release::wire::{GapQuery, Request};
use serde_json::Value;

fn nixos(v: Option<&Value>) -> OJson {
    let site = v.filter(|s| feeds::decode_site(Some(s)).is_some());
    let fields = [
        "version",
        "release",
        "codeName",
        "revision",
        "kernel",
        "stateVersion",
    ];
    OJson::obj(
        fields
            .into_iter()
            .map(|k| {
                let s = site.and_then(|doc| doc["nixos"][k].as_str());
                (
                    k,
                    if k == "revision" {
                        OJson::opt_str(s)
                    } else {
                        OJson::str(s.unwrap_or_default())
                    },
                )
            })
            .collect(),
    )
}

fn installed(status: &Value) -> Option<String> {
    let report = &status["report"];
    report["server"]["version"]
        .as_str()
        .or_else(|| report["cli_version"].as_str())
        .map(str::to_owned)
}
async fn claude(ctx: &Context) -> Option<OJson> {
    let socket = ctx.feeds.as_deref()?;
    let status = machines::call(ApiRequest::ClaudeStatus)
        .await
        .ok()
        .and_then(Result::ok)
        .and_then(|raw| serde_json::from_str::<Value>(raw.get()).ok());
    let gap: Value = feeds::ask(
        socket,
        &Request::Gap(GapQuery {
            binding: "claude-code".into(),
            running: status.as_ref().and_then(installed),
        }),
    )
    .await?;
    let version = |k: &str| match gap.get(k)? {
        Value::Null => Some(OJson::Null),
        Value::String(s) => Some(OJson::str(s)),
        _ => None,
    };
    Some(OJson::obj(vec![
        ("installed", version("installed")?),
        ("latest", version("latest")?),
        ("behind", OJson::int(gap["behind"].as_array()?.len() as i64)),
    ]))
}

async fn local_data(ctx: &Context) -> Result<(Option<String>, Vec<OJson>, OJson), OpError> {
    let labels = match &ctx.labels {
        Some(path) => feeds::snapshot(path, None, local::labels)
            .await
            .unwrap_or_default(),
        None => local::Labels::default(),
    };
    tokio::task::spawn_blocking(move || local::read(labels))
        .await
        .map_err(|_| OpError::Failed)
}
async fn system(ctx: &Context) -> OJson {
    if let Some(dir) = &ctx.export {
        if let Some(doc) =
            feeds::snapshot(&dir.join("site.json"), Some(&[1.]), |s| Some(nixos(s))).await
        {
            return doc;
        }
    }
    nixos(None)
}

/// The phone's `/api/v1/updates` (wave 6.9.6, `web/phone.rs`): this
/// projection and the queue it was made from, read once, with no
/// observation kept (only the dedicated tool keeps one). Err(sentence) when
/// the queue cannot be read, the tool's refusal in its own words.
pub(in crate::service::web) async fn for_phone(
    ctx: &Context,
) -> Result<Result<(J, J), String>, OpError> {
    let queue = match updates::entries().await? {
        Ok(queue) => queue,
        Err(why) => {
            let refusal = updates::unreadable(why);
            return Ok(Err(refusal
                .content
                .into_iter()
                .find_map(|c| match c {
                    super::Content::Text(t) => Some(t),
                    _ => None,
                })
                .unwrap_or_default()));
        }
    };
    Ok(Ok((projection(ctx, queue.clone()).await?, queue)))
}

pub(super) async fn pending(ctx: &Context) -> Result<J, OpError> {
    let queue = updates::entries().await?.map_err(|_| OpError::Failed)?;
    projection(ctx, queue).await
}

async fn projection(ctx: &Context, queue: J) -> Result<J, OpError> {
    let (local, nixos, claude) = tokio::join!(local_data(ctx), system(ctx), claude(ctx));
    let (checked, images, engine) = local?;
    assemble(checked, images, engine, claude, nixos, queue)
}

fn assemble(
    checked: Option<String>,
    images: Vec<OJson>,
    engine: OJson,
    claude: Option<OJson>,
    nixos: OJson,
    queue: J,
) -> Result<J, OpError> {
    let J::Arr(entries) = queue else {
        return Err(OpError::Failed);
    };
    let queued = entries
        .iter()
        .map(|row| {
            super::text(get(row, "container"))
                .map(OJson::str)
                .ok_or(OpError::Failed)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let doc = OJson::obj(vec![
        ("checkedAt", OJson::opt_str(checked.as_deref())),
        ("probeMissing", OJson::Bool(checked.is_none())),
        ("behind", OJson::int(images.len() as i64)),
        ("images", OJson::Array(images)),
        ("engine", engine),
        ("claudeCode", claude.unwrap_or(OJson::Null)),
        ("nixos", nixos),
        ("queued", OJson::Array(queued)),
    ]);
    reports::parse(&doc.compact()).ok_or(OpError::Failed)
}
pub(super) fn updates_pending(ctx: &Context, _: J, _: bool) -> Run<'_> {
    Box::pin(async move {
        let queue = match updates::entries().await? {
            Ok(entries) => entries,
            Err(why) => return Ok(updates::unreadable(why)),
        };
        let doc = projection(ctx, queue).await?;
        updates::keep_list("updates.pending", &doc).await;
        Ok(Outcome::value(&doc))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn missing_snapshots_do_not_manufacture_current_versions() {
        let queue = reports::parse(r#"[{"container":"z"},{"container":"a"}]"#).unwrap();
        let doc = assemble(None, vec![], OJson::Null, None, nixos(None), queue).unwrap();
        assert_eq!(
            reports::stringify(Some(&doc)),
            r#"{"checkedAt":null,"probeMissing":true,"behind":0,"images":[],"engine":null,"claudeCode":null,"nixos":{"version":"","release":"","codeName":"","revision":null,"kernel":"","stateVersion":""},"queued":["z","a"]}"#
        );
        let site = json!({"nixos":{"release":"1","version":"2","codeName":"sample","revision":null,"kernel":"3","stateVersion":"4"},
            "controlPlane":{"label":null,"previousLabel":null,"hostname":null,"aliases":[]},
            "git":{"box":{"name":"","email":""},"operator":{"name":"","email":""}}});
        assert_eq!(
            nixos(Some(&site)).compact(),
            r#"{"version":"2","release":"1","codeName":"sample","revision":null,"kernel":"3","stateVersion":"4"}"#
        );
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn claude_asks_the_fixed_feed_for_the_running_server() -> anyhow::Result<()> {
        use std::os::unix::fs::DirBuilderExt;
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::UnixListener,
        };
        let dir = std::env::temp_dir().join(format!("mcp-pending-{}", std::process::id()));
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
        let socket = dir.join("feed");
        let reader = UnixListener::bind(&socket)?;
        let mut ctx = Context::configured();
        ctx.export = None;
        ctx.feeds = Some(socket.clone());
        // A missing queue authority must not switch to cached data.
        assert!(pending(&ctx).await.is_err());
        let fake = machines::Fake {
            store: dir.join("unused"),
            answer: Box::new(|request| {
                assert!(matches!(request, ApiRequest::ClaudeStatus));
                Ok(serde_json::value::to_raw_value(
                    &json!({"report":{"server":{"version":"1.2"},"cli_version":"2.3"}}),
                )
                .unwrap())
            }),
            vendor: Box::new(|_| None),
        };
        let serve = async {
            let (mut conn, _) = reader.accept().await?;
            let mut bytes = Vec::new();
            conn.read_to_end(&mut bytes).await?;
            let req: Request = serde_json::from_slice(&bytes)?;
            assert_eq!(
                req,
                Request::Gap(GapQuery {
                    binding: "claude-code".into(),
                    running: Some("1.2".into())
                })
            );
            conn.write_all(br#"{"installed":"1.2","latest":"2.3","behind":["2.2","2.3"]}"#)
                .await?;
            Ok::<_, anyhow::Error>(())
        };
        let result = tokio::time::timeout(std::time::Duration::from_secs(4), async {
            tokio::join!(machines::FAKE.scope(fake, claude(&ctx)), serve)
        })
        .await;
        std::fs::remove_file(socket)?;
        std::fs::remove_dir(dir)?;
        let (reply, served) = result?;
        served?;
        assert_eq!(
            reply.unwrap().compact(),
            r#"{"installed":"1.2","latest":"2.3","behind":2}"#
        );
        assert_eq!(
            installed(&json!({"report":{"server":{},"cli_version":"3.4"}})).as_deref(),
            Some("3.4")
        );
        Ok(())
    }
}
