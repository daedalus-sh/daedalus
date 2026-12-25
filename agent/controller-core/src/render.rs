//! Deterministic v1 compatibility renderer. Each typed projection is an
//! allowlist, in the field order of the existing decoder and renderer.
//! No filesystem, wall clock, deployment decisions or vault access here.
//! Callers must authorize and validate edits separately. This module only
//! describes bytes to compare with a planned write.
pub mod nodes;
pub mod preview;
pub mod registry;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;
use std::{cmp::Ordering, collections::BTreeMap};

fn encode<T: Serialize>(value: &T) -> Option<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(value).ok()?;
    bytes.push(b'\n');
    Some(bytes)
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Site {
    #[serde(deserialize_with = "schema")]
    schema_version: u8,
    identity: Identity,
    network: Network,
    mail: Mail,
    cloudflare: Cloudflare,
    #[serde(skip_serializing_if = "Option::is_none")]
    auth: Option<Auth>,
    #[serde(default, skip_serializing_if = "Oidc::blank")]
    oidc: Oidc,
    #[serde(default, skip_serializing_if = "Developer::off")]
    developer: Developer,
    #[serde(default, skip_serializing_if = "Commits::default_author")]
    commits: Commits,
    #[serde(default, skip_serializing_if = "Modules::empty")]
    modules: Modules,
    #[serde(default, skip_serializing_if = "Github::empty")]
    github: Github,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Identity {
    hostname: String,
    base_domain: String,
    #[serde(flatten, skip_serializing_if = "Labels::empty")]
    labels: Labels,
    timezone: String,
    owner: String,
    operator: Operator,
}
#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Labels {
    control_plane: String,
    control_plane_previous: Option<String>,
}
impl Labels {
    fn empty(&self) -> bool {
        self.control_plane.is_empty() && self.control_plane_previous.is_none()
    }
}
#[derive(Deserialize, Serialize)]
struct Operator {
    user: String,
    group: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Network {
    lan_ip: String,
    interface: Option<String>,
    gateway: Option<String>,
    wan_host: String,
    ddns: Ddns,
    dhcp: Dhcp,
    dns_upstreams: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    daily_reset_at: String,
}
#[derive(Deserialize, Serialize)]
struct Ddns {
    host: String,
    interval: String,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Dhcp {
    active: bool,
    router: String,
    start: String,
    end: String,
    lease_time: String,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Mail {
    sender: String,
    alert_to: String,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Cloudflare {
    account_id: String,
    zone_id: String,
    tunnel_id: String,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Auth {
    #[serde(default)]
    local_login: bool,
}
#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Oidc {
    issuer: String,
    client_id: String,
    name: String,
}
impl Oidc {
    fn blank(&self) -> bool {
        self.issuer.is_empty() && self.client_id.is_empty() && self.name.is_empty()
    }
}
#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Developer {
    engine_override: bool,
}
impl Developer {
    fn off(&self) -> bool {
        !self.engine_override
    }
}
#[derive(PartialEq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Author {
    #[default]
    Box,
    Operator,
}
#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Commits {
    author: Author,
}
impl Commits {
    fn default_author(&self) -> bool {
        matches!(self.author, Author::Box)
    }
}

#[derive(Default, PartialEq, Deserialize, Serialize)]
struct Web {
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    public: Option<bool>,
}
#[derive(PartialEq, Deserialize, Serialize)]
struct Player {
    name: String,
    uuid: String,
    #[serde(default)]
    op: bool,
}

// JavaScript enumerates canonical array indices before other keys. The
// remaining sorted keys and hidden paths compare by UTF-16 code units.
fn key_order(a: &str, b: &str) -> Ordering {
    let index = |key: &str| {
        key.parse::<u32>()
            .ok()
            .filter(|n| *n != u32::MAX && n.to_string() == key)
            .unwrap_or(u32::MAX)
    };
    index(a)
        .cmp(&index(b))
        .then_with(|| a.encode_utf16().cmp(b.encode_utf16()))
}
fn ordered<S: Serializer, T: Serialize>(
    values: &BTreeMap<String, T>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut entries: Vec<_> = values.iter().collect();
    entries.sort_unstable_by(|a, b| key_order(a.0, b.0));
    serializer.collect_map(entries)
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Modules {
    #[serde(serialize_with = "ordered", skip_serializing_if = "BTreeMap::is_empty")]
    enabled: BTreeMap<String, bool>,
    #[serde(serialize_with = "ordered", skip_serializing_if = "BTreeMap::is_empty")]
    web: BTreeMap<String, Web>,
    #[serde(serialize_with = "ordered", skip_serializing_if = "BTreeMap::is_empty")]
    players: BTreeMap<String, Vec<Player>>,
    #[serde(serialize_with = "ordered", skip_serializing_if = "BTreeMap::is_empty")]
    hidden_projects: BTreeMap<String, Vec<String>>,
}

impl Modules {
    fn empty(&self) -> bool {
        self.enabled.is_empty()
            && self.web.is_empty()
            && self.players.is_empty()
            && self.hidden_projects.is_empty()
    }
    fn normalize(&mut self) -> Option<()> {
        self.web
            .retain(|_, w| w.label.is_some() || w.public.is_some());
        // An empty roster or list stays: it says "none" over the module's
        // settings in modules.json (platform/site.nix), where absence
        // would leave them in force.
        for roster in self.players.values_mut() {
            // Mojang's alphabet only. The existing lower-case locale sort
            // orders '_' before digits, then letters, with stable case ties.
            if roster.iter().any(|p| {
                !(1..=16).contains(&p.name.len())
                    || !p
                        .name
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_')
            }) {
                return None;
            }
            roster.sort_by_cached_key(|p| p.name.to_ascii_lowercase().replace('_', "!"));
        }
        for roots in self.hidden_projects.values_mut() {
            roots.sort_unstable_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            roots.dedup();
        }
        Some(())
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Github {
    app: Option<App>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    trusted_accounts: Vec<Account>,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct App {
    id: u64,
    slug: String,
    client_id: String,
    html_url: String,
    owner: String,
    owner_id: u64,
}
#[derive(PartialEq, Deserialize, Serialize)]
struct Account {
    login: String,
    id: u64,
}
impl Github {
    fn empty(&self) -> bool {
        self.app.is_none() && self.trusted_accounts.is_empty()
    }
    fn normalize(&mut self) -> Option<()> {
        const MAX_ID: u64 = 9_007_199_254_740_991;
        if self
            .app
            .as_ref()
            .is_some_and(|a| a.id > MAX_ID || a.owner_id > MAX_ID)
            || self.trusted_accounts.iter().any(|a| a.id > MAX_ID)
        {
            return None;
        }
        self.trusted_accounts.sort_by_key(|a| a.id);
        Some(())
    }
}

// The legacy decoder accepts the version as a string or number, then
// always renders the numeric form.
fn schema<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let v = Value::deserialize(d)?;
    if v.as_str() == Some("1") || v.as_f64() == Some(1.0) {
        Ok(1)
    } else {
        Err(serde::de::Error::custom("unsupported site schema"))
    }
}

// serde also permits positional arrays for structs. The site contract
// requires named fields, especially for flags such as auth.localLogin.
fn object_fields(input: &Value, paths: &[&str]) -> bool {
    input.is_object()
        && paths
            .iter()
            .all(|path| input.pointer(path).is_none_or(Value::is_object))
}
fn records(v: &Value) -> bool {
    v.as_array()
        .is_some_and(|rows| rows.iter().all(Value::is_object))
}
fn named_fields(input: &Value) -> bool {
    object_fields(
        input,
        &[
            "/identity",
            "/identity/operator",
            "/network",
            "/network/ddns",
            "/network/dhcp",
            "/mail",
            "/cloudflare",
            "/auth",
            "/oidc",
            "/developer",
            "/commits",
            "/modules",
            "/github",
        ],
    ) && input["modules"]["web"]
        .as_object()
        .is_none_or(|web| web.values().all(Value::is_object))
        && input["modules"]["players"]
            .as_object()
            .is_none_or(|games| games.values().all(records))
        && input["github"].get("trustedAccounts").is_none_or(records)
        && input
            .get("github")
            .is_none_or(|gh| gh.get("app").is_some_and(|v| v.is_null() || v.is_object()))
}

/// Whether a document decodes as a v1 site: the app reads a committed
/// site.json that does not as no committed document at all.
pub fn decodes(input: &Value) -> bool {
    decode_site(input).is_some()
}

fn decode_site(input: &Value) -> Option<Site> {
    if input["network"].get("interface").is_none()
        || input["network"].get("gateway").is_none()
        || !named_fields(input)
    {
        return None;
    }
    Site::deserialize(input).ok()
}

/// Render site.json after applying v1 defaults. The original decoder also
/// projects away every field absent from its shape, including extra fields
/// returned by the GitHub App conversion endpoint.
pub fn site(input: &Value) -> Option<Vec<u8>> {
    let mut doc = decode_site(input)?;
    doc.modules.normalize()?;
    doc.github.normalize()?;
    #[derive(Serialize)]
    struct File {
        _generated: &'static str,
        _why: &'static str,
        #[serde(flatten)]
        doc: Site,
    }
    encode(&File{_generated:"Managed by daedalus. Written from the box’s running configuration by Settings › Site. Hand edits are kept — daedalus only rewrites this file when you ask it to — but anything it does rewrite comes from the UI.",_why:"Configuration that is data, not code: what THIS box is, separated from the engine that builds it. Nix reads this directory as part of the flake, so a change here is a commit and a rebuild, and the repository stays the whole account of how the machine got the way it is.",doc})
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Stamp {
    written_at: String,
    written_by: Writer,
    engine: Engine,
    config: Config,
    nixos: Nixos,
}
#[derive(Deserialize, Serialize)]
struct Writer {
    actor: String,
    door: String,
}
#[derive(Deserialize, Serialize)]
struct Engine {
    version: Option<String>,
    head: Option<String>,
    dirty: Option<bool>,
    branch: Option<String>,
}
#[derive(Deserialize, Serialize)]
struct Config {
    revision: Option<String>,
}
#[derive(Deserialize, Serialize)]
struct Nixos {
    version: Option<String>,
}

/// Render daedalus.json from caller-supplied facts. No invented revision,
/// identity, dirty flag or wall-clock read.
pub fn stamp(input: &Value) -> Option<Vec<u8>> {
    if !object_fields(input, &["/writtenBy", "/config", "/engine", "/nixos"]) {
        return None;
    }
    let stamp = Stamp::deserialize(input).ok()?;
    if stamp.written_by.door != "apply" {
        return None;
    }
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct File {
        #[serde(rename = "_generated")]
        generated: &'static str,
        schema_version: u8,
        #[serde(flatten)]
        stamp: Stamp,
    }
    encode(&File{generated:"Written by daedalus on every write into this directory: it records which engine wrote these files, when, and on whose say-so. Nix does not read it — it is provenance for a person reading the repository’s history.",schema_version:1,stamp})
}

/// Match the currently generated site README until template ownership moves.
pub fn readme(input: &Value) -> Option<Vec<u8>> {
    if !object_fields(input, &["/identity", "/identity/operator"]) {
        return None;
    }
    let identity = Identity::deserialize(&input["identity"]).ok()?;
    let hostname = identity.hostname;
    let user = identity.operator.user;
    if hostname.chars().chain(user.chars()).any(char::is_control) {
        return None;
    }
    Some(format!(r#"# site/ — what {hostname} is, as data

The one directory in this configuration that
[daedalus](https://github.com/{repo}) writes. Nothing else
in the repository is touched by it — and everything generated in here is
written BY it, from the UI. A hand edit to a generated file lasts until the
next write and no longer.

| File | What it holds |
|---|---|
| `site.json` | The box's identity: domain, addresses, mail, the Cloudflare ids. |
| `apps.json` | The app registry — one entry per self-hosted app, exported from daedalus's database by an Apply. |
| `daedalus.json` | Provenance: which engine wrote this directory, when, and on whose say-so. |
| `README.md` | This file. |
| `vault/` | The box's own secrets, sops-encrypted: `cloudflare-api-token.sops` and `github-app.sops`. |
| `.sops.yaml` | Who can decrypt `vault/`. Hand-written, once; daedalus reads it to encrypt and never writes it. |

Every file here is written by an **Apply**, which then rebuilds: `apps.json`,
`site.json` when the document changed, a `vault/` entry when a secret was
replaced, and this README and `daedalus.json` every time.

**Do not hand-edit `apps.json`.** It is generated from daedalus's `apps`
table, and only an Apply ever writes it — which is what keeps it from holding
drift that was never applied. Until the Apply lands, daedalus reports the app
as drifted. Edit it in the UI instead.

`site.json` is edited in daedalus's Settings. Editing it by hand is allowed —
it is a plain JSON file and git is the audit trail — but daedalus will show
it as differing from what it would write, which is the honest reading until
the two agree again.

`daedalus.json` records which engine wrote this directory and when. **Nix
does not read it**: it is here so that a `git log` of this repository can say
which version of daedalus produced a commit. Anything it could not read is
`null` rather than guessed — a stamp that sometimes invents a revision is
worth less than no stamp at all.

Nothing readable is secret. `site.json`, `apps.json` and `daedalus.json`
are plain JSON; everything in `vault/` is sops ciphertext, safe to commit, and
readable only by the two recipients in `.sops.yaml` — the box and
{user}'s age key. daedalus is neither: it writes those files
without ever being able to read one back — the container carries an
encrypt-only `sops` and no age key — so replacing a credential means pasting
the new value, never editing the old one.
"#, repo = daedalus_names::REPO).into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn fixture() -> Value {
        json!({"schemaVersion":1,
        "identity":{"hostname":"box","baseDomain":"example.test","operator":{"group":"users","user":"operator"},"timezone":"UTC","owner":"org"},
        "network":{"wanHost":"example.test","lanIp":"192.0.2.1","gateway":null,"interface":null,
         "dhcp":{"active":false,"router":"","start":"","end":"","leaseTime":""},
         "dnsUpstreams":["192.0.2.2","192.0.2.1"],"ddns":{"host":"box.example.test","interval":"300s"}},
        "mail":{"sender":"a@example.test","alertTo":"b@example.test"},
        "cloudflare":{"accountId":"one","zoneId":"two","tunnelId":"three"}})
    }
    #[test]
    fn combined_preview_keeps_busy_first_and_never_echoes_invalid_inputs() {
        use preview::{apply, NodesFile, Snapshot};
        let mut draft = fixture();
        draft["mail"]["sender"] = json!("c@example.test");
        let before = fixture();
        let empty = json!([]);
        let moved = Default::default();
        let snapshot = || Snapshot {
            committed: Some(&before),
            desired: &draft,
            records: &empty,
            manifest: &empty,
            secrets_moved: &moved,
            machines: &empty,
            nodes_file: NodesFile::Read(b"private-machine"),
            built: preview::Built {
                sha: None,
                nodes: &empty,
                bindings: None,
            },
            running: Some("building"),
            modules: None,
            network: preview::Network::Unchanged,
            module_keys: preview::ModuleKeys::Moved(&[]),
            network_file: None,
        };
        let result = apply(snapshot()).unwrap();
        assert_eq!(result.site, ["mail.sender"]);
        assert_eq!(result.changed.len(), 2);
        assert_eq!(result.changed[0].name, "site");
        let sender = &result.changed[0].moves[0];
        assert_eq!(
            (&*sender.from, &*sender.to),
            ("a@example.test", "c@example.test")
        );
        assert_eq!(result.changed[1].name, "nodes");
        assert!(
            result.changed[1].fields[0].starts_with("nodes.json does not hold the machines yet")
        );
        assert_eq!(
            result.blocked.as_deref(),
            Some("an apply is already running (building)")
        );
        for phase in [None, Some("private-status")] {
            let result = apply(Snapshot {
                running: phase,
                ..snapshot()
            })
            .unwrap();
            assert!(result.blocked.is_some());
            assert!(!serde_json::to_string(&result).unwrap().contains("private-"));
        }
        assert!(apply(Snapshot {
            desired: &Value::Null,
            ..snapshot()
        })
        .is_none());
        assert!(apply(Snapshot {
            records: &json!([{}]),
            ..snapshot()
        })
        .is_none());
        assert!(apply(Snapshot {
            manifest: &json!([{"name":"a"},{"name":"a"}]),
            ..snapshot()
        })
        .is_none());
        assert!(apply(Snapshot {
            machines: &json!([{}]),
            nodes_file: NodesFile::Unreadable,
            ..snapshot()
        })
        .is_none());
    }

    #[test]
    fn preview_compares_decoded_values_before_output_normalization() {
        let mut before = fixture();
        before["modules"] = json!({"hiddenProjects":{"demo":["a","b"]}});
        let mut after = before.clone();
        after["identity"]["hostname"] = json!("ignored");
        after["identity"]["controlPlane"] = json!("");
        after["commits"] = json!({"author":"box"});
        after["developer"] = json!({"engineOverride":false});
        assert_eq!(
            preview::changes(&before, &after).unwrap(),
            Vec::<&str>::new()
        );
        // The file is written sorted, so an order is no change.
        after["modules"]["hiddenProjects"]["demo"] = json!(["b", "a"]);
        assert_eq!(
            preview::changes(&before, &after).unwrap(),
            Vec::<&str>::new()
        );
        // Nor is a player who took another name.
        before["modules"]["players"] = json!({"game": [{"name": "New", "uuid": "u", "op": true}]});
        after["modules"]["players"] = json!({"game": [{"name": "Old", "uuid": "u", "op": true}]});
        assert_eq!(
            preview::changes(&before, &after).unwrap(),
            Vec::<&str>::new()
        );
        after["modules"]["hiddenProjects"]["demo"] = json!(["b", "c"]);
        after["network"]["dailyResetAt"] = json!("04:01");
        after["identity"]["timezone"] = json!("Europe/London");
        assert_eq!(
            preview::changes(&before, &after).unwrap(),
            [
                "identity.timezone",
                "network.dailyResetAt",
                "modules.hiddenProjects"
            ]
        );
        after["network"]["dhcp"]["active"] = json!("false");
        assert!(preview::changes(&before, &after).is_none());
    }

    #[test]
    fn typed_order_defaults_and_round_trip() {
        let mut doc = fixture();
        let bytes = site(&doc).unwrap();
        let rendered = std::str::from_utf8(&bytes).unwrap();
        assert!(rendered.starts_with("{\n  \"_generated\": "));
        assert!(rendered.ends_with("  }\n}\n"));
        assert!(
            rendered.contains("\"identity\": {\n    \"hostname\": \"box\",\n    \"baseDomain\"")
        );
        let back: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(site(&back), Some(bytes.clone()));
        doc["identity"]["controlPlane"] = json!("");
        doc["identity"]["controlPlanePrevious"] = Value::Null;
        doc["network"]["dailyResetAt"] = json!("");
        doc["developer"] = json!({"engineOverride":false});
        doc["commits"] = json!({"author":"box"});
        doc["oidc"] = json!({});
        doc["github"] = json!({"app":null});
        doc["modules"] = json!({"web":{"a":{"public":null}},"players":{},"hiddenProjects":{}});
        assert_eq!(site(&doc), Some(bytes.clone()));
        // An empty list is a value: it stays.
        doc["modules"] = json!({"players":{"a":[]},"hiddenProjects":{"a":[]}});
        let empty: Value = serde_json::from_slice(&site(&doc).unwrap()).unwrap();
        assert_eq!(
            empty["modules"],
            json!({"players":{"a":[]},"hiddenProjects":{"a":[]}})
        );
        doc["modules"] = json!({});
        assert_eq!(site(&doc), Some(bytes));
        doc["identity"]["controlPlane"] = json!("ctl");
        doc["auth"] = json!({"localLogin":false});
        let changed = site(&doc).unwrap();
        let back: Value = serde_json::from_slice(&changed).unwrap();
        assert_eq!(
            back["identity"].get("controlPlanePrevious"),
            Some(&Value::Null)
        );
        assert_eq!(back["auth"]["localLogin"], false);
        assert_eq!(site(&back), Some(changed));
    }
    #[test]
    fn canonical_maps_and_projection_allowlists() {
        let mut doc = fixture();
        doc["modules"] = json!({
            "enabled":{"2":true,"10":false,"01":true,"z":false},
            "web":{"b":{"label":null,"public":false}},
            "players":{"a":[{"name":"Z","uuid":"z"},{"name":"_","uuid":"b","op":true},{"name":"0","uuid":"c"}]},
            "hiddenProjects":{"e":["\u{e000}","😀","/a","/a"]}
        });
        doc["github"] = json!({"app":{"id":2,"owner":"o","slug":"s","htmlUrl":"url","clientId":"id","ownerId":10,"ignored":"discard-me"},"trustedAccounts":[{"login":"z","id":10},{"login":"a","id":2}]});
        let bytes = site(&doc).unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(!text.contains("discard-me"));
        assert!(text.contains("\"2\": true,\n      \"10\": false,\n      \"01\": true"));
        let back: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            back["modules"]["hiddenProjects"]["e"],
            json!(["/a", "😀", "\u{e000}"])
        );
        assert_eq!(back["modules"]["web"]["b"], json!({"public":false}));
        assert_eq!(back["modules"]["players"]["a"][0]["name"], "_");
        assert_eq!(back["github"]["trustedAccounts"][0]["id"], 2);
        assert_eq!(site(&back), Some(bytes));
        doc["github"]["app"]["id"] = json!(9_007_199_254_740_992_u64);
        assert!(site(&doc).is_none());
        assert!(site(&json!({"schemaVersion":2})).is_none());
    }

    #[test]
    fn require_named_fields_and_normalize_legacy_version() {
        let mut doc = fixture();
        let expected = site(&doc).unwrap();
        doc["schemaVersion"] = json!("1");
        assert_eq!(site(&doc), Some(expected));
        doc["auth"] = json!([true]);
        assert!(site(&doc).is_none());
        doc["auth"] = json!({});
        doc["modules"] = json!({"web":{"app":[null,true]}});
        assert!(site(&doc).is_none());
        doc["modules"] = json!({});
        doc["schemaVersion"] = json!(2);
        assert!(site(&doc).is_none());
    }

    #[test]
    fn provenance_excludes_extra_fields_and_preserves_unknowns() {
        let mut facts = json!({"writtenBy":{"actor":"op\n\"name\"","door":"apply","other":"discard-me"},
            "writtenAt":"2026-09-01T00:00:00Z","engine":{"version":null,"head":null,"dirty":null,"branch":null},
            "config":{"revision":null},"nixos":{"version":null}});
        let bytes = stamp(&facts).unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(!text.contains("discard-me"));
        assert!(text.contains(r#""actor": "op\n\"name\"""#));
        assert!(text.contains("\"head\": null,\n    \"dirty\": null"));
        facts["writtenBy"]["door"] = json!("other");
        assert!(stamp(&facts).is_none());
        let file = readme(&fixture()).unwrap();
        assert!(file.starts_with("# site/ — what box is, as data\n".as_bytes()));
        assert!(file.ends_with(b"never editing the old one.\n"));
    }
}
