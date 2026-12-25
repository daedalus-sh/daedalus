//! host/mcp/ops.ts pendingUpdates. The daily report reads the same
//! projection, but only the dedicated tool keeps a queue observation.
use super::super::{
    deploy::builder::pending as local,
    feeds,
    operations::{Context, OpError},
    reports::{self, J},
};
use super::{get, tools::Run, updates, Outcome};
use daedalus_deploy::ojson::OJson;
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

/// The tools of the home that have a newer version (web `tools.rs`); null when
/// the list cannot be read.
async fn tools(ctx: &Context) -> OJson {
    let Ok(page) = super::super::tools::page(ctx).await else {
        return OJson::Null;
    };
    tools_behind(&page)
}
fn tools_behind(page: &super::super::tools::ToolsPage) -> OJson {
    let row = |[id, name, version, newest]: [&str; 4]| {
        OJson::obj(vec![
            ("id", OJson::str(id)),
            ("name", OJson::str(name)),
            ("version", OJson::str(version)),
            ("newest", OJson::str(newest)),
        ])
    };
    OJson::Array(
        super::super::tools::behind(page)
            .into_iter()
            .map(row)
            .collect(),
    )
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

/// This projection and the queue it was made from, read once, with no
/// observation kept (only the dedicated tool keeps one). Err(sentence) when
/// the queue cannot be read, the tool's refusal in its own words.
pub(in crate::service::web) async fn with_queue(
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
    let (local, nixos, tools) = tokio::join!(local_data(ctx), system(ctx), tools(ctx));
    let (checked, images, engine) = local?;
    assemble(checked, images, engine, tools, nixos, queue)
}

fn assemble(
    checked: Option<String>,
    images: Vec<OJson>,
    engine: OJson,
    tools: OJson,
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
        ("tools", tools),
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
        let doc = assemble(None, vec![], OJson::Null, OJson::Null, nixos(None), queue).unwrap();
        assert_eq!(
            reports::stringify(Some(&doc)),
            r#"{"checkedAt":null,"probeMissing":true,"behind":0,"images":[],"engine":null,"tools":null,"nixos":{"version":"","release":"","codeName":"","revision":null,"kernel":"","stateVersion":""},"queued":["z","a"]}"#
        );
        let site = json!({"nixos":{"release":"1","version":"2","codeName":"sample","revision":null,"kernel":"3","stateVersion":"4"},
            "controlPlane":{"label":null,"previousLabel":null,"hostname":null,"aliases":[]},
            "git":{"box":{"name":"","email":""},"operator":{"name":"","email":""}}});
        assert_eq!(
            nixos(Some(&site)).compact(),
            r#"{"version":"2","release":"1","codeName":"sample","revision":null,"kernel":"3","stateVersion":"4"}"#
        );
    }
    #[test]
    fn a_tool_is_behind_when_its_maker_has_a_newer_one() {
        let tool = |id: &str, version: Option<&str>| crate::api::wire::HomeTool {
            id: id.into(),
            name: id.to_uppercase(),
            command: id.into(),
            notes: String::new(),
            systems: vec![],
            version: version.map(Into::into),
            before: None,
            computers: Default::default(),
        };
        let page = super::super::super::tools::ToolsPage {
            home: crate::api::wire::HomeTools {
                problem: None,
                tools: vec![
                    tool("old", Some("1.9.0")),
                    tool("even", Some("2.0.0")),
                    tool("unlisted", None),
                    tool("unheard", Some("1.0.0")),
                ],
                computers: vec![],
            },
            newest: ["old", "even", "unlisted"]
                .map(|id| (id.to_owned(), "2.0.0".to_owned()))
                .into(),
        };
        assert_eq!(
            tools_behind(&page).compact(),
            r#"[{"id":"old","name":"OLD","version":"1.9.0","newest":"2.0.0"}]"#
        );
    }
}
