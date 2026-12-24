//! What a machine is built of (wave 7.9): the parts and pictures a person
//! adds, kept in the controller's store, and the route the pictures are drawn
//! from. The catalog they stand over ships with the app.
use super::operations::{input, output, Context, OpError, Reply};
use super::site::actor;
use base64::Engine;
use daedalus_store::parts::{valid_id, Part, Picture, CHOSEN, MAX_PICTURE, MAX_SIDE, OWN};
use daedalus_store::Store;
use hyper::{header, Response, StatusCode};
use rand_core::{OsRng, RngCore};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{future::Future, path::PathBuf, pin::Pin};

mod picture;

type Boxed<'a> = Pin<Box<dyn Future<Output = Reply> + Send + 'a>>;

fn file() -> Option<PathBuf> {
    std::env::var_os("DAEDALUS_CONTROLLER_STORE").map(PathBuf::from)
}
/// One piece of work on the store. What it refuses is in the log alone.
async fn kept<T: Send + 'static>(
    f: impl FnOnce(&mut Store) -> anyhow::Result<T> + Send + 'static,
) -> Result<T, OpError> {
    let file = file().ok_or(OpError::Unavailable)?;
    tokio::task::spawn_blocking(move || Store::open(&file).and_then(|mut s| f(&mut s)))
        .await
        .map_err(|_| OpError::Failed)?
        .map_err(|error| {
            tracing::warn!(%error, "parts: the store refused");
            OpError::Failed
        })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Id {
    id: String,
}
fn id(value: Value) -> Result<String, OpError> {
    let Id { id } = input(value)?;
    valid_id(&id).then_some(id).ok_or(OpError::Invalid)
}

pub(super) fn list_entry(_: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::operations::ignored(value);
        output(&kept(|s| s.parts()).await?)
    })
}

/// The part as it is asked for: with no id it is a new one.
fn part(mut value: Value) -> Result<Part, OpError> {
    let o = value.as_object_mut().ok_or(OpError::Invalid)?;
    if o.get("id") == Some(&Value::Null) {
        let mut b = [0u8; 8];
        OsRng.fill_bytes(&mut b);
        let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
        o.insert("id".into(), json!(format!("{OWN}{hex}")));
    }
    let part: Part = input(value)?;
    part.valid().then_some(part).ok_or(OpError::Invalid)
}

pub(super) fn save_entry(_: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        let part = part(value)?;
        let actor = actor()?;
        let id = part.id.clone();
        kept(move |s| s.save_part(&part, &actor)).await?;
        output(&json!({ "id": id }))
    })
}

pub(super) fn remove_entry(_: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        let id = id(value)?;
        output(&json!({ "ok": kept(move |s| s.remove_part(&id)).await? }))
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewPicture {
    id: String,
    base64: String,
}
/// The picture and its size, both from its bytes.
fn new_picture(value: Value) -> Result<(String, Picture, (u32, u32)), OpError> {
    let NewPicture { id, base64 } = input(value)?;
    if !valid_id(&id) || base64.len() > MAX_PICTURE.div_ceil(3) * 4 {
        return Err(OpError::Invalid);
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(base64)
        .map_err(|_| OpError::Invalid)?;
    let (content_type, size) = picture::read(&bytes).ok_or(OpError::Invalid)?;
    let side = 1..=MAX_SIDE;
    if bytes.len() > MAX_PICTURE || !side.contains(&size.0) || !side.contains(&size.1) {
        return Err(OpError::Invalid);
    }
    let picture = Picture {
        content_type: content_type.into(),
        bytes,
    };
    Ok((id, picture, size))
}

pub(super) fn set_picture_entry(_: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        let (id, picture, size) = new_picture(value)?;
        let actor = actor()?;
        output(&kept(move |s| s.set_part_picture(&id, &picture, size, &actor)).await?)
    })
}

pub(super) fn remove_picture_entry(_: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        let id = id(value)?;
        output(&json!({ "ok": kept(move |s| s.remove_part_picture(&id)).await? }))
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    kind: String,
    id: Option<String>,
}

pub(super) fn choose_entry(_: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        let Choice { kind, id } = input(value)?;
        if !CHOSEN.contains(&kind.as_str()) || id.as_deref().is_some_and(|id| !valid_id(id)) {
            return Err(OpError::Invalid);
        }
        let actor = actor()?;
        kept(move |s| s.choose_server_part(&kind, id.as_deref(), &actor)).await?;
        output(&json!({ "ok": true }))
    })
}

/// The part a path asks the picture of.
pub(super) fn route(path: &str) -> Option<&str> {
    path.strip_prefix("/api/part-picture/")
        .filter(|id| !id.is_empty() && !id.contains('/'))
}

/// The picture, or a plain 404: an `<img>` is asking. The page's address of it
/// carries its version, so it is kept.
pub(super) async fn serve(id: &str) -> anyhow::Result<Response<super::Body>> {
    let id = id.to_owned();
    let picture = if valid_id(&id) {
        kept(move |s| s.part_picture(&id)).await.unwrap_or(None)
    } else {
        None
    };
    let none = Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store");
    let Some(p) = picture else {
        return Ok(none.body(super::full("not found"))?);
    };
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, p.content_type)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox",
        )
        .header(
            header::CACHE_CONTROL,
            "private, max-age=31536000, immutable",
        )
        .body(super::full(p.bytes))?)
}

#[cfg(test)]
mod tests;
