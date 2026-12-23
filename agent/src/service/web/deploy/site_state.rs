//! MCP site.get. The snapshot describes the repository and comparison
//! hashes. Project only the fields of runningSite, never the draft.
use super::{
    files::{self, Shape, F},
    reads::ordered,
};
use crate::controller::api::Api;
use daedalus_deploy::ojson::OJson as J;

mod box_settings;
mod integrations;
pub(in crate::service::web) use box_settings::relay_host;
pub(super) use box_settings::{site as site_identity, snapshot as timed_snapshot};
pub(in crate::service::web) use integrations::{
    integration_status, invalidate as invalidate_integrations, token_ends, TokenEnd,
};

const STATUS: &[&str] = &[
    "absent",
    "untracked",
    "staged",
    "modified",
    "clean",
    "unversioned",
];
const FILE: Shape = &[("status", F::OL(STATUS, "absent")), ("sha256", F::Ons)];
const NAMES: [&str; 5] = [
    "site.json",
    "apps.json",
    "nodes.json",
    "README.md",
    "daedalus.json",
];

fn empty() -> J {
    J::Object(Vec::new())
}
fn history(raw: Option<&J>) -> Option<J> {
    let Some(raw) = raw else { return Some(empty()) };
    let J::Object(apps) = raw else { return None };
    let mut out = vec![];
    for (name, entries) in apps {
        let J::Object(entries) = entries else {
            return None;
        };
        let mut keys = vec![];
        for (key, facts) in entries {
            let clean = files::obj(
                facts,
                &[("setAt", F::S), ("actor", F::OS("")), ("rev", F::OS(""))],
            )?;
            keys.push((key.clone(), clean));
        }
        out.push((name.clone(), J::Object(keys)));
    }
    Some(J::Object(out))
}
// repoFacts rejects the entire snapshot on a malformed companion field.
// Validate the fields not returned to MCP, without copying them to the answer.
fn validate_repo(data: &J) -> Option<()> {
    const COMMIT: Shape = &[
        ("rev", F::S),
        ("subject", F::OS("")),
        ("committedAt", F::OS("")),
    ];
    const ENGINE: Shape = &[
        ("rev", F::S),
        ("lastModified", F::Ons),
        ("type", F::OS("")),
        ("url", F::OS("")),
        ("ref", F::OS("")),
    ];
    const SINCE: Shape = &[("rev", F::S), ("committedAt", F::S)];
    const PIN: Shape = &[
        ("path", F::S),
        ("version", F::S),
        ("sources", F::Oas),
        ("state", F::L(&["read", "unread", "unaskable", "no-since"])),
        (
            "commits",
            F::Oao(&[("rev", F::S), ("committedAt", F::S), ("subject", F::S)]),
        ),
    ];
    files::obj(
        data,
        &[("path", F::OS("")), ("remote", F::Ons), ("branch", F::Ons)],
    )?;
    for (key, shape) in [("head", COMMIT), ("lastApply", COMMIT), ("engine", ENGINE)] {
        if let Some(value) = data.get(key).filter(|v| **v != J::Null) {
            files::obj(value, shape)?;
        }
    }
    let numbers = |v: &J, keys: &[&str]| {
        if !matches!(v, J::Object(_)) {
            return None;
        }
        keys.iter()
            .all(|k| v.get(k).is_none_or(|x| matches!(x, J::Number(_))))
            .then_some(())
    };
    if let Some(tree) = data.get("tree") {
        numbers(tree, &["modified", "untracked"])?;
    }
    if let Some(upstream) = data.get("upstream").filter(|v| **v != J::Null) {
        files::field(F::S, upstream.get("ref"))?;
        numbers(upstream, &["ahead", "behind"])?;
    }
    if let Some(pins) = data.get("localPins") {
        let J::Object(pins) = pins else { return None };
        for (_, pin) in pins {
            files::obj(pin, PIN)?;
            if let Some(since) = pin.get("since").filter(|v| **v != J::Null) {
                files::obj(since, SINCE)?;
            }
        }
    }
    Some(())
}

fn directory(data: &J) -> Option<J> {
    validate_repo(data)?;
    let blank = empty();
    let site = data.get("site").unwrap_or(&blank);
    let J::Object(mut dir) = files::obj(
        site,
        &[
            ("path", F::OS("")),
            ("exists", F::OB(false)),
            ("toplevel", F::Ons),
            ("inThisRepo", F::OB(false)),
        ],
    )?
    else {
        return None;
    };
    let all = site.get("files").unwrap_or(&blank);
    let J::Object(_) = all else { return None };
    // The repository decoder puts nodes last for a present files object.
    let names = if site.get("files").is_some() {
        [
            "site.json",
            "apps.json",
            "README.md",
            "daedalus.json",
            "nodes.json",
        ]
    } else {
        NAMES
    };
    let mut files = vec![];
    for name in names {
        files.push((
            name.to_string(),
            files::obj(all.get(name).unwrap_or(&blank), FILE)?,
        ));
    }
    dir.push(("files".into(), J::Object(files)));
    dir.push(("appSecrets".into(), history(site.get("appSecrets"))?));
    Some(J::Object(dir))
}
/// `optional(num, 0)`.
fn num0(v: Option<&J>) -> Option<J> {
    match v {
        None => Some(J::int(0)),
        Some(n @ J::Number(_)) => Some(n.clone()),
        _ => None,
    }
}
/// `optional(nullable(obj(...)), null)`, the object read by `each`.
fn nullable_obj(v: Option<&J>, each: impl Fn(&J) -> Option<J>) -> Option<J> {
    match v {
        None | Some(J::Null) => Some(J::Null),
        Some(v) => each(v),
    }
}
/// `repoFacts().data`: the repository decoder (host/contract/domains/repo.ts
/// `shape`), every default filled in and its key order kept. None when the
/// payload does not decode, which the app reads as `NO_REPO`.
pub(super) fn repo_facts(data: Option<&J>) -> Option<J> {
    const COMMIT: Shape = &[
        ("rev", F::S),
        ("subject", F::OS("")),
        ("committedAt", F::OS("")),
    ];
    const ENGINE: Shape = &[
        ("rev", F::S),
        ("lastModified", F::Ons),
        ("type", F::OS("")),
        ("url", F::Ons),
        ("ref", F::Ons),
    ];
    const SINCE: Shape = &[("rev", F::S), ("committedAt", F::S)];
    let blank = empty();
    let data = data.unwrap_or(&blank);
    let J::Object(_) = data else { return None };
    let tree = match data.get("tree") {
        None => J::obj(vec![("modified", J::int(0)), ("untracked", J::int(0))]),
        Some(t @ J::Object(_)) => J::obj(vec![
            ("modified", num0(t.get("modified"))?),
            ("untracked", num0(t.get("untracked"))?),
        ]),
        Some(_) => return None,
    };
    let upstream = nullable_obj(data.get("upstream"), |u| {
        let J::Object(_) = u else { return None };
        Some(J::obj(vec![
            ("ref", files::field(F::S, u.get("ref"))?),
            ("ahead", num0(u.get("ahead"))?),
            ("behind", num0(u.get("behind"))?),
        ]))
    })?;
    let pins = match data.get("localPins") {
        None => empty(),
        Some(J::Object(pins)) => {
            let mut out = vec![];
            for (name, pin) in pins {
                let J::Object(_) = pin else { return None };
                out.push((
                    name.clone(),
                    J::obj(vec![
                        ("path", files::field(F::S, pin.get("path"))?),
                        ("version", files::field(F::S, pin.get("version"))?),
                        ("sources", files::field(F::Oas, pin.get("sources"))?),
                        (
                            "state",
                            files::field(
                                F::L(&["read", "unread", "unaskable", "no-since"]),
                                pin.get("state"),
                            )?,
                        ),
                        (
                            "since",
                            nullable_obj(pin.get("since"), |s| files::obj(s, SINCE))?,
                        ),
                        (
                            "commits",
                            files::field(
                                F::Oao(&[("rev", F::S), ("committedAt", F::S), ("subject", F::S)]),
                                pin.get("commits"),
                            )?,
                        ),
                    ]),
                ));
            }
            J::Object(out)
        }
        Some(_) => return None,
    };
    Some(J::obj(vec![
        ("path", files::field(F::OS(""), data.get("path"))?),
        ("remote", files::field(F::Ons, data.get("remote"))?),
        ("branch", files::field(F::Ons, data.get("branch"))?),
        (
            "head",
            nullable_obj(data.get("head"), |c| files::obj(c, COMMIT))?,
        ),
        ("tree", tree),
        ("upstream", upstream),
        (
            "lastApply",
            nullable_obj(data.get("lastApply"), |c| files::obj(c, COMMIT))?,
        ),
        ("site", directory(data)?),
        (
            "engine",
            nullable_obj(data.get("engine"), |e| files::obj(e, ENGINE))?,
        ),
        ("localPins", pins),
    ]))
}

/// `NO_REPO`, for an export that is missing or does not decode.
pub(super) fn no_repo() -> J {
    repo_facts(None).unwrap_or(J::Null)
}

fn state(repo: Option<&J>, commit: bool, site: &str, readme: &str) -> Option<J> {
    let dir = repo.and_then(directory).or_else(|| directory(&empty()))?;
    let entries = dir.get("files")?;
    let mut files = vec![];
    for name in NAMES {
        let file = entries.get(name)?;
        let hash = match name {
            "site.json" => Some(site),
            "README.md" => Some(readme),
            _ => None,
        };
        let current = hash
            .zip(files::str_of(file.get("sha256")))
            .map_or(J::Null, |(expected, actual)| J::Bool(expected == actual));
        files.push(J::obj(vec![
            ("name", J::str(name)),
            ("status", file.get("status")?.clone()),
            ("current", current),
        ]));
    }
    Some(J::obj(vec![
        ("dir", dir),
        ("files", J::Array(files)),
        ("commit", J::Bool(commit)),
    ]))
}

fn document(source: &J) -> Option<J> {
    const ID: Shape = &[
        ("hostname", F::S),
        ("baseDomain", F::S),
        ("controlPlane", F::S),
        ("controlPlanePrevious", F::NS),
        ("timezone", F::S),
        ("owner", F::S),
        ("operator", F::O(&[("user", F::S), ("group", F::S)])),
    ];
    const NET: Shape = &[
        ("lanIp", F::S),
        ("interface", F::NS),
        ("gateway", F::NS),
        ("wanHost", F::S),
        ("ddns", F::O(&[("host", F::S), ("interval", F::S)])),
        (
            "dhcp",
            F::O(&[
                ("active", F::B),
                ("router", F::S),
                ("start", F::S),
                ("end", F::S),
                ("leaseTime", F::S),
            ]),
        ),
        ("dnsUpstreams", F::Oas),
    ];
    if source.get("schemaVersion")? != &J::int(1) {
        return None;
    }
    // `dailyResetAt: ''` whatever the running site says (core/site/file.ts
    // `siteDocument`): never read, so a set time ("04:00") can no more
    // refuse the whole document than it changes it.
    let J::Object(mut network) = files::obj(source.get("network")?, NET)? else {
        return None;
    };
    network.push(("dailyResetAt".into(), J::str("")));
    Some(J::obj(vec![
        ("schemaVersion", J::int(1)),
        ("identity", files::obj(source.get("identity")?, ID)?),
        ("network", J::Object(network)),
        (
            "mail",
            files::obj(source.get("mail")?, &[("sender", F::S), ("alertTo", F::S)])?,
        ),
        (
            "cloudflare",
            files::obj(
                source.get("cloudflare")?,
                &[("accountId", F::S), ("zoneId", F::S), ("tunnelId", F::S)],
            )?,
        ),
        (
            "oidc",
            J::obj(vec![
                ("issuer", J::str("")),
                ("clientId", J::str("")),
                ("name", J::str("")),
            ]),
        ),
        (
            "developer",
            J::obj(vec![("engineOverride", J::Bool(false))]),
        ),
        ("commits", J::obj(vec![("author", J::str("box"))])),
        (
            "modules",
            J::obj(vec![
                ("enabled", empty()),
                ("web", empty()),
                ("players", empty()),
                ("hiddenProjects", empty()),
            ]),
        ),
        (
            "github",
            J::obj(vec![
                ("app", J::Null),
                ("trustedAccounts", J::Array(vec![])),
            ]),
        ),
    ]))
}

/// `runningSite` (core/site/index.ts: `siteDocument(await readBoxSettings())`,
/// core/site/file.ts): the document the running box is, from the same
/// settings Settings shows. The Apply's base where no site.json is committed
/// (apply_inputs.rs). What the document never reads off a running box (the
/// sign-in, the override, the switches, the App) is its blank.
pub(super) fn running_site() -> J {
    running_site_of(&box_settings::answer(box_settings::read_inputs(J::Null)))
}
fn running_site_of(s: &J) -> J {
    let at = |path: &[&str]| {
        path.iter()
            .try_fold(s, |o, k| o.get(k))
            .cloned()
            .unwrap_or(J::Null)
    };
    J::obj(vec![
        ("schemaVersion", J::int(1)),
        (
            "identity",
            J::obj(vec![
                ("hostname", at(&["general", "hostname"])),
                ("baseDomain", at(&["general", "baseDomain"])),
                ("controlPlane", at(&["general", "controlPlane", "label"])),
                (
                    "controlPlanePrevious",
                    at(&["general", "controlPlane", "previousLabel"]),
                ),
                ("timezone", at(&["general", "timezone"])),
                ("owner", at(&["general", "owner"])),
                (
                    "operator",
                    J::obj(vec![
                        ("user", at(&["general", "operator", "user"])),
                        ("group", at(&["general", "operator", "group"])),
                    ]),
                ),
            ]),
        ),
        (
            "network",
            J::obj(vec![
                ("lanIp", at(&["network", "lanIp"])),
                ("interface", at(&["network", "interface"])),
                ("gateway", at(&["network", "gateway"])),
                ("wanHost", at(&["network", "wanHost"])),
                ("ddns", at(&["network", "ddns"])),
                ("dhcp", at(&["network", "dhcp"])),
                ("dnsUpstreams", at(&["network", "dns", "upstreams"])),
                ("dailyResetAt", J::str("")),
            ]),
        ),
        ("mail", at(&["integrations", "mail"])),
        (
            "cloudflare",
            J::obj(vec![
                (
                    "accountId",
                    at(&["integrations", "cloudflare", "accountId"]),
                ),
                ("zoneId", at(&["integrations", "cloudflare", "zoneId"])),
                ("tunnelId", at(&["integrations", "cloudflare", "tunnelId"])),
            ]),
        ),
        (
            "oidc",
            J::obj(vec![
                ("issuer", J::str("")),
                ("clientId", J::str("")),
                ("name", J::str("")),
            ]),
        ),
        (
            "developer",
            J::obj(vec![("engineOverride", J::Bool(false))]),
        ),
        ("commits", J::obj(vec![("author", J::str("box"))])),
        (
            "modules",
            J::obj(vec![
                ("enabled", empty()),
                ("web", empty()),
                ("players", empty()),
                ("hiddenProjects", empty()),
            ]),
        ),
        (
            "github",
            J::obj(vec![
                ("app", J::Null),
                ("trustedAccounts", J::Array(vec![])),
            ]),
        ),
    ])
}

/// `settings.box_settings` (`fetchBoxSettings`): site_state/box_settings.rs.
pub(in crate::service::web) async fn box_settings() -> String {
    let status = super::reads::apply_status().await;
    box_settings::answer(box_settings::read_inputs(status)).compact()
}

/// `site.site_state` (`fetchSiteState` → `siteState`): the directory's
/// state against what this box would write, the same `state` the MCP
/// site.get answers.
pub(in crate::service::web) fn site_state(api: &Api) -> Option<String> {
    let repo = files::snapshot(files::path("DAEDALUS_DEPLOY_REPO_FACTS"), &[7., 8.]);
    let (_, commit, site, readme) = api.mcp_site_snapshot().ok()?;
    Some(state(repo.as_ref(), commit, &site, &readme)?.compact())
}

pub(in crate::service::web) fn read(api: &Api) -> Option<String> {
    let repo = files::snapshot(files::path("DAEDALUS_DEPLOY_REPO_FACTS"), &[7., 8.]);
    let (running, commit, site, readme) = api.mcp_site_snapshot().ok()?;
    Some(
        J::obj(vec![
            ("state", state(repo.as_ref(), commit, &site, &readme)?),
            ("document", document(&ordered(&running))?),
        ])
        .compact(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn site_get_compares_two_files_only_and_never_copies_unknown_fields() {
        let repo = ordered(
            &json!({"site":{"path":"/test","files":{"site.json":{"status":"clean","sha256":"s"},"README.md":{"status":"modified","sha256":"old"},"apps.json":{"sha256":"s"}},"appSecrets":{"demo":{"APP_COLOR":{"setAt":"now","unexpected":true}}}}}),
        );
        let reply = state(Some(&repo), true, "s", "r").unwrap().value();
        assert_eq!(reply["files"][0]["current"], true);
        assert!(reply["files"][1]["current"].is_null());
        assert_eq!(reply["files"][3]["current"], false);
        assert_eq!(
            reply["dir"]["appSecrets"]["demo"]["APP_COLOR"],
            json!({"setAt":"now","actor":"","rev":""})
        );
        let bad = ordered(
            &json!({"site":{"path":"/invalid","files":{"site.json":{"status":"unknown"}}}}),
        );
        assert_eq!(state(Some(&bad), false, "", ""), state(None, false, "", ""));
    }
    #[test]
    fn site_get_displays_only_the_running_public_document() {
        let running = ordered(
            &json!({"schemaVersion":1,"identity":{"hostname":"box","baseDomain":"example.test","controlPlane":"cp","controlPlanePrevious":null,"timezone":"UTC","owner":"user","operator":{"user":"user","group":"group"}},"network":{"lanIp":"192.0.2.1","interface":null,"gateway":null,"wanHost":"example.test","ddns":{"host":"","interval":""},"dhcp":{"active":false,"router":"","start":"","end":"","leaseTime":""},"dnsUpstreams":[]},"mail":{"sender":"","alertTo":""},"cloudflare":{"accountId":"","zoneId":"","tunnelId":"","extra":true},"oidc":{"issuer":"draft"},"github":{"app":{"id":9}}}),
        );
        let displayed = document(&running).unwrap().value();
        assert_eq!(displayed["oidc"]["issuer"], "");
        assert!(displayed["github"]["app"].is_null());
        assert!(displayed["cloudflare"].get("extra").is_none());
        assert!(document(&empty()).is_none());
    }

    /// Node's `runningSite` (core/site/file.ts `siteDocument`), whole: the
    /// example host's site (example-host/site/site.json, its documentation
    /// values), then the same site as a box that set every block the
    /// document blanks — a reset time, a GitHub App and trusted accounts, a
    /// sign-in, the override and switches. Node answered both the same way;
    /// on 2026-12-21 a set `dailyResetAt` was a value the shape refused, so
    /// the whole read failed.
    #[test]
    fn site_get_s_document_is_node_s_running_site_for_the_example_and_a_set_box() {
        let example = json!({
            "schemaVersion": 1,
            "identity": {"hostname": "box", "baseDomain": "example.org", "controlPlane": "daedalus-app", "controlPlanePrevious": null, "timezone": "Etc/UTC", "owner": "alice", "operator": {"user": "alice", "group": "users"}},
            "network": {"lanIp": "10.0.0.2", "interface": "eth0", "gateway": "10.0.0.1", "wanHost": "box.example.org", "ddns": {"host": "box.example.org", "interval": "300s"}, "dhcp": {"active": false, "router": "10.0.0.1", "start": "10.0.0.100", "end": "10.0.0.200", "leaseTime": "8h"}, "dnsUpstreams": ["192.0.2.53"]},
            "mail": {"sender": "box@example.org", "alertTo": "alice@example.org"},
            "cloudflare": {"accountId": "00000000000000000000000000000000", "zoneId": "00000000000000000000000000000000", "tunnelId": "00000000-0000-0000-0000-000000000000"},
            "auth": {"localLogin": false},
            "modules": {"web": {"gatus": {"label": "uptime", "public": false}}},
            "developer": {"engineOverride": false},
            "github": {"app": {"id": 1, "slug": "box-daedalus", "clientId": "Iv1.0000000000000000", "htmlUrl": "https://github.com/apps/box-daedalus", "owner": "alice", "ownerId": 1}}
        });
        let node = r#"{"schemaVersion":1,"identity":{"hostname":"box","baseDomain":"example.org","controlPlane":"daedalus-app","controlPlanePrevious":null,"timezone":"Etc/UTC","owner":"alice","operator":{"user":"alice","group":"users"}},"network":{"lanIp":"10.0.0.2","interface":"eth0","gateway":"10.0.0.1","wanHost":"box.example.org","ddns":{"host":"box.example.org","interval":"300s"},"dhcp":{"active":false,"router":"10.0.0.1","start":"10.0.0.100","end":"10.0.0.200","leaseTime":"8h"},"dnsUpstreams":["192.0.2.53"],"dailyResetAt":""},"mail":{"sender":"box@example.org","alertTo":"alice@example.org"},"cloudflare":{"accountId":"00000000000000000000000000000000","zoneId":"00000000000000000000000000000000","tunnelId":"00000000-0000-0000-0000-000000000000"},"oidc":{"issuer":"","clientId":"","name":""},"developer":{"engineOverride":false},"commits":{"author":"box"},"modules":{"enabled":{},"web":{},"players":{},"hiddenProjects":{}},"github":{"app":null,"trustedAccounts":[]}}"#;
        assert_eq!(document(&ordered(&example)).unwrap().compact(), node);

        let mut set = example.clone();
        set["network"]["dailyResetAt"] = json!("04:00");
        set["oidc"] =
            json!({"issuer": "https://id.example.org", "clientId": "c", "name": "Pocket ID"});
        set["developer"]["engineOverride"] = json!(true);
        set["modules"]["enabled"] = json!({"gatus": false});
        set["github"]["trustedAccounts"] = json!([{"login": "bob", "id": 2}]);
        assert_eq!(document(&ordered(&set)).unwrap().compact(), node);
    }
    #[test]
    fn the_running_document_is_read_off_the_box_settings() {
        let settings = ordered(&json!({
            "general": {"hostname": "box", "baseDomain": "example.test", "timezone": "UTC", "owner": "user",
                "controlPlane": {"label": "cp", "previousLabel": null},
                "operator": {"user": "user", "group": "users"}},
            "network": {"lanIp": "192.0.2.1", "interface": "eth0", "gateway": "192.0.2.254", "wanHost": "wan.example.test",
                "ddns": {"host": "wan", "interval": "5m"},
                "dhcp": {"active": false, "router": "", "start": "", "end": "", "leaseTime": ""},
                "dns": {"upstreams": ["8.8.8.8"]}},
            "integrations": {"mail": {"sender": "s@example.test", "alertTo": "a@example.test"},
                "cloudflare": {"accountId": "acc", "zoneId": "zone", "tunnelId": "tun", "token": "never"}},
        }));
        let doc = running_site_of(&settings);
        let v = doc.value();
        assert_eq!(v["identity"]["controlPlane"], "cp");
        assert!(v["identity"]["controlPlanePrevious"].is_null());
        assert_eq!(v["network"]["dnsUpstreams"], json!(["8.8.8.8"]));
        assert_eq!(v["network"]["dailyResetAt"], "");
        assert_eq!(
            v["cloudflare"],
            json!({"accountId": "acc", "zoneId": "zone", "tunnelId": "tun"})
        );
        assert_eq!(v["commits"], json!({"author": "box"}));
        assert!(v["github"]["app"].is_null());
        // site.get displays it as it displays any running document.
        let shown = document(&doc).unwrap().value();
        assert_eq!(shown["identity"]["hostname"], "box");
        assert_eq!(shown["mail"]["sender"], "s@example.test");
    }
}
