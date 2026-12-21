//! `settings.box_settings` (`fetchBoxSettings` → core/settings `readBoxSettings`):
//! what this box IS, for Settings. The app assembled it from three places,
//! and so does this: the export domains (`site.json`, `network.json`,
//! `publishing.json`), the host snapshots (the repository facts, the Apply's
//! status) and the facts nix binds on the process. Nothing here is editable
//! and nothing is guessed: what the box has not stated is absent.
//!
//! The facts the app read from its own container now reach the controller as
//! `DAEDALUS_SETTINGS_*` (controller.nix), each the value nix gave the app;
//! the two token switches are whether the token's vault file is there (the
//! file is the token: the app's copy was rendered from it), and the sign-in
//! secret's source is whether the app's vault file names
//! `AUTH_OIDC_CLIENT_SECRET` (a sops dotenv file keeps its key names in the
//! clear) or the box's own client has one (`DAEDALUS_SETTINGS_OIDC_BOX_SECRET`).
//! No secret is read or crosses.
//!
//! Two values are this process's, not the app's: `developer.node` names the
//! controller's own build, and `exportDir` and `verbsDir` are the
//! directories it reads.
use super::super::files::{self, Shape, F};
use super::{no_repo, repo_facts};
use daedalus_deploy::ojson::OJson as J;
use std::path::{Path, PathBuf};

const UNSET: &str = "";

fn env(name: &str) -> Option<String> {
    std::env::var(format!("DAEDALUS_SETTINGS_{name}")).ok()
}
/// `given`: trimmed, and absent when blank.
fn given(name: &str) -> Option<String> {
    env(name)
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}
fn text(v: Option<String>) -> J {
    J::str(v.unwrap_or_else(|| UNSET.to_owned()))
}
fn nullable(v: Option<String>) -> J {
    v.map_or(J::Null, J::str)
}

/// `SourceMeta`: where a snapshot was read from, and how it went.
pub(in crate::service::web::deploy) struct Meta {
    available: bool,
    stale: bool,
    generated_at: Option<String>,
    error: Option<String>,
}
impl Meta {
    /// `fresh`: read, and not older than the reader allows (core/site/index.ts).
    pub(in crate::service::web::deploy) fn fresh(&self) -> bool {
        self.available && !self.stale
    }
    fn j(&self) -> J {
        J::obj(vec![
            ("available", J::Bool(self.available)),
            ("stale", J::Bool(self.stale)),
            ("generatedAt", nullable(self.generated_at.clone())),
            ("error", nullable(self.error.clone())),
        ])
    }
    fn missing(error: Option<&str>, generated_at: Option<String>) -> Self {
        Self {
            available: false,
            stale: false,
            generated_at,
            error: error.map(str::to_owned),
        }
    }
}

/// `readSnapshot`: the payload decoded by `decode`, or None (the fallback),
/// with the snapshot's meta. A decode failure's words are this decoder's,
/// not the app's (`DecodeError`'s path): they only appear on a broken export.
pub(in crate::service::web::deploy) fn snapshot(
    path: Option<&Path>,
    accept: &[f64],
    max_age_ms: Option<i64>,
    decode: impl Fn(&J) -> Option<J>,
) -> (Option<J>, Meta) {
    let Some(path) = path else {
        return (None, Meta::missing(None, None));
    };
    let (Some(raw), Ok(stat)) = (files::text(path), std::fs::metadata(path)) else {
        return (None, Meta::missing(None, None));
    };
    // In the file's own key order, as `JSON.parse` keeps it: a record the
    // decoder copies through (`appSecrets`, `localPins`) answers in it.
    let Ok(document) = serde_json::from_str::<J>(&raw) else {
        return (None, Meta::missing(Some("unparseable JSON"), None));
    };
    let mut generated_at = None;
    let payload = match document.get("daedalusExport") {
        None => Some(&document),
        Some(_) => {
            let number = |k: &str| match document.get(k) {
                Some(J::Number(n)) => n.as_f64(),
                _ => None,
            };
            let generated = match document.get("generatedAt") {
                None => Some(String::new()),
                Some(J::String(s)) => Some(s.clone()),
                Some(_) => None,
            };
            let (Some(_), Some(version), Some(generated)) =
                (number("daedalusExport"), number("schemaVersion"), generated)
            else {
                return (None, Meta::missing(Some("malformed envelope"), None));
            };
            let generated = Some(generated).filter(|g| !g.is_empty());
            if !accept.contains(&version) {
                let list: Vec<String> = accept.iter().map(|v| v.to_string()).collect();
                let msg = format!("schemaVersion {version} not in [{}]", list.join(", "));
                return (None, Meta::missing(Some(&msg), generated));
            }
            generated_at = generated;
            document.get("data")
        }
    };
    let Some(data) = payload.and_then(&decode) else {
        return (
            None,
            Meta::missing(Some("the export does not decode"), generated_at),
        );
    };
    let mtime = stat
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let born = match &generated_at {
        Some(g) => daedalus_deploy::deployments::parse_time(g),
        None => Some(mtime),
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let age = born.map(|b| (now - b).max(0));
    let meta = Meta {
        available: true,
        stale: max_age_ms.zip(age).is_some_and(|(max, age)| age > max),
        generated_at: Some(generated_at.unwrap_or_else(|| daedalus_deploy::builds::iso(mtime))),
        error: None,
    };
    (Some(data), meta)
}

/// `siteIdentity`'s decoder, the fields Settings shows, in the app's order.
pub(in crate::service::web::deploy) fn site(v: &J) -> Option<J> {
    crate::service::web::feeds::decode_site(Some(&v.value()))?;
    const NIXOS: Shape = &[
        ("version", F::S),
        ("release", F::S),
        ("codeName", F::S),
        ("revision", F::NS),
        ("kernel", F::S),
        ("stateVersion", F::S),
    ];
    const NETWORK: Shape = &[("interface", F::Ons), ("gateway", F::Ons)];
    const OPERATOR: Shape = &[("user", F::OS("")), ("group", F::OS("")), ("uid", F::Onn)];
    const PLANE: Shape = &[
        ("label", F::NS),
        ("previousLabel", F::NS),
        ("hostname", F::NS),
        ("aliases", F::Oas),
    ];
    const WHO: Shape = &[("name", F::S), ("email", F::S)];
    const GIT: Shape = &[("box", F::O(WHO)), ("operator", F::O(WHO))];
    let s = |k: &str| files::field(F::OS(""), v.get(k));
    Some(J::obj(vec![
        ("hostname", s("hostname")?),
        ("baseDomain", s("baseDomain")?),
        ("wanHost", s("wanHost")?),
        ("lanIp", s("lanIp")?),
        ("stateRoot", s("stateRoot")?),
        ("timezone", s("timezone")?),
        ("nixos", files::obj(v.get("nixos")?, NIXOS)?),
        (
            "network",
            files::field(
                F::OO(NETWORK, r#"{"interface":null,"gateway":null}"#),
                v.get("network"),
            )?,
        ),
        ("owner", s("owner")?),
        (
            "operator",
            files::field(
                F::OO(OPERATOR, r#"{"user":"","group":"","uid":null}"#),
                v.get("operator"),
            )?,
        ),
        ("registryUrl", s("registryUrl")?),
        ("grafanaUrl", s("grafanaUrl")?),
        ("mail", mail(v.get("mail"))?),
        ("controlPlane", files::obj(v.get("controlPlane")?, PLANE)?),
        ("git", files::obj(v.get("git")?, GIT)?),
    ]))
}

/// `MailIdentity`, with `NO_MAIL` for none.
fn mail(v: Option<&J>) -> Option<J> {
    let blank = J::Object(Vec::new());
    let m = v.unwrap_or(&blank);
    let J::Object(_) = m else { return None };
    let nb = |k: &str, on: &J| match on.get(k) {
        None | Some(J::Null) => Some(J::Null),
        Some(b @ J::Bool(_)) => Some(b.clone()),
        Some(_) => None,
    };
    let notifiers = match m.get("notifiers") {
        None => J::obj(vec![("smartd", J::Null), ("zed", J::Null)]),
        Some(n @ J::Object(_)) => {
            J::obj(vec![("smartd", nb("smartd", n)?), ("zed", nb("zed", n)?)])
        }
        Some(_) => return None,
    };
    Some(J::obj(vec![
        ("sender", files::field(F::OS(""), m.get("sender"))?),
        ("alertTo", files::field(F::OS(""), m.get("alertTo"))?),
        ("smtpHost", files::field(F::OS(""), m.get("smtpHost"))?),
        ("smtpPort", files::field(F::Onn, m.get("smtpPort"))?),
        ("tls", nb("tls", m)?),
        ("starttls", nb("starttls", m)?),
        ("trustFile", files::field(F::Ons, m.get("trustFile"))?),
        ("auth", nb("auth", m)?),
        ("user", files::field(F::Ons, m.get("user"))?),
        ("notifiers", notifiers),
    ]))
}

/// `NO_SITE`: the decoder over a document holding only its required
/// members, empty, which is what the app's constant is field for field.
fn no_site() -> J {
    let who = || J::obj(vec![("name", J::str("")), ("email", J::str(""))]);
    let required = J::obj(vec![
        (
            "nixos",
            J::obj(vec![
                ("version", J::str("")),
                ("release", J::str("")),
                ("codeName", J::str("")),
                ("revision", J::Null),
                ("kernel", J::str("")),
                ("stateVersion", J::str("")),
            ]),
        ),
        (
            "controlPlane",
            J::obj(vec![
                ("label", J::Null),
                ("previousLabel", J::Null),
                ("hostname", J::Null),
                ("aliases", J::Array(Vec::new())),
            ]),
        ),
        ("git", J::obj(vec![("box", who()), ("operator", who())])),
    ]);
    site(&required).unwrap_or(J::Null)
}

/// `networkSnapshot`'s decoder.
fn network(v: &J) -> Option<J> {
    const HOST: Shape = &[("ip", F::S), ("host", F::S)];
    const DHCP: Shape = &[
        ("active", F::OB(false)),
        ("router", F::OS("")),
        ("start", F::OS("")),
        ("end", F::OS("")),
        ("leaseTime", F::OS("")),
    ];
    files::obj(
        v,
        &[
            ("lanDomain", F::OS("")),
            ("lanHosts", F::Oao(HOST)),
            ("dnsUpstreams", F::Oas),
            (
                "dhcp",
                F::OO(
                    DHCP,
                    r#"{"active":false,"router":"","start":"","end":"","leaseTime":""}"#,
                ),
            ),
        ],
    )
}
fn no_network() -> J {
    network(&J::Object(Vec::new())).unwrap_or(J::Null)
}

/// The envelope's `revision`: the commit the running generation was built from.
fn revision(path: Option<&Path>) -> J {
    path.and_then(files::json)
        .and_then(|doc| match doc.get("revision") {
            Some(J::String(r)) if !r.is_empty() => Some(J::str(r.clone())),
            _ => None,
        })
        .unwrap_or(J::Null)
}

/// Whether a sops dotenv file names `key`: its names are in the clear.
fn names_key(file: &Path, key: &str) -> bool {
    files::text(file).is_some_and(|t| {
        t.lines()
            .any(|l| l.strip_prefix(key).is_some_and(|r| r.starts_with('=')))
    })
}

/// `oidcFacts`: the provider in force, as Settings › Sign-in shows it.
fn sign_in(site_dir: Option<&Path>) -> J {
    let issuer = given("AUTH_OIDC_ISSUER").or_else(|| given("OIDC_ISSUER_URL"));
    let client = given("AUTH_OIDC_CLIENT_ID").or_else(|| given("OIDC_CLIENT_ID"));
    let name = given("AUTH_OIDC_NAME")
        .or_else(|| given("OIDC_PROVIDER_NAME"))
        .unwrap_or_else(|| "your identity provider".into());
    let settings = site_dir.is_some_and(|d| {
        names_key(
            &d.join("vault/apps/daedalus-env.sops"),
            "AUTH_OIDC_CLIENT_SECRET",
        )
    });
    let source = if settings {
        "settings"
    } else if given("OIDC_BOX_SECRET").is_some() {
        "box"
    } else {
        "none"
    };
    let configured = issuer.is_some() && client.is_some() && source != "none";
    J::obj(vec![
        ("issuer", nullable(issuer)),
        ("clientId", nullable(client)),
        ("name", J::str(name)),
        ("secret", J::str(source)),
        ("callbackUrl", nullable(given("OIDC_REDIRECT_URI"))),
        ("configured", J::Bool(configured)),
    ])
}

fn get<'a>(v: &'a J, path: &[&str]) -> Option<&'a J> {
    path.iter().try_fold(v, |o, k| o.get(k))
}
fn str_at(v: &J, path: &[&str]) -> String {
    files::str_of(get(v, path)).unwrap_or_default().to_owned()
}
fn at(v: &J, path: &[&str]) -> J {
    get(v, path).cloned().unwrap_or(J::Null)
}

/// `controlPlaneOf`: site.json's label, else the one read off the address.
fn control_plane(s: &J) -> J {
    let host = str_at(s, &["controlPlane", "hostname"]);
    let domain = str_at(s, &["baseDomain"]);
    let suffix = format!(".{domain}");
    let derived = if !domain.is_empty() && host.ends_with(&suffix) {
        host[..host.len() - suffix.len()].to_owned()
    } else {
        String::new()
    };
    let label = match get(s, &["controlPlane", "label"]) {
        Some(J::String(l)) => J::str(l.clone()),
        _ => J::str(derived),
    };
    J::obj(vec![
        ("label", label),
        ("previousLabel", at(s, &["controlPlane", "previousLabel"])),
    ])
}

/// Everything the answer reads, each already read.
pub(super) struct Inputs {
    pub site: (Option<J>, Meta),
    pub network: (Option<J>, Meta),
    pub repo: (Option<J>, Meta),
    pub revision: J,
    pub apply_status: J,
    pub reserved: J,
    pub site_dir: Option<PathBuf>,
    pub export_dir: Option<PathBuf>,
}

pub(super) fn read_inputs(apply_status: J) -> Inputs {
    let export = files::path("DAEDALUS_CONTROLLER_EXPORT");
    let at = |name: &str| export.as_ref().map(|d| d.join(name));
    let site_path = at("site.json");
    let repo_path = files::path("DAEDALUS_DEPLOY_REPO_FACTS");
    Inputs {
        site: snapshot(site_path.as_deref(), &[1.], None, site),
        network: snapshot(at("network.json").as_deref(), &[1.], None, network),
        repo: snapshot(repo_path.as_deref(), &[7., 8.], Some(15 * 60_000), |d| {
            repo_facts(Some(d))
        }),
        revision: revision(site_path.as_deref()),
        apply_status,
        reserved: files::publishing().1,
        site_dir: files::path("DAEDALUS_CONTROLLER_SITE"),
        export_dir: export,
    }
}

/// `readBoxSettings`, worded as the app answers it.
pub(super) fn answer(i: Inputs) -> J {
    let s = i.site.0.clone().unwrap_or_else(no_site);
    let n = i.network.0.clone().unwrap_or_else(no_network);
    let repo = i.repo.0.clone().unwrap_or_else(no_repo);
    let vault = |name: &str| {
        i.site_dir
            .as_ref()
            .is_some_and(|d| d.join("vault").join(name).is_file())
    };
    let lan_hosts = match n.get("lanHosts") {
        Some(J::Array(h)) => h.len() as i64,
        _ => 0,
    };
    let dir = |p: &Option<PathBuf>, fallback: &str| {
        J::str(
            p.as_ref()
                .map_or_else(|| fallback.to_owned(), |p| p.display().to_string()),
        )
    };
    J::obj(vec![
        ("signIn", sign_in(i.site_dir.as_deref())),
        (
            "general",
            J::obj(vec![
                ("hostname", at(&s, &["hostname"])),
                ("baseDomain", at(&s, &["baseDomain"])),
                ("publicUrl", text(env("PUBLIC_URL"))),
                ("controlPlane", control_plane(&s)),
                ("timezone", at(&s, &["timezone"])),
                (
                    "operator",
                    J::obj(vec![
                        ("user", at(&s, &["operator", "user"])),
                        ("group", at(&s, &["operator", "group"])),
                        ("email", at(&s, &["mail", "alertTo"])),
                    ]),
                ),
                ("owner", at(&s, &["owner"])),
                ("reservedLabels", i.reserved.clone()),
            ]),
        ),
        (
            "network",
            J::obj(vec![
                ("lanIp", at(&s, &["lanIp"])),
                ("interface", at(&s, &["network", "interface"])),
                ("gateway", at(&s, &["network", "gateway"])),
                ("wanHost", at(&s, &["wanHost"])),
                (
                    "ddns",
                    J::obj(vec![
                        ("host", text(env("DDNS_HOST"))),
                        ("interval", text(env("DDNS_INTERVAL"))),
                    ]),
                ),
                ("dhcp", at(&n, &["dhcp"])),
                (
                    "dns",
                    J::obj(vec![
                        ("upstreams", at(&n, &["dnsUpstreams"])),
                        ("lanHosts", J::int(lan_hosts)),
                    ]),
                ),
            ]),
        ),
        (
            "integrations",
            J::obj(vec![
                (
                    "cloudflare",
                    J::obj(vec![
                        ("accountId", text(env("CF_ACCOUNT_ID"))),
                        ("zoneId", text(env("CF_ZONE_ID"))),
                        ("tunnelId", text(env("CF_TUNNEL_ID"))),
                        (
                            "tokenConfigured",
                            J::Bool(vault("cloudflare-api-token.sops")),
                        ),
                    ]),
                ),
                ("github", J::obj(vec![("owner", at(&s, &["owner"]))])),
                (
                    "vercel",
                    J::obj(vec![(
                        "tokenConfigured",
                        J::Bool(vault("vercel-api-token.sops")),
                    )]),
                ),
                ("mail", at(&s, &["mail"])),
                ("registryUrl", at(&s, &["registryUrl"])),
                ("grafanaUrl", at(&s, &["grafanaUrl"])),
            ]),
        ),
        (
            "repository",
            J::obj(vec![
                ("facts", repo),
                ("meta", i.repo.1.j()),
                ("applyStatus", i.apply_status.clone()),
                ("runningRevision", i.revision.clone()),
                ("git", at(&s, &["git"])),
            ]),
        ),
        (
            "developer",
            J::obj(vec![
                ("devServer", J::Bool(env("DEV").as_deref() == Some("1"))),
                (
                    "node",
                    J::str(concat!("daedalus-agent ", env!("CARGO_PKG_VERSION"))),
                ),
                ("exportDir", dir(&i.export_dir, "/export")),
                ("stateRoot", at(&s, &["stateRoot"])),
                (
                    "verbsDir",
                    dir(&files::path("DAEDALUS_DEPLOY_VERBS"), "/verbs"),
                ),
            ]),
        ),
        (
            "sources",
            J::obj(vec![("site", i.site.1.j()), ("network", i.network.1.j())]),
        ),
    ])
}

/// `siteMail()?.smtpHost` (host/contract/domains/site.ts): the relay's host
/// when the site export decodes and names a sender.
pub(in crate::service::web) fn relay_host(export: Option<&Path>) -> Option<String> {
    let path = export?.join("site.json");
    let (data, _) = snapshot(Some(&path), &[1.], None, site);
    let mail = data?.get("mail")?.clone();
    match (mail.get("sender"), mail.get("smtpHost")) {
        (Some(J::String(sender)), Some(J::String(host))) if !sender.is_empty() => {
            Some(host.clone())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn j(v: serde_json::Value) -> J {
        J::from(&v)
    }

    #[test]
    fn the_fallbacks_are_the_apps() {
        assert_eq!(
            no_network().compact(),
            r#"{"lanDomain":"","lanHosts":[],"dnsUpstreams":[],"dhcp":{"active":false,"router":"","start":"","end":"","leaseTime":""}}"#
        );
        let s = no_site().compact();
        assert!(s.starts_with(r#"{"hostname":"","baseDomain":"","wanHost":"","lanIp":"","stateRoot":"","timezone":"","nixos":{"version":"""#), "{s}");
        assert!(s.contains(r#""mail":{"sender":"","alertTo":"","smtpHost":"","smtpPort":null,"tls":null,"starttls":null,"trustFile":null,"auth":null,"user":null,"notifiers":{"smartd":null,"zed":null}}"#), "{s}");
        let repo = no_repo().compact();
        assert!(repo.starts_with(r#"{"path":"","remote":null,"branch":null,"head":null,"tree":{"modified":0,"untracked":0},"upstream":null,"lastApply":null,"site":{"path":"","exists":false,"toplevel":null,"inThisRepo":false,"files":{"site.json":{"status":"absent","sha256":null},"apps.json""#), "{repo}");
        assert!(
            repo.ends_with(r#""appSecrets":{}},"engine":null,"localPins":{}}"#),
            "{repo}"
        );
    }

    #[test]
    fn the_control_plane_label_is_read_off_the_address_when_unnamed() {
        let s = j(
            json!({"baseDomain": "example.test", "controlPlane": {"label": null, "previousLabel": "old", "hostname": "cp.example.test"}}),
        );
        assert_eq!(
            control_plane(&s).compact(),
            r#"{"label":"cp","previousLabel":"old"}"#
        );
        let named = j(
            json!({"baseDomain": "example.test", "controlPlane": {"label": "x", "previousLabel": null, "hostname": null}}),
        );
        assert_eq!(
            control_plane(&named).compact(),
            r#"{"label":"x","previousLabel":null}"#
        );
    }

    #[test]
    fn a_snapshot_says_how_it_was_read() {
        let dir = std::env::temp_dir().join(format!("box-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("network.json");
        std::fs::write(&file, r#"{"daedalusExport":1,"schemaVersion":2,"generatedAt":"2026-12-20T10:00:00.000Z","data":{}}"#).unwrap();
        let (data, meta) = snapshot(Some(&file), &[1.], None, network);
        assert!(data.is_none());
        assert_eq!(
            meta.j().compact(),
            r#"{"available":false,"stale":false,"generatedAt":"2026-12-20T10:00:00.000Z","error":"schemaVersion 2 not in [1]"}"#
        );
        std::fs::write(&file, r#"{"daedalusExport":1,"schemaVersion":1,"generatedAt":"2026-12-20T10:00:00.000Z","data":{"lanHosts":[{"ip":"192.0.2.1","host":"a"}]}}"#).unwrap();
        let (data, meta) = snapshot(Some(&file), &[1.], Some(1), network);
        assert_eq!(
            data.unwrap().get("lanHosts").map(|h| h.compact()),
            Some(r#"[{"ip":"192.0.2.1","host":"a"}]"#.into())
        );
        assert_eq!(
            meta.j().compact(),
            r#"{"available":true,"stale":true,"generatedAt":"2026-12-20T10:00:00.000Z","error":null}"#
        );
        std::fs::write(&file, "{").unwrap();
        assert_eq!(
            snapshot(Some(&file), &[1.], None, network)
                .1
                .error
                .as_deref(),
            Some("unparseable JSON")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_snapshot_keeps_the_files_key_order() {
        // The app's `JSON.parse` keeps the file's order, and `recordOf`
        // copies it through: appSecrets answers by app and by key as written,
        // never sorted (the 2026-12-21 comparison: appSecrets.<app> key order).
        let dir = std::env::temp_dir().join(format!("box-settings-order-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("repo.json");
        std::fs::write(&file, r#"{"daedalusExport":1,"schemaVersion":8,"generatedAt":"2026-12-20T10:00:00.000Z","data":{"site":{"files":{},"appSecrets":{"plutus":{"OIDC_EMAILS":{"setAt":"a"},"BINANCE_API_KEY":{"setAt":"b"}},"anansi":{"TICKTICK_CLIENT_ID":{"setAt":"c"},"INVITE_CODE":{"rev":"r","setAt":"d"}}}}}}"#).unwrap();
        let (data, meta) = snapshot(Some(&file), &[7., 8.], None, |d| repo_facts(Some(d)));
        assert!(meta.available);
        let facts = data.unwrap().compact();
        assert!(
            facts.contains(r#""appSecrets":{"plutus":{"OIDC_EMAILS":{"setAt":"a","actor":"","rev":""},"BINANCE_API_KEY":{"setAt":"b","actor":"","rev":""}},"anansi":{"TICKTICK_CLIENT_ID":{"setAt":"c","actor":"","rev":""},"INVITE_CODE":{"setAt":"d","actor":"","rev":"r"}}}"#),
            "{facts}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_vault_file_names_its_keys_in_the_clear() {
        let dir = std::env::temp_dir().join(format!("box-settings-vault-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("env.sops");
        std::fs::write(&f, "AUTH_OIDC_CLIENT_SECRET_OLD=ENC[x]\nOTHER=ENC[y]\n").unwrap();
        assert!(!names_key(&f, "AUTH_OIDC_CLIENT_SECRET"));
        std::fs::write(&f, "AUTH_OIDC_CLIENT_SECRET=ENC[x]\n").unwrap();
        assert!(names_key(&f, "AUTH_OIDC_CLIENT_SECRET"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
