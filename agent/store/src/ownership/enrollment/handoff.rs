//! The enrollment rows the store took over from the app in wave 6.4.3, and how
//! a store gets its enrollment tables: a snapshot staged once, compared and
//! handed to the controller. The Postgres side of that handoff, in both
//! directions, went with the database in wave 6.10.3; the box's own rows are
//! here already, and only the tests stage one now.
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

    /// `first` and `second` are two independent reads of a paused source. A retry verifies the previous copy instead of importing
    /// again. A completed transfer stays paused until separately resumed.
    pub fn stage_enrollment<'a>(
        &mut self,
        epoch: &'a str,
        first: &Snapshot,
        second: &Snapshot,
    ) -> Result<Fence<'a>> {
        let expected = second.checkpoint()?;
        ensure!(first.checkpoint()? == expected, "enrollment source changed");
        let legacy = Fence {
            family: FAMILY,
            executor: Executor::Legacy,
            generation: 1,
            epoch,
        };
        let rust = Fence {
            executor: Executor::Rust,
            generation: 2,
            ..legacy
        };
        if !self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM migrations WHERE area='ownership')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            self.enroll_family(legacy)?;
        }
        let state = self
            .0
            .query_row(
                "SELECT generation,paused FROM owners WHERE family=?",
                [FAMILY],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?)),
            )
            .optional()?;
        if let Some((2, true)) = state {
            ensure!(
                self.enrollment_checkpoint(rust)? == expected,
                "stale enrollment replica"
            );
            ensure!(
                self.0.query_row(
                    "SELECT checkpoint=? FROM owners WHERE family=?",
                    params![expected, FAMILY],
                    |r| r.get::<_, Option<bool>>(0)
                )? == Some(true),
                "not initial transfer"
            );
            return Ok(rust);
        }
        if state.is_none() {
            self.enroll_family(legacy)?;
        }
        if !matches!(state, Some((1, true))) {
            self.pause(legacy)?;
        }
        if !self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM migrations WHERE area='enrollment')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            self.import_enrollment(legacy, first, &expected)?;
        }
        let copied = self.enrollment_checkpoint(legacy)?;
        self.transfer(legacy, Executor::Rust, &expected, &copied)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
