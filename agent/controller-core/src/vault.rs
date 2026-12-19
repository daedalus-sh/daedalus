//! Closed inputs for the existing site's encrypt-only SOPS adapter.
//! No key access, user-defined destinations, command execution or error
//! strings containing input. These types deliberately do not derive Debug.
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Github<'a> {
    pub pem: &'a str,
    pub webhook_secret: &'a str,
    pub client_secret: &'a str,
}

pub enum Input<'a> {
    Cloudflare(&'a str),
    Vercel(&'a str),
    Github(Github<'a>),
}

impl Input<'_> {
    pub fn path(&self) -> &'static str {
        match self {
            Self::Cloudflare(_) => "vault/cloudflare-api-token.sops",
            Self::Vercel(_) => "vault/vercel-api-token.sops",
            Self::Github(_) => "vault/github-app.sops",
        }
    }

    pub fn format(&self) -> &'static str {
        match self {
            Self::Github(_) => "json",
            _ => "binary",
        }
    }

    pub fn plaintext(&self) -> Option<Vec<u8>> {
        match self {
            Self::Vercel(s) | Self::Cloudflare(s) => (!s.is_empty()).then(|| s.as_bytes().to_vec()),
            Self::Github(g) => {
                let pem = g.pem.strip_suffix('\n').unwrap_or(g.pem);
                if [pem, g.webhook_secret, g.client_secret]
                    .iter()
                    .any(|s| s.is_empty() || s.trim() != *s)
                {
                    return None;
                }
                serde_json::to_vec(g).ok()
            }
        }
    }

    /// Structural checks on the result of a trusted invocation. These cannot
    /// prove the MAC or decryptability. The expected set comes from local policy.
    pub fn accepts(&self, bytes: &[u8], expected: &BTreeSet<String>) -> bool {
        let (fields, secrets): (&[&str], &[&str]) = match self {
            Self::Cloudflare(s) | Self::Vercel(s) => (&["data"], &[*s]),
            Self::Github(g) => (
                &["pem", "webhookSecret", "clientSecret"],
                &[g.pem, g.webhook_secret, g.client_secret],
            ),
        };
        accepts_fields(bytes, expected, fields, secrets)
    }
}

/// Binary app secrets use the same verified recipient, metadata and leak
/// checks as vault rotations, without granting a caller any rotation path.
pub fn check_app_secret(
    bytes: &[u8],
    expected: &BTreeSet<String>,
    plaintext: &str,
) -> Result<(), &'static str> {
    let anywhere = plaintext.encode_utf16().take(16).count() == 16;
    let leaked = "the output contains the value itself";
    let bad = "sops did not produce a sops file";
    if plaintext.is_empty() {
        return Err("the value is empty");
    }
    if anywhere && std::str::from_utf8(bytes).is_ok_and(|s| s.contains(plaintext)) {
        return Err(leaked);
    }
    let doc = serde_json::from_slice::<Value>(bytes).map_err(|_| bad)?;
    if contains_text(&doc, plaintext, anywhere, true) {
        return Err(leaked);
    }
    if !doc.is_object() {
        return Err(bad);
    }
    let encrypted = |v: &Value| v.as_str().is_some_and(|s| s.starts_with("ENC["));
    if !encrypted(&doc["data"]) {
        return Err("the value is not encrypted");
    }
    if doc["sops"]["age"].as_array().is_none_or(Vec::is_empty) {
        return Err("the file names no age recipient");
    }
    if !encrypted(&doc["sops"]["mac"]) {
        return Err("the file has no MAC");
    }
    if !app_envelope(bytes, expected) {
        return Err("the sealed document does not match the site's encryption policy");
    }
    Ok(())
}

/// Check the envelope again when only ciphertext may cross the helper door.
pub fn app_envelope(bytes: &[u8], expected: &BTreeSet<String>) -> bool {
    accepts_fields(bytes, expected, &["data"], &[])
}

fn accepts_fields(
    bytes: &[u8],
    expected: &BTreeSet<String>,
    fields: &[&str],
    secrets: &[&str],
) -> bool {
    if bytes.len() > 256 * 1024 || expected.is_empty() {
        return false;
    }
    let Ok(doc) = serde_json::from_slice::<Value>(bytes) else {
        return false;
    };
    let Some(top) = doc.as_object() else {
        return false;
    };
    let meta = &doc["sops"];
    if [
        "kms",
        "gcp_kms",
        "azure_kv",
        "hc_vault",
        "pgp",
        "key_groups",
    ]
    .iter()
    .any(|k| {
        meta.get(*k)
            .is_some_and(|v| !v.is_null() && !v.as_array().is_some_and(Vec::is_empty))
    }) {
        return false;
    }
    let Some(age) = meta["age"].as_array() else {
        return false;
    };
    let recipients: Option<BTreeSet<_>> = age
        .iter()
        .map(|entry| {
            if !entry["enc"]
                .as_str()?
                .starts_with("-----BEGIN AGE ENCRYPTED FILE-----")
            {
                return None;
            }
            entry["recipient"].as_str().map(String::from)
        })
        .collect();
    let encrypted = |v: &Value| {
        v.as_str()
            .is_some_and(|s| s.starts_with("ENC[AES256_GCM,") && s.ends_with(']'))
    };
    if age.len() != expected.len()
        || recipients.as_ref() != Some(expected)
        || !encrypted(&meta["mac"])
    {
        return false;
    }
    top.len() == fields.len() + 1
        && fields.iter().all(|key| encrypted(&doc[*key]))
        && !secrets.iter().any(|s| {
            s.is_empty()
                || contains(&doc, s)
                || s.lines()
                    .any(|line| line.len() >= 16 && contains(&doc, line))
        })
}

fn contains(doc: &Value, needle: &str) -> bool {
    contains_text(doc, needle, needle.len() >= 16, false)
}
fn contains_text(doc: &Value, needle: &str, anywhere: bool, short_keys: bool) -> bool {
    let matches = |s: &str| s == needle || (anywhere && s.contains(needle));
    match doc {
        Value::String(s) => matches(s),
        Value::Object(map) => map.iter().any(|(k, v)| {
            ((anywhere || short_keys) && matches(k))
                || contains_text(v, needle, anywhere, short_keys)
        }),
        Value::Array(list) => list
            .iter()
            .any(|v| contains_text(v, needle, anywhere, short_keys)),
        _ => false,
    }
}

/// A pending GitHub App Apply has only ciphertext. Recheck the exact
/// encrypted fields and current recipients before handing it to the helper.
pub fn github_envelope(bytes: &[u8], expected: &BTreeSet<String>) -> bool {
    accepts_fields(
        bytes,
        expected,
        &["pem", "webhookSecret", "clientSecret"],
        &[],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_fields_and_pem_terminator() {
        let input = |pem| {
            Input::Github(Github {
                pem,
                webhook_secret: "hook",
                client_secret: "client",
            })
        };
        assert_eq!(
            input("key\n").plaintext().unwrap(),
            br#"{"pem":"key\n","webhookSecret":"hook","clientSecret":"client"}"#
        );
        for bad in ["", " ", " key", "key\n\n", "key \n"] {
            assert!(input(bad).plaintext().is_none());
        }
        assert!(Input::Vercel("").plaintext().is_none());
    }

    #[test]
    fn refuse_usage_text_and_unexpected_recipients() {
        let value = Input::Cloudflare("data");
        let expected = BTreeSet::from(["recipient".to_owned()]);
        let doc = serde_json::json!({"data":"ENC[AES256_GCM,data:fixture]","sops":{"age":[{"recipient":"recipient","enc":"-----BEGIN AGE ENCRYPTED FILE-----"}],"mac":"ENC[AES256_GCM,data:fixture]"}});
        let bytes = serde_json::to_vec(&doc).unwrap();
        assert!(value.accepts(&bytes, &expected));
        assert!(!value.accepts(b"Usage: sops", &expected));
        assert!(!value.accepts(&bytes, &BTreeSet::new()));
        assert!(!value.accepts(&bytes, &BTreeSet::from(["wrong".to_owned()])));
        for path in ["/data", "/sops/mac", "/sops/age/0/enc"] {
            let mut damaged = doc.clone();
            *damaged.pointer_mut(path).unwrap() = Value::Null;
            assert!(!value.accepts(&serde_json::to_vec(&damaged).unwrap(), &expected));
        }
    }
}
