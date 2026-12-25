//! A signed text: `<json>.<signature>`, both base64url. The signature covers
//! what the text is for, what it is bound to and the very bytes that travel,
//! so a reader never has to write the JSON the same way.

use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ed25519_dalek::{Signature, Signer, VerifyingKey};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use super::join;
use crate::identity::Identity;

/// 32 bytes, written as base64url.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Bytes32(pub [u8; 32]);
impl Serialize for Bytes32 {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&URL_SAFE_NO_PAD.encode(self.0))
    }
}
impl<'de> Deserialize<'de> for Bytes32 {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        let bytes = URL_SAFE_NO_PAD.decode(text).ok();
        bytes
            .and_then(|b| b.try_into().ok())
            .map(Self)
            .ok_or_else(|| serde::de::Error::custom("not 32 bytes"))
    }
}

fn message(what: &[u8], bound: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 128);
    join(&mut out, &[what, bound, body]);
    out
}

pub fn sign(id: &Identity, what: &[u8], bound: &[u8], value: &impl Serialize) -> Result<String> {
    let body = serde_json::to_vec(value)?;
    let signature = id.signing_key().sign(&message(what, bound, &body));
    Ok(format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(&body),
        URL_SAFE_NO_PAD.encode(signature.to_bytes())
    ))
}

/// The value before its signature is checked: only to learn whose key to ask.
pub(crate) fn peek<T: DeserializeOwned>(text: &str, max: usize) -> Result<T> {
    ensure!(text.len() <= max, "too long");
    let (body, _) = text.split_once('.').context("not a signed text")?;
    Ok(serde_json::from_slice(&URL_SAFE_NO_PAD.decode(body)?)?)
}

/// The value, if the key it names itself signed it.
pub fn open<T: DeserializeOwned>(
    text: &str,
    max: usize,
    what: &[u8],
    bound: &[u8],
    key: impl Fn(&T) -> [u8; 32],
) -> Result<T> {
    ensure!(text.len() <= max, "too long");
    let (body, signature) = text.split_once('.').context("not a signed text")?;
    let body = URL_SAFE_NO_PAD.decode(body)?;
    let signature = URL_SAFE_NO_PAD.decode(signature)?;
    let value = serde_json::from_slice(&body)?;
    VerifyingKey::from_bytes(&key(&value))?
        .verify_strict(
            &message(what, bound, &body),
            &Signature::from_slice(&signature)?,
        )
        .context("not signed by the key it names")?;
    Ok(value)
}
