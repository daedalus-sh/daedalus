//! Who belongs, for an owner (controller/who.rs): what every computer holds
//! by now, who has not heard of a removal yet, and the one recovery key.
//!
//! | endpoint               | what                                                   |
//! |------------------------|--------------------------------------------------------|
//! | `GET /access/api/who`  | computers without the list; removals not heard yet, by whom and since when; whether the recovery key gave the settings to another computer |
//!
//! **One recovery key.** The key an owner signs in with again (recovery.rs)
//! also stands in the words every computer keeps, and names there who holds
//! the settings. A home has one, the key of the owner who first made it so;
//! another owner's key lets that owner in and does nothing more. The store
//! changes first and the word follows. Where the word failed, or a key ended
//! some other way, the words name none until the page's offer is taken.
use super::*;
use crate::controller::{link::Registry, who::Home, who::Named};
use daedalus_core::{identity::node_id_of, meeting::signed::Bytes32};
use daedalus_people::{RecoveryRefusal, TypedKey};

/// The list, and the registry that tells the computers.
pub(super) struct Belonging {
    registry: Arc<Registry>,
    home: Arc<Home>,
}

fn named(me: &Principal, key: &TypedKey) -> Named {
    Named {
        key: Bytes32(key.signer().public_key().to_bytes()),
        person: me.person.id,
        name: me.person.username.clone(),
        digest: Bytes32(key.digest()),
    }
}

impl Belonging {
    /// Whose key the home's is. One that is no longer live is taken out of
    /// the words.
    fn owner(&self, people: &People) -> Result<Option<Named>> {
        let view = self.home.view();
        let Some(named) = view.named else {
            return Ok(None);
        };
        if people.recovery_key_of(named.person)? == Some(named.digest.0) {
            return Ok(Some(named));
        }
        if !view.overruled {
            self.home.name_recovery(None, None)?;
            self.registry.refresh_who()?;
        }
        Ok(None)
    }

    /// After whatever may have ended a key.
    pub(super) fn settle(this: Option<Self>, people: &People) {
        if let Some(Err(error)) = this.map(|b| b.owner(people)) {
            tracing::error!(error = %format!("{error:#}"), "the recovery key in the list");
        }
    }

    /// The home's recovery key as `me` is told of it.
    pub(super) fn recovery(&self, people: &People, me: &Principal) -> Result<Value> {
        let owner = self.owner(people)?;
        Ok(json!({
            "key": match &owner {
                None => "none",
                Some(n) if n.person == me.person.id => "mine",
                Some(_) => "other",
            },
            "of": owner.map(|n| n.name),
            "computers": self.home.view().computers,
        }))
    }

    /// The key `me` holds is the home's from now on, unless another owner's
    /// is.
    pub(super) fn name(&self, people: &People, me: &Principal, key: &TypedKey) -> Result<()> {
        if self
            .owner(people)?
            .is_some_and(|n| n.person != me.person.id)
        {
            return Ok(());
        }
        self.home.name_recovery(None, Some(named(me, key)))?;
        self.registry.refresh_who()?;
        Ok(())
    }

    /// `me` has the key `next` in place of the last. `used` is that one where
    /// it was typed: what it signs stands over everything else. The answer
    /// with the new key goes out whatever comes of this; the page offers it
    /// again.
    pub(super) fn replaced(&self, people: &People, me: &Principal, used: Option<&str>, next: &str) {
        let done = (|| {
            let next = TypedKey::read(next).context("a made key parses")?;
            // Nothing takes the settings back by itself (`hold`).
            if self.home.view().overruled {
                return Ok(());
            }
            let used = used.and_then(TypedKey::read).map(|k| k.signer());
            match used.filter(|k| self.home.recovers(k.public_key().as_bytes())) {
                Some(used) => {
                    self.home
                        .name_recovery(Some(&used), Some(named(me, &next)))?;
                    self.registry.refresh_who()?;
                    Ok(())
                }
                None => self.name(people, me, &next),
            }
        })();
        if let Err(error) = done {
            let error: anyhow::Error = error;
            tracing::error!(error = %format!("{error:#}"), "the new recovery key is not in the list");
        }
    }

    /// The recovery key gave the settings to another computer, and is typed
    /// here: this home holds them again.
    pub(super) fn hold(
        &self,
        me: &Principal,
        typed: &str,
    ) -> Result<std::result::Result<(), RecoveryRefusal>> {
        let key = TypedKey::read(typed);
        let Some(key) = key.filter(|k| {
            let signer = k.signer();
            self.home.recovers(signer.public_key().as_bytes())
        }) else {
            return Ok(Err(RecoveryRefusal::Key));
        };
        if self.home.view().overruled {
            self.home
                .name_recovery(Some(&key.signer()), Some(named(me, &key)))?;
            self.registry.refresh_who()?;
            tracing::warn!(person = %me.person.username, "the recovery key gave this home its settings again");
        }
        Ok(Ok(()))
    }

    fn told(&self) -> Value {
        let view = self.home.view();
        let nodes = self.registry.list();
        let on = |key: &[u8; 32]| {
            let id = node_id_of(key);
            nodes.iter().any(|n| n.id == id && n.connected)
        };
        json!({
            "overruled": view.overruled,
            "without": view.without.iter().map(|key| json!({
                "name": self.home.name_of(key),
                "on": on(key),
            })).collect::<Vec<_>>(),
            "removed": view.removed.iter().map(|r| json!({
                "name": r.name,
                "at": r.at,
                "waiting": r.by.iter().map(|key| self.home.name_of(key)).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })
    }
}

impl Gate {
    pub(super) fn belonging(&self) -> Option<Belonging> {
        let registry = self.registry()?;
        let home = registry.who()?.clone();
        Some(Belonging { registry, home })
    }

    pub(super) async fn who_belongs(
        &self,
        parts: &Parts,
        people: Arc<People>,
    ) -> Result<Response<Body>> {
        let Some(me) = self.principal(&parts.headers).await? else {
            return Ok(signed_out());
        };
        if me.person.role != Role::Owner {
            return Ok(refused(&Refusal::Forbidden));
        }
        let Some(belonging) = self.belonging() else {
            return Ok(unavailable());
        };
        let told = blocking(move || {
            belonging.owner(&people)?;
            Ok(belonging.told())
        })
        .await?;
        Ok(reply(StatusCode::OK, &told))
    }
}
