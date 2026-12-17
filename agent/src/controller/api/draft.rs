//! `site.draft.*` (wave 6.5.3): the site draft in the controller's store
//! (store crate `draft` has the protocol and the table of owners).
//!
//! The store file is the one `DAEDALUS_CONTROLLER_STORE` names; each call
//! opens it for the length of one transaction, beside the history mirror's
//! connection (SQLite serializes the writers; the busy timeout covers the
//! wait). A store that cannot be opened is `unavailable`, never an empty
//! draft. The document is passed through as the exact text the app wrote and
//! never logged; a refusal names its reason only.
use super::*;
use daedalus_store::draft::{self, Owner, Write};
use daedalus_store::Store;

fn owner(o: Owner) -> wire::SiteDraftOwner {
    match o {
        Owner::Legacy => wire::SiteDraftOwner::Legacy,
        Owner::MovingIn => wire::SiteDraftOwner::MovingIn,
        Owner::Store => wire::SiteDraftOwner::Store,
        Owner::MovingOut => wire::SiteDraftOwner::MovingOut,
    }
}

fn open() -> Result<Store, ApiError> {
    let file = std::env::var_os("DAEDALUS_CONTROLLER_STORE").ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unavailable,
            "the controller is not told where its store is",
        )
    })?;
    Store::open(std::path::Path::new(&file)).map_err(|_| {
        ApiError::new(
            ErrorCode::Unavailable,
            "the controller's store cannot be opened; the draft is never taken for empty",
        )
    })
}

/// A store error as an answer. Only the protocol's own refusals (stale
/// handoff, wrong digest, invalid document) reach the caller, as
/// `bad_request`; their text holds no input.
fn refused(e: anyhow::Error) -> ApiError {
    ApiError::new(ErrorCode::BadRequest, format!("`site.draft`: {e}"))
}

fn text(bytes: Option<Vec<u8>>) -> Result<Option<String>, ApiError> {
    bytes
        .map(|b| {
            String::from_utf8(b)
                .map_err(|_| ApiError::new(ErrorCode::Internal, "the stored draft is not UTF-8"))
        })
        .transpose()
}

// The methods: free of the API's state, which they never read.
pub(super) fn read() -> Result<wire::SiteDraft, ApiError> {
    let d = open()?.draft_read().map_err(refused)?;
    let sha256 = draft::digest(d.document.as_deref());
    Ok(wire::SiteDraft {
        owner: owner(d.owner),
        generation: d.generation,
        revision: d.revision,
        document: text(d.document)?,
        sha256,
        imported: d.imported,
        released: d.released,
    })
}

pub(super) fn write(p: wire::SiteDraftWrite) -> Result<wire::SiteDraftWritten, ApiError> {
    use wire::SiteDraftOutcome as O;
    let mut store = open()?;
    let (outcome, revision, now) = match store
        .draft_write(
            p.expected,
            p.document.as_deref().map(str::as_bytes),
            &p.actor,
        )
        .map_err(refused)?
    {
        Write::Written { revision } => (O::Written, revision, Owner::Store),
        Write::Conflict { revision } => (O::Conflict, revision, Owner::Store),
        Write::NotOwner { owner } => (
            O::NotOwner,
            store.draft_read().map_err(refused)?.revision,
            owner,
        ),
    };
    Ok(wire::SiteDraftWritten {
        outcome,
        revision,
        owner: owner(now),
    })
}

pub(super) fn handoff(p: wire::SiteDraftHandoff) -> Result<wire::SiteDraftHandedOff, ApiError> {
    use wire::SiteDraftStep as S;
    let bad = |m: &str| ApiError::new(ErrorCode::BadRequest, format!("`site.draft.handoff`: {m}"));
    let mut store = open()?;
    match p.step {
        S::BeginStore | S::BeginLegacy => {
            if p.generation.is_some() || p.document.is_some() || p.sha256.is_some() {
                return Err(bad("a begin takes no generation, document or digest"));
            }
            store
                .draft_begin(if p.step == S::BeginStore {
                    Owner::Store
                } else {
                    Owner::Legacy
                })
                .map_err(refused)?;
        }
        S::Import => {
            let (Some(g), Some(sha), Some(actor)) = (p.generation, &p.sha256, &p.actor) else {
                return Err(bad("an import takes a generation, a digest and an actor"));
            };
            store
                .draft_import(g, p.document.as_deref().map(str::as_bytes), sha, actor)
                .map_err(refused)?;
        }
        S::Release => {
            let (Some(g), Some(sha)) = (p.generation, &p.sha256) else {
                return Err(bad("a release takes a generation and a digest"));
            };
            if p.document.is_some() {
                return Err(bad("a release takes no document"));
            }
            store.draft_release(g, sha).map_err(refused)?;
        }
    }
    let d = store.draft_read().map_err(refused)?;
    Ok(wire::SiteDraftHandedOff {
        owner: owner(d.owner),
        generation: d.generation,
        revision: d.revision,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(
        step: wire::SiteDraftStep,
        generation: Option<i64>,
        document: Option<&str>,
        sha256: Option<String>,
    ) -> Result<wire::SiteDraftHandedOff, ApiError> {
        handoff(wire::SiteDraftHandoff {
            step,
            generation,
            document: document.map(String::from),
            sha256,
            actor: Some("op".into()),
        })
    }

    /// One process, one env: the store is named once, for this test alone.
    #[test]
    fn the_handoff_and_a_conflict_through_the_methods() {
        let dir = std::env::temp_dir().join(format!("api-draft-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let file = dir.canonicalize().unwrap().join("core.sqlite");
        std::env::set_var("DAEDALUS_CONTROLLER_STORE", &file);
        assert_eq!(read().unwrap().owner, wire::SiteDraftOwner::Legacy);
        // A begin carrying a document is refused before anything moves.
        assert!(step(wire::SiteDraftStep::BeginStore, None, Some("{}"), None).is_err());
        let begun = handoff(wire::SiteDraftHandoff {
            step: wire::SiteDraftStep::BeginStore,
            generation: None,
            document: None,
            sha256: None,
            actor: None,
        })
        .unwrap();
        assert_eq!(begun.owner, wire::SiteDraftOwner::MovingIn);
        let doc = "{\"identity\":{\"timezone\":\"UTC\"}}";
        let g = Some(begun.generation);
        // A wrong digest is refused and nothing moves.
        assert!(step(
            wire::SiteDraftStep::Import,
            g,
            Some(doc),
            Some("absent".into())
        )
        .is_err());
        assert_eq!(read().unwrap().owner, wire::SiteDraftOwner::MovingIn);
        let landed = step(
            wire::SiteDraftStep::Import,
            g,
            Some(doc),
            Some(draft::digest(Some(doc.as_bytes()))),
        )
        .unwrap();
        assert_eq!(landed.owner, wire::SiteDraftOwner::Store);
        let now = read().unwrap();
        assert_eq!(now.document.as_deref(), Some(doc));
        assert_eq!(now.sha256, draft::digest(Some(doc.as_bytes())));
        let first = write(wire::SiteDraftWrite {
            expected: now.revision,
            document: None,
            actor: "op".into(),
        })
        .unwrap();
        assert_eq!(first.outcome, wire::SiteDraftOutcome::Written);
        let second = write(wire::SiteDraftWrite {
            expected: now.revision,
            document: Some(doc.into()),
            actor: "op".into(),
        })
        .unwrap();
        assert_eq!(second.outcome, wire::SiteDraftOutcome::Conflict);
        assert_eq!(second.revision, first.revision);
        // The way back, then a write: the store no longer owns the draft.
        let back = step(wire::SiteDraftStep::BeginLegacy, None, None, None).unwrap();
        assert_eq!(back.owner, wire::SiteDraftOwner::MovingOut);
        step(
            wire::SiteDraftStep::Release,
            Some(back.generation),
            None,
            Some("absent".into()),
        )
        .unwrap();
        let after = write(wire::SiteDraftWrite {
            expected: read().unwrap().revision,
            document: Some(doc.into()),
            actor: "op".into(),
        })
        .unwrap();
        assert_eq!(after.outcome, wire::SiteDraftOutcome::NotOwner);
        assert_eq!(after.owner, wire::SiteDraftOwner::Legacy);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
