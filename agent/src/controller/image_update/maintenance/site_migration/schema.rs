//! Structural checks available before evaluating the candidate flake.
//! Delegate the existing documents to the same readers as Apply.
use super::*;
use daedalus_controller_core::render;
use daedalus_deploy::desired::{self, PublicClientSettings};
use daedalus_updates::policy;

type Object = Map<String, Value>;

pub(super) fn field(name: &str) -> &str {
    if name.len() <= 128
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        name
    } else {
        "<invalid>"
    }
}

fn id(name: &str) -> bool {
    name.as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

fn present(v: &Value) -> bool {
    v.as_str().is_some_and(|s| !s.trim().is_empty())
}

fn object<'a>(v: &'a Value, path: &str) -> Result<&'a Object> {
    v.as_object()
        .with_context(|| format!("{path}: expected an object"))
}

fn fields(v: &Value, path: &str, allowed: &str) -> Result<()> {
    for key in object(v, path)?.keys() {
        ensure!(
            allowed.split_ascii_whitespace().any(|k| k == key),
            "{path}.{}: unknown field",
            field(key)
        );
    }
    Ok(())
}

pub(super) struct Catalog {
    known: BTreeSet<String>,
    pub(super) inactive: BTreeSet<String>,
}

impl Catalog {
    pub(super) fn load(engine: &Path, stage: &Path) -> Result<Self> {
        let mut known = BTreeSet::new();
        if engine.join("nix").try_exists()? {
            directory(&engine.join("nix"))?;
        }
        for root in [
            engine.join("nix/modules"),
            engine.join("nix/stacks"),
            stage.join("modules"),
        ] {
            match root.symlink_metadata() {
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                meta => ensure!(meta?.is_dir(), "invalid module root"),
            }
            for entry in fs::read_dir(root)? {
                let entry = entry?;
                let kind = entry.file_type()?;
                ensure!(!kind.is_symlink(), "module directory cannot be a symlink");
                if !kind.is_dir() {
                    continue;
                }
                let Some(bytes) = read(&entry.path().join("module.json"))? else {
                    continue;
                };
                let manifest = unique::parse(&bytes).context("module.json")?;
                let name = manifest["id"].as_str().context("module.json missing id")?;
                ensure!(
                    id(name) && entry.file_name() == name,
                    "module.json id must match its directory"
                );
                ensure!(
                    known.insert(name.to_owned()),
                    "duplicate module ID {}",
                    field(name)
                );
            }
        }
        Ok(Self {
            known,
            inactive: BTreeSet::new(),
        })
    }

    fn check(&mut self, name: &str, on: &Value, path: &str) -> Result<()> {
        ensure!(
            id(name) && on.is_boolean(),
            "{path}.{}: invalid module id or switch",
            field(name)
        );
        if !self.known.contains(name) {
            ensure!(
                on == false,
                "{path}.{}: unknown enabled module",
                field(name)
            );
            self.inactive.insert(name.into());
        }
        Ok(())
    }
}

pub(super) fn legacy(
    file: SiteFile,
    doc: &Value,
    bytes: &[u8],
    catalog: &mut Catalog,
) -> Result<()> {
    for name in ["_why", "_generated"] {
        ensure!(doc.get(name).is_none_or(Value::is_string), "invalid {name}");
    }
    match file {
        SiteFile::Site => {
            fields(doc,"root","schemaVersion _generated _why identity network mail cloudflare auth oidc developer commits modules github")?;
            for (key, allowed) in [
                (
                    "identity",
                    "hostname baseDomain controlPlane controlPlanePrevious timezone owner operator",
                ),
                (
                    "network",
                    "lanIp interface gateway wanHost ddns dhcp dnsUpstreams dailyResetAt",
                ),
                ("mail", "sender alertTo"),
                ("cloudflare", "accountId zoneId tunnelId"),
                ("auth", "localLogin"),
                ("oidc", "issuer clientId name"),
                ("developer", "engineOverride"),
                ("commits", "author"),
                ("modules", "enabled web players hiddenProjects"),
                ("github", "app trustedAccounts"),
            ] {
                if let Some(v) = doc.get(key) {
                    fields(v, key, allowed)?;
                }
            }
            fields(
                &doc["identity"]["operator"],
                "identity.operator",
                "user group",
            )?;
            fields(
                &doc["network"]["dhcp"],
                "network.dhcp",
                "active router start end leaseTime",
            )?;
            fields(&doc["network"]["ddns"], "network.ddns", "host interval")?;
            if !doc["github"]["app"].is_null() {
                fields(
                    &doc["github"]["app"],
                    "github.app",
                    "id slug clientId htmlUrl owner ownerId",
                )?;
            }
            if let Some(accounts) = doc["github"]["trustedAccounts"].as_array() {
                for row in accounts {
                    fields(row, "github.trustedAccounts", "id login")?;
                }
            }
            if let Some(switches) = doc["modules"]["enabled"].as_object() {
                for (name, on) in switches {
                    catalog.check(name, on, "modules.enabled")?;
                }
            }
            if let Some(web) = doc["modules"]["web"].as_object() {
                for row in web.values() {
                    fields(row, "modules.web", "label public")?;
                }
            }
            if let Some(games) = doc["modules"]["players"].as_object() {
                for rows in games.values() {
                    for row in rows.as_array().context("expected player list")? {
                        fields(row, "modules.players", "name uuid op")?;
                    }
                }
            }
            ensure!(render::site(doc).is_some(), "invalid legacy site");
        }
        SiteFile::Nodes => ensure!(
            render::nodes::preview(&serde_json::json!([]), Some(bytes)).is_some(),
            "invalid legacy nodes"
        ),
        SiteFile::Apps => {
            fields(doc, "root", "schemaVersion _why _generated apps")?;
            for (name, row) in object(&doc["apps"], "apps")? {
                legacy_app(name, row)?;
            }
            ensure!(
                daedalus_deploy::apps::parse_committed(std::str::from_utf8(bytes)?).is_some(),
                "invalid legacy apps"
            );
        }
        _ => anyhow::bail!("unlisted legacy file"),
    }
    Ok(())
}

/// A legacy registry has no build settings or slot references. Decode its
/// projection using Deploy's manifest defaults, with no last-key-wins or
/// silent removal of unexpected fields.
fn legacy_app(name: &str, row: &Value) -> Result<()> {
    ensure!(daedalus_deploy::builds::is_app_name(name), "invalid app ID");
    fields(
        row,
        "apps",
        concat!(
            "auth awaitingImage deploy egress env hostname image litellm mail notes ",
            "objectStorage postgres presentation prometheus resources stage tasks"
        ),
    )?;
    for (key, allowed) in [
        ("deploy", "enable"),
        ("egress", "container hostPort"),
        ("auth", "mode healthPath isolated allowedGroups bypassRule"),
        ("presentation", "description"),
        ("resources", "cpus memoryMb pids"),
    ] {
        if !row[key].is_null() {
            fields(&row[key], key, allowed)?;
        }
    }
    for (key, allowed) in [
        ("env", "key value note"),
        ("tasks", "id schedule command timeoutSec"),
    ] {
        if let Some(rows) = row[key].as_array() {
            for entry in rows {
                fields(entry, key, allowed)?;
            }
        }
    }
    let mut projected = row.clone();
    projected["name"] = name.into();
    projected["managedInNix"] = false.into();
    serde_json::from_value::<daedalus_deploy::apps::ManifestEntry>(projected)
        .map_err(|_| anyhow::anyhow!("invalid legacy apps.{}", field(name)))?;
    Ok(())
}

fn app_policy() -> Result<PublicClientSettings> {
    let Some(bytes) = read(Path::new("/run/daedalus-export/apps.json"))? else {
        return Ok(PublicClientSettings::default());
    };
    let export = unique::parse(&bytes).context("apps policy export")?;
    ensure!(
        export["schemaVersion"] == 1,
        "unsupported apps policy export"
    );
    Ok(PublicClientSettings::from_export(&export["data"]))
}

pub(super) fn managed(
    file: SiteFile,
    body: &Object,
    bytes: &[u8],
    version: u32,
    catalog: &mut Catalog,
) -> Result<()> {
    match file {
        SiteFile::Site => {
            fields(
                &body["identity"],
                "identity",
                "id hostname baseDomain controlPlane controlPlanePrevious timezone owner operator",
            )?;
            ensure!(present(&body["identity"]["id"]), "missing identity.id");
        }
        SiteFile::Infrastructure => {
            for role in object(&body["roles"], "roles")?.values() {
                ensure!(role.is_null() || present(role), "invalid provider");
            }
            for row in object(&body["accounts"], "accounts")?.values() {
                fields(row, "accounts", "provider vault")?;
                ensure!(
                    present(&row["provider"]) && present(&row["vault"]),
                    "invalid provider or vault reference"
                );
            }
        }
        SiteFile::Modules => {
            for (name, row) in object(&body["modules"], "modules")? {
                let path = format!("modules.{}", field(name));
                fields(row, &path, "enabled parts settings")?;
                catalog.check(name, &row["enabled"], "modules")?;
                if let Some(parts) = row.get("parts") {
                    ensure!(
                        object(parts, "parts")?.values().all(Value::is_boolean),
                        "{path}.parts: expected boolean switches"
                    );
                }
                if let Some(settings) = row.get("settings") {
                    object(settings, "settings")?;
                }
            }
        }
        SiteFile::Nodes => {
            let nodes = object(&body["nodes"], "nodes")?;
            for (name, row) in nodes {
                fields(row, "nodes", "name os policy offers")?;
                ensure!(
                    policy::target_name(name)
                        && present(&row["name"])
                        && present(&row["os"])
                        && row.get("policy").is_none_or(Value::is_object)
                        && row.get("offers").is_none_or(Value::is_object),
                    "invalid node"
                );
            }
            for (alias, row) in object(&body["bindings"], "bindings")? {
                fields(row, "bindings", "machine kind model revision")?;
                ensure!(
                    policy::target_name(alias)
                        && row["machine"]
                            .as_str()
                            .is_some_and(|m| nodes.contains_key(m))
                        && present(&row["kind"])
                        && present(&row["model"])
                        && row["revision"].as_u64().is_some_and(|r| r > 0),
                    "invalid binding or missing machine"
                );
            }
        }
        SiteFile::Apps => {
            let policy = app_policy()?;
            if version == 1 {
                desired::import_with_policy(bytes, &policy)
                    .map_err(|_| anyhow::anyhow!("invalid registry or changed public settings"))?;
            } else {
                ensure!(body["schemaVersion"] == 2, "unsupported registry version");
                let apps = object(&body["apps"], "apps")?.clone().into_iter().collect();
                let base = render::registry::managed_document(apps).context("invalid registry")?;
                desired::import_with_policy(&base, &policy)
                    .map_err(|_| anyhow::anyhow!("invalid registry or changed public settings"))?;
            }
        }
        SiteFile::Storage => storage(body)?,
        SiteFile::Network => network(body)?,
        SiteFile::Images => {
            for (name, row) in object(&body["images"], "images")? {
                fields(row, "images", "repository tag digest")?;
                ensure!(
                    name.as_bytes()
                        .first()
                        .is_some_and(u8::is_ascii_alphanumeric)
                        && field(name) == name
                        && row["repository"].as_str().is_some_and(|s| !s.is_empty()
                            && s.bytes().all(|b| b.is_ascii_lowercase()
                                || b.is_ascii_digit()
                                || b"._/-:".contains(&b)))
                        && row["tag"].as_str().is_some_and(policy::well_formed_tag)
                        && row["digest"]
                            .as_str()
                            .is_some_and(policy::well_formed_digest),
                    "invalid images.{}",
                    field(name)
                );
            }
        }
        SiteFile::Dispatch => {
            for (name, row) in object(&body["operations"], "operations")? {
                ensure!(
                    name.split('.').all(|p| p
                        .as_bytes()
                        .first()
                        .is_some_and(u8::is_ascii_lowercase)
                        && p.bytes().all(|b| b.is_ascii_lowercase()
                            || b.is_ascii_digit()
                            || b"_-".contains(&b)))
                        && matches!(row.as_str(), Some("node" | "both" | "rust")),
                    "invalid operations.{}",
                    field(name)
                );
            }
        }
    }
    Ok(())
}

fn storage(body: &Object) -> Result<()> {
    let absolute = |v: &Value| v.as_str().is_some_and(|s| s.starts_with('/'));
    ensure!(
        body["arcMaxBytes"].as_u64().is_some_and(|v| v > 0),
        "invalid arcMaxBytes"
    );
    ensure!(
        object(&body["roots"], "roots")?.values().all(absolute),
        "invalid storage root"
    );
    let datasets = object(&body["datasets"], "datasets")?;
    for row in datasets.values() {
        fields(row, "datasets", "properties mount mountOptions")?;
        ensure!(
            row.get("mount").is_none_or(absolute)
                && row
                    .get("mountOptions")
                    .is_none_or(|v| v.as_array().is_some_and(|a| a.iter().all(Value::is_string))),
            "invalid mount options"
        );
        if let Some(props) = row.get("properties") {
            ensure!(
                object(props, "properties")?.values().all(present),
                "invalid dataset properties"
            );
        }
    }
    for (source, row) in object(&body["replications"], "replications")? {
        fields(row, "replications", "slug target")?;
        ensure!(
            datasets.contains_key(source)
                && row["target"]
                    .as_str()
                    .is_some_and(|t| t != source && datasets.contains_key(t))
                && present(&row["slug"]),
            "invalid replication"
        );
    }
    Ok(())
}

fn network(body: &Object) -> Result<()> {
    let exits = object(&body["exits"], "exits")?;
    let mut vaults = BTreeSet::new();
    for row in exits.values() {
        fields(row, "exits", "vault keyExpiry reminderDates")?;
        ensure!(
            present(&row["vault"])
                && vaults.insert(row["vault"].as_str())
                && present(&row["keyExpiry"])
                && row["reminderDates"]
                    .as_array()
                    .is_some_and(|a| !a.is_empty() && a.iter().all(present)),
            "invalid exit"
        );
    }
    fields(&body["overrides"], "overrides", "http proxies apps runs")?;
    for (section, rows) in object(&body["overrides"], "overrides")? {
        for row in object(rows, "override entries")?.values() {
            match section.as_str() {
                "http" => {
                    fields(row, "overrides.http", "reach signIn")?;
                    ensure!(
                        (row.get("reach").is_some() || row.get("signIn").is_some())
                            && row
                                .get("reach")
                                .is_none_or(|v| matches!(v.as_str(), Some("home" | "public")))
                            && row
                                .get("signIn")
                                .is_none_or(|v| matches!(v.as_str(), Some("own" | "none" | "box"))),
                        "invalid http override"
                    );
                }
                "proxies" => ensure!(present(row), "invalid proxy"),
                _ => {
                    fields(row, "overrides", "exit")?;
                    ensure!(
                        row["exit"].as_str().is_some_and(|e| exits.contains_key(e)),
                        "unknown exit"
                    );
                }
            }
        }
    }
    for row in object(&body["allocations"], "allocations")?.values() {
        if let Some(port) = row.get("port") {
            fields(
                row,
                "allocations",
                "node namespace retired port protocol address",
            )?;
            ensure!(
                port.as_u64().is_some_and(|p| (1..=65535).contains(&p))
                    && row
                        .get("protocol")
                        .is_none_or(|v| matches!(v.as_str(), Some("tcp" | "udp"))),
                "invalid port"
            );
        } else if row.get("subnet").is_some() {
            fields(row, "allocations", "node namespace retired subnet")?;
            ensure!(present(&row["subnet"]), "invalid subnet");
        } else {
            fields(row, "allocations", "node namespace retired address bridge")?;
            ensure!(
                present(&row["address"]) && present(&row["bridge"]),
                "invalid peer"
            );
        }
        ensure!(
            row.get("retired").is_none_or(Value::is_boolean)
                && row.get("node").is_none_or(present)
                && row.get("namespace").is_none_or(present),
            "invalid allocation scope"
        );
    }
    Ok(())
}
