//! The enrollment rows the store took over from the app in wave 6.4.3: the
//! phones paired before that keep their token by the rules here. The handoff
//! itself is gone; a test stages such rows with `staging.rs`.
use super::*;

pub mod bindings;

impl Store {
    /// Read only through with_current_sessions. A match in the old phone
    /// table alone can never resurrect a revoked or replaced machine.
    pub fn preserved_phone(&self, f: Fence, id: &str, hash: &str) -> Result<bool> {
        ensure!(
            machines::valid_node_id(id) && digest(hash),
            "invalid phone lookup"
        );
        let tx = self.0.unchecked_transaction()?;
        invitations::ready(&tx, f)?;
        machines::installed(&tx)?;
        Ok(tx.query_row("SELECT EXISTS(SELECT 1 FROM enrollment_tokens t
            JOIN enrollment_legacy_links l ON l.id=t.node_id
            JOIN machines m ON m.id=l.id JOIN owners o ON o.family='machines'
            WHERE t.node_id=? AND t.token_hash=? AND l.withdrawn=0
            AND o.executor='rust' AND o.paused=0
            AND json_extract(m.image,'$.state')='approved'
            AND lower(json_extract(m.image,'$.public_key'))=l.public_key
            AND NOT EXISTS(SELECT 1 FROM enrollment_grants WHERE lower(hex(subject))=l.public_key))",
            params![id,hash],|row|row.get(0))?)
    }

    /// The approved machine whose preserved phone token has this digest, by the
    /// same rules as [`Self::preserved_phone`]; read only through
    /// with_current_sessions, like it. Its image is the registry's.
    pub fn preserved_machine(&self, f: Fence, hash: &str) -> Result<Option<machines::Image>> {
        ensure!(digest(hash), "invalid phone lookup");
        let id: Option<String> = self
            .0
            .query_row(
                "SELECT node_id FROM enrollment_tokens WHERE token_hash=?",
                [hash],
                |r| r.get(0),
            )
            .optional()?;
        let Some(id) = id else { return Ok(None) };
        if !self.preserved_phone(f, &id, hash)? {
            return Ok(None);
        }
        Ok(self
            .machines()?
            .into_iter()
            .find(|m| m.get("id").and_then(serde_json::Value::as_str) == Some(id.as_str())))
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
