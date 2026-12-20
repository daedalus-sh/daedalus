//! 6.8.4. The only target for a register or Apply export. Call from the
//! serialized site writer with fresh inputs under its lock. This never
//! writes Git itself. A returned body is not proof of a committed effect.
use crate::{
    apps::{parse_committed_with_policy, register_file, App},
    desired::{export_with_policy, import_with_policy, PublicClientSettings},
    mirror::{Checkpoint, Table},
};
use anyhow::{anyhow, ensure, Result};
use daedalus_store::{
    ownership::{Admission, Fence, Observation, Request},
    Store,
};
use sha2::{Digest, Sha256};

pub const FAMILY: &str = "deploy";
const TARGET: &str = "site/apps.json";

/// The managed file, editable rows and independently loaded policy, read
/// at one revision. Only the host adapter supplies these values.
#[derive(Clone, Copy)]
pub struct Registry<'a> {
    pub head: &'a str,
    pub file: &'a [u8],
    pub at: Checkpoint,
    pub rows: &'a [App],
    pub policy: &'a PublicClientSettings,
}

fn fingerprint(value: &impl serde::Serialize) -> Result<[u8; 32]> {
    Ok(Sha256::digest(serde_json::to_vec(value)?).into())
}

impl Registry<'_> {
    fn revision(&self) -> Result<[u8; 32]> {
        ensure!(
            !self.head.is_empty() && self.at.epoch != [0; 16] && self.at.position >= 0,
            "incomplete registry revision"
        );
        import_with_policy(self.file, self.policy).map_err(anyhow::Error::msg)?;
        let desired = export_with_policy(self.rows, self.policy).map_err(anyhow::Error::msg)?;
        fingerprint(&(
            self.head,
            self.at.epoch,
            self.at.position,
            self.policy,
            Sha256::digest(self.file).as_slice(),
            Sha256::digest(&desired).as_slice(),
        ))
    }
}

/// Compare all seven captured tables, including empty tables. Keep only
/// hashes. Input ordering is immaterial, cardinality is not.
pub fn history(tables: &[Vec<String>; 7]) -> Result<[u8; 32]> {
    let mut h = Sha256::new();
    for (table, records) in Table::ALL.iter().zip(tables) {
        h.update(table.name().as_bytes());
        h.update((records.len() as u64).to_be_bytes());
        let mut hashes = Vec::with_capacity(records.len());
        for row in records {
            ensure!(
                serde_json::from_str::<serde_json::Value>(row).is_ok_and(|v| v.is_object()),
                "invalid history row"
            );
            hashes.push(Sha256::digest(row.as_bytes()));
        }
        hashes.sort_unstable();
        for hash in hashes {
            h.update(hash);
        }
    }
    Ok(h.finalize().into())
}

#[derive(Clone, Copy, serde::Serialize)]
pub enum Kind {
    Register,
    Apply,
}

/// A site-writer request. The active owner must recompute the same bytes
/// against a fresh snapshot before either exporter can publish.
pub struct Export<'a> {
    owner: Fence<'a>,
    kind: Kind,
    intent: [u8; 32],
    actor: String,
    key: String,
}

impl<'a> Export<'a> {
    fn render(kind: Kind, input: Registry<'_>) -> Result<Vec<u8>> {
        match kind {
            Kind::Apply => export_with_policy(input.rows, input.policy).map_err(anyhow::Error::msg),
            Kind::Register => {
                let prior = parse_committed_with_policy(
                    std::str::from_utf8(input.file)?,
                    input.policy.clone(),
                )
                .ok_or_else(|| anyhow!("invalid committed apps"))?;
                let file =
                    register_file(input.rows, &prior).ok_or_else(|| anyhow!("invalid register"))?;
                Ok(file.text.into_bytes())
            }
        }
    }

    pub fn preview(
        owner: Fence<'a>,
        kind: Kind,
        actor: &str,
        key: &str,
        input: Registry<'_>,
    ) -> Result<Self> {
        ensure!(owner.family == FAMILY, "wrong family");
        let output = Self::render(kind, input)?;
        ensure!(output != input.file, "no registry change");
        let intent = fingerprint(&(kind, input.revision()?, Sha256::digest(&output).as_slice()))?;
        Ok(Self {
            owner,
            kind,
            intent,
            actor: actor.into(),
            key: key.into(),
        })
    }

    fn request(&self) -> Request<'_> {
        Request {
            principal: &self.actor,
            operation: match self.kind {
                Kind::Apply => "apps.export",
                Kind::Register => "apps.register",
            },
            target: TARGET,
            key: &self.key,
            intent: &self.intent,
        }
    }

    /// Record intent before the site writer gets any bytes. The writer must
    /// compare both the exact head and the prior file under its lock. Every
    /// attempted effect, even an apparently successful one, needs readback.
    pub fn submit(
        &self,
        store: &mut Store,
        f: Fence,
        current: Registry<'_>,
        permitted: bool,
        send: impl FnOnce(i64, &str, &[u8], &[u8]) -> Result<()>,
    ) -> Result<i64> {
        ensure!(f == self.owner, "wrong exporter generation");
        let output = Self::render(self.kind, current)?;
        ensure!(
            fingerprint(&(
                self.kind,
                current.revision()?,
                Sha256::digest(&output).as_slice()
            ))? == self.intent,
            "registry changed"
        );
        let request = self.request();
        let Admission::New(id) = store.admit(f, request, permitted)? else {
            anyhow::bail!("inspect existing publication")
        };
        store.begin_effect(f, id, request, permitted)?;
        send(id, current.head, current.file, &output)?;
        Ok(id)
    }

    /// Inspect a run-correlated local commit through the trusted site writer.
    /// A failed or missing upstream push is handled separately by Apply.
    /// A missing callback, an unchanged checkout or a timeout is not proof
    /// of non-execution. Keep such a run uncertain until explicitly settled.
    pub fn observe(
        &self,
        store: &mut Store,
        f: Fence,
        id: i64,
        before: Registry<'_>,
        evidence: Evidence<'_>,
    ) -> Result<()> {
        ensure!(f == self.owner, "wrong exporter generation");
        let output = Self::render(self.kind, before)?;
        ensure!(
            fingerprint(&(
                self.kind,
                before.revision()?,
                Sha256::digest(&output).as_slice()
            ))? == self.intent,
            "different preview"
        );
        let observation = match evidence {
            Evidence::Committed {
                run,
                parent,
                revision,
                file,
            } => {
                ensure!(
                    run == id
                        && before.head == parent
                        && !revision.is_empty()
                        && parent != revision
                        && output == file,
                    "unverified publication"
                );
                Observation::Applied
            }
            Evidence::RefusedBeforeCommit { run } => {
                ensure!(run == id, "unverified refusal");
                Observation::NotApplied
            }
        };
        store.observe_matching(f, id, self.request(), observation)
    }
}

pub enum Evidence<'a> {
    Committed {
        run: i64,
        parent: &'a str,
        revision: &'a str,
        file: &'a [u8],
    },
    RefusedBeforeCommit {
        run: i64,
    },
}
