//! A resolver-backed target is not a free-form pin. Authenticate the file
//! against the Nix registry and compare the complete request, including
//! unchanged fields. This covers the browser, MCP and direct root requests.
use super::*;
use std::os::unix::fs::MetadataExt;

pub(super) struct Guard {
    source: version::Candidate,
    request: version::Request,
}

impl Guard {
    pub(super) fn from_header(header: &Header) -> Option<Self> {
        let Header::Version { pins, request, .. } = header else {
            return None;
        };
        Some(Self {
            source: pins.get(&request.target)?.candidate.clone()?,
            request: request.clone(),
        })
    }

    pub(super) fn matches(&self) -> bool {
        self.read().is_ok_and(|c| {
            c.get("current") == Some(&Value::Bool(false))
                && c.get("blocked") == Some(&Value::Null)
                && c.get("version").and_then(Value::as_str).is_some_and(|v| {
                    self.request
                        .values
                        .get("version")
                        .is_some_and(|value| value == v)
                })
                && self
                    .source
                    .candidate_nixpkgs
                    .as_ref()
                    .is_none_or(|n| c.get("nixpkgs").and_then(Value::as_str) == Some(n.as_str()))
                && self.source.candidate_recipe.as_ref().is_none_or(|recipe| {
                    c.get("recipe").and_then(Value::as_str) == Some(recipe.as_str())
                })
                && self.request.values.get("rev").is_none_or(|rev| {
                    c.get("resolvedRev").and_then(Value::as_str) == Some(rev.as_str())
                })
                && c.get("values") == Some(&json!(self.request.values))
        })
    }

    fn read(&self) -> Result<Value> {
        const MAX: u64 = 16 * 1024;
        let path = Path::new(&self.source.candidate_file);
        if !path.is_absolute() {
            bail!("invalid candidate path")
        }
        let file = File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY)
            .open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file()
            || meta.uid() != self.source.uid
            || meta.mode() & 0o022 != 0
            || meta.len() > MAX
        {
            bail!("untrusted candidate");
        }
        let mut bytes = Vec::new();
        file.take(MAX + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX {
            bail!("oversized candidate")
        }
        Ok(serde_json::from_slice(&bytes)?)
    }
}
