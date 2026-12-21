//! The site edit (wave 6.5.6): what Settings, a cog, a roster or a project
//! switch shows of the document, and the one way they change it. The app's
//! `siteEdit` and `saveSiteEdit` (core/site/index.ts), with the controller
//! as the draft's only writer.
//!
//! `committed` is site.json as the checkout holds it, `desired` is it with
//! the draft's editable fields laid over (`executor::desired`, the same
//! overlay the Apply plans from), and the difference is measured against
//! what is in force (`preview::apply`), so the bar, the preview and this
//! edit can never disagree.
//!
//! A save reads the draft's revision first, lays the patch over the desired
//! document, checks it as the app did (the rules that need no network here;
//! the Cloudflare zone and the time zones are handed in by the caller), and
//! writes it at that revision. Another edit in between is a conflict, and the
//! patch is laid over the newer draft again, three times at most. A document
//! that equals what is in force drops the draft. A pending network.json edit
//! (`networkFile`) rides the draft untouched. Nothing here logs a value.
use super::*;
use daedalus_controller_core::apply::executor::EDITABLE;
use daedalus_controller_core::render::preview::{
    self as pv, KeysIn, ModuleKeys, Network, NodesFile, Snapshot, Writer,
};
use daedalus_store::draft::Write;
use serde_json::{json, Map};

/// The member of the draft a network.json edit rides in (core/site/network-file.ts `MEMBER`).
pub(crate) const NETWORK_MEMBER: &str = "networkFile";
/// A save lays its patch over a draft another edit moved, this many times.
const SAVE_ATTEMPTS: usize = 3;
/// The identities a commit can carry (core/site/file.ts `COMMIT_AUTHORS`).
const COMMIT_AUTHORS: [&str; 2] = ["box", "operator"];

/// `siteEdit`'s answer, before it is worded for a door.
pub(crate) struct SiteEdit {
    pub committed: Option<Value>,
    pub desired: Value,
    pub changes: Vec<&'static str>,
    pub module_changes: Vec<String>,
    /// site.json as committed, and as the next Apply would write it.
    pub before: Option<String>,
    pub after: String,
}

/// What a save needs from outside the checkout, asked only for the fields
/// the patch moves.
pub(crate) trait SaveChecks {
    /// The zone names this system's tzdata carries.
    fn timezones(&self) -> Vec<String>;
    /// The Cloudflare zones the token can see, as `(id, name)`; Err with why not.
    fn zones(&self) -> Result<Vec<(String, String)>, String>;
}

/// Why a save did not land. `Refused` carries the app's sentence (its thrown
/// message, which the browser shows); the others are the controller's.
#[derive(Debug)]
pub(crate) enum SaveError {
    Refused(String),
    Api(ApiError),
}
impl From<ApiError> for SaveError {
    fn from(e: ApiError) -> Self {
        Self::Api(e)
    }
}
fn refuse(m: impl Into<String>) -> SaveError {
    SaveError::Refused(m.into())
}

pub(crate) fn get_field<'a>(doc: &'a Value, field: &str) -> Option<&'a Value> {
    field.split('.').try_fold(doc, |o, k| o.get(k))
}
fn set_field(doc: &mut Value, field: &str, value: Value) -> Option<()> {
    let keys: Vec<&str> = field.split('.').collect();
    let (last, steps) = keys.split_last()?;
    let mut cursor = doc;
    for k in steps {
        let o = cursor.as_object_mut()?;
        cursor = o.entry(k.to_string()).or_insert_with(|| json!({}));
    }
    cursor.as_object_mut()?.insert(last.to_string(), value);
    Some(())
}

/// The site.json bytes an Apply would write for `doc`: without the module
/// keys once their own files hold them.
pub(crate) fn rendered(doc: &Value, modules_writer: bool) -> Option<String> {
    let mut doc = doc.clone();
    if modules_writer {
        doc.as_object_mut()?.remove("modules");
    }
    String::from_utf8(render::site(&doc)?).ok()
}

impl Api {
    fn edit_from(&self, read: &SiteRead, draft: Option<&Value>) -> Result<SiteEdit, ApiError> {
        let invalid = || unavailable("the site document cannot be read");
        let base = match &read.committed {
            Some(c) => c.clone(),
            None => fetch()?.site,
        };
        let desired = executor::desired(&base, draft).ok_or_else(invalid)?;
        let (changes, module_changes) = match &read.committed {
            None => (Vec::new(), Vec::new()),
            Some(committed) => {
                let network = read
                    .network
                    .as_ref()
                    .ok()
                    .and_then(Option::as_ref)
                    .and_then(|b| serde_json::from_slice::<Value>(b).ok());
                let empty = json!([]);
                let moved = BTreeSet::new();
                let preview = pv::apply(Snapshot {
                    committed: Some(committed),
                    desired: &desired,
                    records: &empty,
                    manifest: &empty,
                    secrets_moved: &moved,
                    machines: &empty,
                    nodes_file: NodesFile::Missing,
                    writer: Writer::Legacy,
                    running: None,
                    modules: read.modules.as_ref(),
                    network: Network::Unchanged,
                    module_keys: ModuleKeys::Unchanged,
                    keys_in: if self.modules_writer {
                        KeysIn::Files {
                            network: network.as_ref(),
                        }
                    } else {
                        KeysIn::Site
                    },
                })
                .ok_or_else(invalid)?;
                let words = preview
                    .changed
                    .into_iter()
                    .find(|c| c.name == "site")
                    .map(|c| c.fields)
                    .unwrap_or_default();
                // The bar's words are the plain fields, then the module words
                // (lib/module-switch.ts `siteBarFields`).
                let plain = preview.site.iter().filter(|f| !module_field(f)).count();
                let module_changes = words.into_iter().skip(plain).collect();
                (preview.site, module_changes)
            }
        };
        let before = read
            .site_bytes
            .as_ref()
            .and_then(|b| String::from_utf8(b.clone()).ok())
            .filter(|_| read.committed.is_some());
        let after = rendered(&desired, self.modules_writer).ok_or_else(invalid)?;
        Ok(SiteEdit {
            committed: read.committed.clone(),
            desired,
            changes,
            module_changes,
            before,
            after,
        })
    }

    /// `siteEdit`: committed, desired and the difference.
    pub(crate) fn site_edit(&self) -> Result<SiteEdit, ApiError> {
        self.has(Capability::SiteDraft)?;
        let read = read_site(self.site_dir()?, self.modules_writer)?;
        let store = open_store()?;
        let (draft, _) = draft_revision(&store)?;
        self.edit_from(&read, document(draft.as_ref()).as_ref())
    }

    /// `saveSiteEdit`: lay `patch` over the desired document and keep it.
    pub(crate) fn site_save(
        &self,
        patch: &Map<String, Value>,
        actor: &str,
        request_host: Option<&str>,
        checks: &dyn SaveChecks,
    ) -> Result<SiteEdit, SaveError> {
        self.has(Capability::SiteDraft)?;
        for field in patch.keys() {
            if !EDITABLE.contains(&field.as_str()) {
                return Err(refuse(format!("{field} is not editable")));
            }
        }
        for _ in 0..SAVE_ATTEMPTS {
            let read = read_site(self.site_dir()?, self.modules_writer)?;
            let mut store = open_store()?;
            let (stored, revision) = draft_revision(&store)?;
            let current = self.edit_from(&read, document(stored.as_ref()).as_ref())?;
            let mut next = current.desired.clone();
            for (field, value) in patch {
                set_field(&mut next, field, value.clone())
                    .ok_or_else(|| refuse(format!("{field} is not editable")))?;
            }
            keep_previous_address(current.committed.as_ref(), patch, &mut next)?;
            refuse_unknown(
                patch,
                current.committed.as_ref(),
                &next,
                request_host,
                checks,
            )?;
            // The whole document, not the patch: the decoder decides a field's type.
            if render::site(&next).is_none() {
                return Err(refuse("the site document does not decode"));
            }
            let network_file = read
                .network
                .as_ref()
                .ok()
                .and_then(Option::as_ref)
                .and_then(|b| serde_json::from_slice::<Value>(b).ok());
            let unchanged = match &current.committed {
                Some(c) => pv::unchanged_site(
                    c,
                    &next,
                    self.modules_writer,
                    read.modules.as_ref(),
                    network_file.as_ref(),
                )
                .ok_or_else(|| refuse("the site document does not decode"))?,
                None => false,
            };
            let member = stored.as_ref().and_then(|d| d.get(NETWORK_MEMBER)).cloned();
            let value = match member {
                Some(network) => {
                    let mut doc = next.clone();
                    doc.as_object_mut()
                        .ok_or_else(|| refuse("the site document does not decode"))?
                        .insert(NETWORK_MEMBER.into(), network);
                    Some(doc)
                }
                None if unchanged => None,
                None => Some(next.clone()),
            };
            let bytes = value
                .map(|v| serde_json::to_vec(&v))
                .transpose()
                .map_err(|_| ApiError::new(ErrorCode::Internal, "the draft"))?;
            match store
                .draft_write(revision, bytes.as_deref(), actor)
                .map_err(|_| unavailable("the site draft cannot be written"))?
            {
                Write::Written { .. } => return Ok(self.site_edit()?),
                Write::Conflict { .. } => continue,
                Write::NotOwner { .. } => {
                    return Err(unavailable(
                        "the site draft is not the controller's (site.draft.handoff)",
                    )
                    .into())
                }
            }
        }
        Err(refuse(
            "the site draft kept changing while this edit was saved; try again",
        ))
    }

    pub(crate) fn set_site_commit(&self, on: bool, actor: &str) -> Result<(), ApiError> {
        let mut store = open_store()?;
        store
            .set_preference(
                daedalus_store::preferences::Key::SiteCommit,
                &json!(on),
                actor,
            )
            .map_err(|_| unavailable("the controller's preferences cannot be written"))
    }
}

fn module_field(f: &str) -> bool {
    matches!(
        f,
        "modules.enabled"
            | "modules.web"
            | "modules.players"
            | "modules.hiddenProjects"
            | "github.trustedAccounts"
    )
}

/// Whether the commit switch is on (`site.commit`, false when never set):
/// what every Apply commits by (apply.rs `fetch`). The controller's since
/// wave 6.5.6 (`site.set_site_commit`), carried once from the app's row
/// (apply/carry.rs); the copy the app's inputs still carry is never read.
pub(crate) fn commit_switch() -> Result<bool, ApiError> {
    super::carry::commit_switch()
}

/// The draft document and its revision, the store owning it.
fn draft_revision(store: &Store) -> Result<(Option<Value>, i64), ApiError> {
    let d = store
        .draft_read()
        .map_err(|_| unavailable("the site draft cannot be read"))?;
    if d.owner != Owner::Store {
        return Err(unavailable(
            "the site draft is not the controller's yet (site.draft.handoff)",
        ));
    }
    let doc = d
        .document
        .map(|b| serde_json::from_slice::<Value>(&b))
        .transpose()
        .map_err(|_| unavailable("the site draft does not decode"))?;
    Ok((doc, d.revision))
}

/// The draft as a document to lay over: one that does not decode is none
/// (the app's `readDraft`: `isDoc(value) ? decode : null`).
fn document(stored: Option<&Value>) -> Option<Value> {
    let mut doc = stored?.clone();
    if let Some(o) = doc.as_object_mut() {
        o.remove(NETWORK_MEMBER);
    }
    render::decodes(&doc).then_some(doc)
}

fn unchanged(committed: Option<&Value>, patch: &Map<String, Value>, f: &str) -> bool {
    committed.is_some_and(|c| get_field(c, f) == patch.get(f))
}
fn text(v: Option<&Value>) -> &str {
    v.and_then(Value::as_str).unwrap_or("")
}

/// `keepPreviousAddress`: a rename keeps the committed label answering.
fn keep_previous_address(
    committed: Option<&Value>,
    patch: &Map<String, Value>,
    next: &mut Value,
) -> Result<(), SaveError> {
    let Some(was) = committed else { return Ok(()) };
    if !patch.contains_key("identity.controlPlane")
        || patch.contains_key("identity.controlPlanePrevious")
    {
        return Ok(());
    }
    let label = get_field(was, "identity.controlPlane")
        .cloned()
        .unwrap_or(Value::Null);
    let previous = get_field(was, "identity.controlPlanePrevious")
        .cloned()
        .unwrap_or(Value::Null);
    let set = |next: &mut Value, v: Value| {
        set_field(next, "identity.controlPlanePrevious", v)
            .ok_or_else(|| refuse("the site document does not decode"))
    };
    if get_field(next, "identity.controlPlane") == Some(&label) {
        return set(next, previous);
    }
    if !previous.is_null() {
        return Err(refuse(format!(
            "Confirm the move to {} first — {} is still answering beside it.",
            text(Some(&label)),
            text(Some(&previous))
        )));
    }
    set(
        next,
        if text(Some(&label)).is_empty() {
            Value::Null
        } else {
            label
        },
    )
}

/// `controlPlaneLabelError` (lib/site-fields.ts).
pub(crate) fn control_plane_label_error(
    value: &str,
    reserved: &Map<String, Value>,
) -> Option<String> {
    let v = js_trim(value);
    if v.is_empty() {
        return Some("a name is required.".into());
    }
    if v.encode_utf16().count() > 63 {
        return Some("63 characters at most.".into());
    }
    if !label_shape(v) {
        return Some(
            "lower-case letters, digits and inner hyphens — it is one part of a hostname.".into(),
        );
    }
    match reserved.get(v).and_then(Value::as_str) {
        Some(why) if !why.is_empty() => Some(format!("{v} {why} Pick another name.")),
        _ => None,
    }
}
fn label_shape(v: &str) -> bool {
    let b = v.as_bytes();
    let ok = |c: &u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    !b.is_empty() && ok(&b[0]) && ok(&b[b.len() - 1]) && b.iter().all(|c| ok(c) || *c == b'-')
}
/// JavaScript's `trim`: its whitespace, which keeps U+0085 and strips U+FEFF.
fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
}
/// `dailyResetError`.
fn daily_reset_error(value: &str) -> Option<&'static str> {
    let v = js_trim(value);
    let ok = v.is_empty()
        || v.split_once(':').is_some_and(|(h, m)| {
            let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
            digits(h)
                && h.len() <= 2
                && h.parse::<u32>().is_ok_and(|h| h <= 23)
                && (h.len() == 1 || h.as_bytes()[0] <= b'2')
                && m.len() == 2
                && digits(m)
                && m.as_bytes()[0] <= b'5'
        });
    (!ok).then_some("A time like 04:00.")
}
/// `oidcIssuerError`: blank is the box's own; otherwise an https URL.
fn oidc_issuer_error(value: &str) -> Option<&'static str> {
    let v = js_trim(value);
    if v.is_empty() {
        return None;
    }
    let Some((scheme, rest)) = v.split_once(':') else {
        return Some("That is not a URL.");
    };
    let valid_scheme = scheme
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic())
        && scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b));
    if !valid_scheme || rest.is_empty() {
        return Some("That is not a URL.");
    }
    if scheme.eq_ignore_ascii_case("https") {
        let host = rest.trim_start_matches('/');
        if !rest.starts_with("//") || host.is_empty() || host.starts_with(['/', '?', '#']) {
            return Some("That is not a URL.");
        }
        None
    } else {
        Some("An issuer has to be https.")
    }
}
/// `trustedAccountsError` (core/site/trusted-accounts.ts).
fn trusted_accounts_error(value: &Value, app_owner: Option<i64>) -> Option<String> {
    let Some(list) = value.as_array() else {
        return Some("the trusted accounts are a list".into());
    };
    let mut ids = BTreeSet::new();
    for a in list {
        if !a.is_object() {
            return Some("each trusted account is { login, id }".into());
        }
        let login = a["login"].as_str().unwrap_or("");
        let shaped = !login.is_empty()
            && login.len() <= 39
            && login.as_bytes()[0].is_ascii_alphanumeric()
            && login
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !a["login"].is_string() || !shaped {
            return Some("not a GitHub login".into());
        }
        let id = a["id"]
            .as_f64()
            .filter(|n| n.fract() == 0.0 && *n > 0.0 && *n <= 9_007_199_254_740_991.0);
        let Some(id) = id else {
            return Some("a GitHub account id is a positive whole number".into());
        };
        let id = id as i64;
        if app_owner == Some(id) {
            return Some(format!("{login} owns the App; it is trusted already"));
        }
        if !ids.insert(id) {
            return Some(format!("{login} is listed twice"));
        }
    }
    None
}

/// `refuseUnknown`: the edits whose valid values something besides the
/// decoder decides.
fn refuse_unknown(
    patch: &Map<String, Value>,
    committed: Option<&Value>,
    next: &Value,
    request_host: Option<&str>,
    checks: &dyn SaveChecks,
) -> Result<(), SaveError> {
    let moved = |f: &str| patch.contains_key(f) && !unchanged(committed, patch, f);
    if let Some(Value::String(reset)) = patch.get("network.dailyResetAt") {
        if let Some(p) = daily_reset_error(reset) {
            return Err(refuse(p));
        }
    }
    if let Some(Value::String(issuer)) = patch.get("oidc.issuer") {
        if let Some(p) = oidc_issuer_error(issuer) {
            return Err(refuse(p));
        }
    }
    if moved("identity.controlPlane") {
        let publishing = export_data("publishing.json").unwrap_or_else(|| json!({}));
        let reserved = publishing["reservedLabels"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        let taken: Vec<&str> = publishing["takenHostnames"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let label = &patch["identity.controlPlane"];
        let problem = match label.as_str() {
            Some(l) => control_plane_label_error(l, &reserved),
            None => Some("the name must be text".into()),
        };
        if let Some(p) = problem {
            return Err(refuse(p));
        }
        let domain = text(get_field(next, "identity.baseDomain"));
        if let Some(c) = committed {
            if text(get_field(c, "identity.baseDomain")) != domain {
                return Err(refuse("Change the domain and the control plane’s name in separate Applies: the old address is only kept answering under the domain it was on."));
            }
        }
        let host = format!("{}.{domain}", text(Some(label)));
        let own: Vec<String> = ["identity.controlPlane", "identity.controlPlanePrevious"]
            .iter()
            .filter_map(|f| {
                committed
                    .and_then(|c| get_field(c, f))
                    .and_then(Value::as_str)
            })
            .filter(|l| !l.is_empty())
            .map(|l| format!("{l}.{domain}"))
            .collect();
        if taken.contains(&host.as_str()) && !own.contains(&host) {
            return Err(refuse(format!("{host} is already published on this box.")));
        }
    }
    if moved("github.trustedAccounts") {
        let owner = get_field(next, "github.app.ownerId").and_then(Value::as_i64);
        if let Some(p) = trusted_accounts_error(&patch["github.trustedAccounts"], owner) {
            return Err(refuse(p));
        }
    }
    if moved("identity.controlPlanePrevious") {
        if !patch["identity.controlPlanePrevious"].is_null() {
            return Err(refuse(
                "the earlier address is kept by a rename, not set by hand",
            ));
        }
        let previous = committed.and_then(|c| get_field(c, "identity.controlPlanePrevious"));
        let Some(was) = committed.filter(|_| previous.is_some_and(|p| !p.is_null())) else {
            return Err(refuse("there is no earlier address to retire"));
        };
        let confirmed = format!(
            "{}.{}",
            text(get_field(was, "identity.controlPlane")),
            text(get_field(was, "identity.baseDomain"))
        );
        if request_host != Some(confirmed.as_str()) {
            return Err(refuse(format!("Confirm from https://{confirmed} itself — reaching this page there is what proves the new address works.")));
        }
    }
    if moved("developer.engineOverride") && !patch["developer.engineOverride"].is_boolean() {
        return Err(refuse("the engine override is on or off."));
    }
    if moved("commits.author") {
        let author = &patch["commits.author"];
        if !author.as_str().is_some_and(|a| COMMIT_AUTHORS.contains(&a)) {
            return Err(refuse(format!(
                "{} is not an identity this box can commit as",
                js_string(author)
            )));
        }
    }
    if moved("identity.timezone") {
        let tz = &patch["identity.timezone"];
        let known = tz
            .as_str()
            .is_some_and(|t| checks.timezones().iter().any(|z| z == t));
        if !known {
            return Err(refuse(format!(
                "{} is not a timezone this system's tzdata names",
                js_string(tz)
            )));
        }
    }
    let domain = patch.contains_key("identity.baseDomain");
    let zone = patch.contains_key("cloudflare.zoneId");
    if !domain && !zone {
        return Ok(());
    }
    if !domain || !zone {
        return Err(refuse(
            "the domain and its Cloudflare zone are saved together",
        ));
    }
    if unchanged(committed, patch, "identity.baseDomain")
        && unchanged(committed, patch, "cloudflare.zoneId")
    {
        return Ok(());
    }
    let zones = checks
        .zones()
        .map_err(|why| refuse(format!("{why}, so the zone cannot be confirmed")))?;
    let wanted = patch["cloudflare.zoneId"].as_str();
    let name = patch["identity.baseDomain"].as_str();
    if !zones
        .iter()
        .any(|(id, n)| Some(id.as_str()) == wanted && Some(n.as_str()) == name)
    {
        return Err(refuse(format!(
            "{} is not a zone the Cloudflare API token can see",
            js_string(&patch["identity.baseDomain"])
        )));
    }
    Ok(())
}

/// `String(v)` for a JSON value, as the app's sentences interpolate it.
fn js_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::Array(a) => a.iter().map(js_string).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed;
    impl SaveChecks for Fixed {
        fn timezones(&self) -> Vec<String> {
            vec!["UTC".into(), "America/Montevideo".into()]
        }
        fn zones(&self) -> Result<Vec<(String, String)>, String> {
            Ok(vec![("z1".into(), "example.org".into())])
        }
    }
    fn doc() -> Value {
        json!({
            "identity": {"baseDomain": "example.org", "controlPlane": "daedalus-app",
                          "controlPlanePrevious": null, "timezone": "UTC"},
            "cloudflare": {"zoneId": "z1"},
            "github": {"app": {"ownerId": 7}, "trustedAccounts": []}
        })
    }
    fn patch(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }
    fn why(r: Result<(), SaveError>) -> String {
        match r {
            Err(SaveError::Refused(m)) => m,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn the_rules_word_their_refusals_as_the_app() {
        let c = doc();
        let p = patch(json!({"network.dailyResetAt": "25:00"}));
        assert_eq!(
            why(refuse_unknown(&p, Some(&c), &c, None, &Fixed)),
            "A time like 04:00."
        );
        let p = patch(json!({"network.dailyResetAt": "4:05"}));
        assert!(refuse_unknown(&p, Some(&c), &c, None, &Fixed).is_ok());
        let p = patch(json!({"oidc.issuer": "http://id.example.org"}));
        assert_eq!(
            why(refuse_unknown(&p, Some(&c), &c, None, &Fixed)),
            "An issuer has to be https."
        );
        let p = patch(json!({"oidc.issuer": "nope"}));
        assert_eq!(
            why(refuse_unknown(&p, Some(&c), &c, None, &Fixed)),
            "That is not a URL."
        );
        let p = patch(json!({"commits.author": "root"}));
        assert_eq!(
            why(refuse_unknown(&p, Some(&c), &c, None, &Fixed)),
            "root is not an identity this box can commit as"
        );
        let p = patch(json!({"identity.timezone": "Mars/Olympus"}));
        assert_eq!(
            why(refuse_unknown(&p, Some(&c), &c, None, &Fixed)),
            "Mars/Olympus is not a timezone this system's tzdata names"
        );
        let p = patch(json!({"identity.timezone": "America/Montevideo"}));
        assert!(refuse_unknown(&p, Some(&c), &c, None, &Fixed).is_ok());
        let p = patch(json!({"identity.baseDomain": "example.net"}));
        assert_eq!(
            why(refuse_unknown(&p, Some(&c), &c, None, &Fixed)),
            "the domain and its Cloudflare zone are saved together"
        );
        let p = patch(json!({"identity.baseDomain": "example.net", "cloudflare.zoneId": "z1"}));
        assert_eq!(
            why(refuse_unknown(&p, Some(&c), &c, None, &Fixed)),
            "example.net is not a zone the Cloudflare API token can see"
        );
        let p = patch(json!({"developer.engineOverride": "yes"}));
        assert_eq!(
            why(refuse_unknown(&p, Some(&c), &c, None, &Fixed)),
            "the engine override is on or off."
        );
        let p = patch(json!({"github.trustedAccounts": [{"login": "o", "id": 7}]}));
        assert_eq!(
            why(refuse_unknown(&p, Some(&c), &c, None, &Fixed)),
            "o owns the App; it is trusted already"
        );
        // Null over a null in force is no change, as in the app; with nothing
        // committed there is nothing to retire.
        let p = patch(json!({"identity.controlPlanePrevious": null}));
        assert!(refuse_unknown(&p, Some(&c), &c, None, &Fixed).is_ok());
        let p = patch(json!({"identity.controlPlanePrevious": null}));
        assert_eq!(
            why(refuse_unknown(&p, None, &c, None, &Fixed)),
            "there is no earlier address to retire"
        );
    }

    #[test]
    fn a_rename_keeps_the_old_address_and_a_second_waits() {
        let c = doc();
        let mut next = c.clone();
        set_field(&mut next, "identity.controlPlane", json!("cp")).unwrap();
        keep_previous_address(
            Some(&c),
            &patch(json!({"identity.controlPlane": "cp"})),
            &mut next,
        )
        .unwrap();
        assert_eq!(next["identity"]["controlPlanePrevious"], "daedalus-app");
        let mut pending = c.clone();
        pending["identity"]["controlPlanePrevious"] = json!("old");
        let mut again = pending.clone();
        set_field(&mut again, "identity.controlPlane", json!("other")).unwrap();
        let r = keep_previous_address(
            Some(&pending),
            &patch(json!({"identity.controlPlane": "other"})),
            &mut again,
        );
        assert_eq!(
            why(r),
            "Confirm the move to daedalus-app first — old is still answering beside it."
        );
    }

    #[test]
    fn labels_follow_the_hostname_rule() {
        let reserved = patch(json!({"grafana": "is the monitoring page."}));
        assert_eq!(
            control_plane_label_error(" ", &reserved).unwrap(),
            "a name is required."
        );
        assert!(control_plane_label_error("Bad", &reserved).is_some());
        assert!(control_plane_label_error("-x", &reserved).is_some());
        assert_eq!(control_plane_label_error("ok-1", &reserved), None);
        assert_eq!(
            control_plane_label_error("grafana", &reserved).unwrap(),
            "grafana is the monitoring page. Pick another name."
        );
    }
}
