//! GitHub settings use two distinct doors. Trust edits only replace the
//! draft by revision. A new key gets a standalone, reconciled secret Apply
//! and can carry only the public App metadata beside the sealed document.
use super::*;
use daedalus_deploy::github_app::{self, SiteGithub, TrustedAccount};
use serde_json::json;
use sha2::{Digest, Sha256};

/// The integration tokens a secret Apply replaces (app lib/cloudflare-token.ts,
/// lib/vercel-token.ts: their file and their name).
// The browser doors are settings.replace_{cloudflare,vercel}_token
// (service/web/site/tokens.rs): the candidate is checked by the edge reader
// that holds the current token, then sealed and handed here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Token {
    Cloudflare,
    Vercel,
}
impl Token {
    pub(crate) fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Cloudflare => ("vault/cloudflare-api-token.sops", "cloudflare-api-token"),
            Self::Vercel => ("vault/vercel-api-token.sops", "vercel-api-token"),
        }
    }
}

fn refused() -> ApiError {
    unavailable("GitHub settings could not be applied")
}
fn github(doc: &Value) -> Option<SiteGithub> {
    let filled = executor::desired(doc, None)?;
    Some(SiteGithub {
        base_domain: filled["identity"]["baseDomain"].as_str()?.to_owned(),
        control_plane: filled["identity"]
            .get("controlPlane")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        app: serde_json::from_value(filled["github"]["app"].clone()).ok()?,
        trusted_accounts: serde_json::from_value(filled["github"]["trustedAccounts"].clone())
            .ok()?,
    })
}

fn pending(names: impl Iterator<Item = String>) -> Option<String> {
    let names = names.collect::<Vec<_>>();
    (!names.is_empty()).then(|| {
        format!(
            "Apply or undo the pending changes first ({}): replacing a secret is its own Apply.",
            names.join(", ")
        )
    })
}

fn trust_document(
    read: &SiteRead,
    files: bool,
    current: Option<&Value>,
    list: &[TrustedAccount],
) -> Result<Option<String>, ApiError> {
    let committed = read.committed.as_ref().ok_or_else(refused)?;
    let mut desired = executor::desired(committed, current).ok_or_else(refused)?;
    let site = github(&desired).ok_or_else(refused)?;
    if github_app::trusted_accounts_error(list, site.app.as_ref()).is_some() {
        return Err(refused());
    }
    desired["github"]["trustedAccounts"] = json!(list);
    render::site(&desired).ok_or_else(refused)?;
    if let Some(network) = current.and_then(|d| d.get(network::MEMBER)) {
        desired[network::MEMBER] = network.clone();
    } else {
        let net = read
            .network
            .as_ref()
            .map_err(|_| refused())?
            .as_deref()
            .map(serde_json::from_slice::<Value>)
            .transpose()
            .map_err(|_| refused())?;
        if preview::unchanged_site(
            committed,
            &desired,
            files,
            read.modules.as_ref(),
            net.as_ref(),
        )
        .ok_or_else(refused)?
        {
            return Ok(None);
        }
    }
    Ok(Some(desired.to_string()))
}

impl Api {
    pub(crate) fn github_committed(&self) -> Result<Option<SiteGithub>, ApiError> {
        self.has(Capability::SiteDraft)?;
        let read = read_site(self.site_dir()?, self.modules_writer)?;
        read.committed
            .map(|v| github(&v).ok_or_else(refused))
            .transpose()
    }

    /// Read the revision first. The caller retries the entire decision, not
    /// just a stale replacement list, after a conflicting edit.
    pub(crate) fn github_trust(&self) -> Result<(i64, SiteGithub), ApiError> {
        self.has(Capability::SiteDraft)?;
        let state = crate::controller::api::draft::read()?;
        if state.owner != wire::SiteDraftOwner::Store {
            return Err(refused());
        }
        let site: Value =
            serde_json::from_str(&self.apply_site()?.desired).map_err(|_| refused())?;
        Ok((state.revision, github(&site).ok_or_else(refused)?))
    }

    pub(crate) fn github_save_trust(
        &self,
        revision: i64,
        expected: &SiteGithub,
        list: &[TrustedAccount],
        actor: &str,
    ) -> Result<bool, ApiError> {
        self.has(Capability::SiteDraft)?;
        let _guard = publication::lock()?;
        let state = crate::controller::api::draft::read()?;
        if state.owner != wire::SiteDraftOwner::Store {
            return Err(refused());
        }
        if state.revision != revision {
            return Ok(false);
        }
        let current = state
            .document
            .as_deref()
            .map(serde_json::from_str::<Value>)
            .transpose()
            .map_err(|_| refused())?;
        let read = read_site(self.site_dir()?, self.modules_writer)?;
        let committed = read.committed.as_ref().ok_or_else(refused)?;
        let desired = executor::desired(committed, current.as_ref()).ok_or_else(refused)?;
        if github(&desired).as_ref() != Some(expected) {
            return Ok(false);
        }
        let document = trust_document(&read, self.modules_writer, current.as_ref(), list)?;
        match crate::controller::api::draft::write(wire::SiteDraftWrite {
            expected: revision,
            actor: actor.into(),
            document,
        })?
        .outcome
        {
            wire::SiteDraftOutcome::Written => Ok(true),
            wire::SiteDraftOutcome::Conflict => Ok(false),
            wire::SiteDraftOutcome::NotOwner => Err(refused()),
        }
    }

    pub(crate) fn github_blocker(&self) -> Result<Option<String>, ApiError> {
        let preview = self.setup_preview()?;
        Ok(preview
            .blocked
            .or_else(|| pending(preview.changed.into_iter().map(|c| c.name))))
    }

    pub(crate) fn github_apply(
        &self,
        actor: &str,
        ciphertext: &str,
        prior: &SiteGithub,
        new: Option<&SiteGithub>,
    ) -> Result<Result<String, String>, ApiError> {
        let pins = Self::deploy_recipients().map_err(|_| refused())?;
        if !daedalus_controller_core::vault::github_envelope(ciphertext.as_bytes(), &pins) {
            return Err(refused());
        }
        self.secret_apply(
            actor,
            "replace github-app",
            ("vault/github-app.sops", ciphertext),
            |committed| {
                if github(committed).as_ref() != Some(prior) {
                    return Ok(Err("The committed GitHub App changed. Try again.".into()));
                }
                let Some(site) = new else { return Ok(Ok(None)) };
                let mut doc = committed.clone();
                let app = site.app.as_ref().ok_or_else(refused)?;
                if site.trusted_accounts != prior.trusted_accounts
                    || github_app::trusted_accounts_error(&site.trusted_accounts, Some(app))
                        .is_some()
                {
                    return Err(refused());
                }
                doc["github"] = json!({"app":app,"trustedAccounts":site.trusted_accounts});
                Ok(Ok(Some(doc)))
            },
        )
    }

    /// An integration token replaced as its own Apply (Settings ›
    /// Integrations › Cloudflare or Vercel), sealed for the vault by the
    /// caller and checked again here, where only ciphertext crosses.
    pub(crate) fn token_apply(
        &self,
        actor: &str,
        token: Token,
        ciphertext: &str,
    ) -> Result<Result<String, String>, ApiError> {
        let pins = Self::deploy_recipients().map_err(|_| refused())?;
        if !daedalus_controller_core::vault::app_envelope(ciphertext.as_bytes(), &pins) {
            return Err(refused());
        }
        let (file, name) = token.names();
        self.secret_apply(
            actor,
            &format!("replace {name}"),
            (file, ciphertext),
            |_| Ok(Ok(None)),
        )
    }

    /// A secret replaced as its own Apply (Settings › Integrations): the
    /// sealed file, README.md and the stamp, and site.json when the secret's
    /// identity lives in the document. Refused while other changes wait, so
    /// the commit is the secret alone. `site` sees the committed document and
    /// answers the document to write beside the secret, none, or a refusal.
    pub(crate) fn secret_apply(
        &self,
        actor: &str,
        summary: &str,
        (file, ciphertext): (&str, &str),
        site: impl FnOnce(&Value) -> Result<Result<Option<Value>, String>, ApiError>,
    ) -> Result<Result<String, String>, ApiError> {
        self.has(Capability::Root)?;
        self.has(Capability::ApplyRunner)?;
        let _guard = publication::lock()?;
        let owner = publication::Owner::configured()?.ok_or_else(refused)?;
        owner.fence().ok_or_else(refused)?;
        let mut store = open_store()?;
        let g = self.gather(&store)?;
        if let Some(reason) = self.reconcile(&mut store, &g.fetched.status)? {
            return Ok(Err(reason));
        }
        if let Some(phase) = &g.running {
            return Ok(Err(format!("an apply is already running ({phase})")));
        }
        let preview = executor::preview(&g.inputs()).ok_or_else(refused)?;
        if let Some(reason) = preview
            .preview
            .blocked
            .or_else(|| pending(preview.preview.changed.into_iter().map(|c| c.name)))
        {
            return Ok(Err(reason));
        }
        let committed = g.read.committed.as_ref().ok_or_else(refused)?;
        let doc = match site(committed)? {
            Ok(doc) => doc,
            Err(reason) => return Ok(Err(reason)),
        };
        let text = |v: Option<Vec<u8>>| {
            v.and_then(|bytes| String::from_utf8(bytes).ok())
                .ok_or_else(refused)
        };
        let mut facts = g.fetched.facts.clone();
        if !facts.is_object() {
            return Err(refused());
        }
        facts["writtenAt"] = written_at().into();
        facts["writtenBy"] = json!({"actor":actor,"door":"apply"});
        let mut files = json!({
            "README.md":text(render::readme(&preview.desired))?,
            "daedalus.json":text(render::stamp(&facts))?,
        });
        files[file] = ciphertext.into();
        if let Some(doc) = doc {
            files["site.json"] = text(render::site(&doc))?.into();
        }
        let commit = site_edit::commit_switch()?;
        let operation = crate::util::mint_id();
        let payload=json!({"actor":actor,"summary":summary,"files":files,"commit":commit,"base":g.read.base,"operation":operation}).to_string();
        let digest = Sha256::digest(payload.as_bytes()).into();
        let base = serde_json::to_string(&g.read.base).map_err(|_| refused())?;
        let lease = publication::Lease::planned(
            Some(owner),
            &operation,
            &mut store,
            &digest,
            &base,
            actor,
            &g.fetched,
            commit,
        )?;
        let answer = self.root_run_as(
            wire::RootRun {
                verb: APPLY_VERB.into(),
                selectors: Default::default(),
                payload: Some(payload),
                detach: Some(true),
            },
            None,
            lease,
        )?;
        if answer.outcome == Some(wire::Outcome::Refused) {
            let _ = store.apply_op_settle(&operation, State::NotApplied, None);
            return Ok(Err("the apply was refused".into()));
        }
        let _ = store.apply_op_started(&operation, &answer.run);
        Ok(Ok(answer.run))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> SiteRead {
        SiteRead {
            committed: Some(json!({
                "schemaVersion":1,
                "identity":{"hostname":"home","owner":"operator","baseDomain":"example.org","timezone":"UTC","operator":{"user":"user","group":"group"}},
                "network":{"lanIp":"192.0.2.1","interface":null,"gateway":null,"wanHost":"test.example.org","ddns":{"host":"","interval":""},"dhcp":{"active":false,"router":"","start":"","end":"","leaseTime":""},"dnsUpstreams":[]},
                "mail":{"sender":"","alertTo":""},
                "cloudflare":{"accountId":"","zoneId":"","tunnelId":""},
                "github":{"app":{"id":1,"slug":"sample","clientId":"example","htmlUrl":"https://github.com/apps/sample","owner":"operator","ownerId":1}}
            })),
            site_bytes: None,
            nodes: Ok(None),
            modules: None,
            network: Ok(None),
            modules_file: Ok(None),
            base: Base {
                head: None,
                files: Default::default(),
            },
        }
    }

    #[test]
    fn github_trust_preserves_network_edits_and_committed_ownership() {
        let read = fixture();
        let mut draft = executor::desired(read.committed.as_ref().unwrap(), None).unwrap();
        draft["github"]["app"]["ownerId"] = 9.into();
        draft["identity"]["timezone"] = "Etc/UTC".into();
        draft[network::MEMBER] = json!({"exits":{},"overrides":{}});
        let account = TrustedAccount {
            login: "team".into(),
            id: 7,
        };
        let raw = trust_document(&read, true, Some(&draft), std::slice::from_ref(&account))
            .unwrap()
            .unwrap();
        let saved: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(saved["github"]["app"]["ownerId"], 1);
        assert_eq!(saved["github"]["trustedAccounts"][0]["id"], 7);
        assert_eq!(saved["identity"]["timezone"], "Etc/UTC");
        assert_eq!(saved[network::MEMBER], draft[network::MEMBER]);
        assert!(trust_document(&read, true, Some(&draft), &[account.clone(), account]).is_err());
        assert!(trust_document(
            &read,
            true,
            Some(&draft),
            &[TrustedAccount {
                login: "operator".into(),
                id: 1
            }]
        )
        .is_err());
        assert!(trust_document(&read, true, None, &[]).unwrap().is_none());
    }
    #[test]
    fn github_secret_changes_are_standalone() {
        assert_eq!(pending(std::iter::empty()), None);
        assert_eq!(pending(["site".into(),"nodes".into()].into_iter()).as_deref(),Some("Apply or undo the pending changes first (site, nodes): replacing a secret is its own Apply."));
    }
}
