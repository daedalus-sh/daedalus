//! MCP site.get. The snapshot describes the repository and comparison
//! hashes. Project only the fields of runningSite, never the draft.
use super::{
    files::{self, Shape, F},
    reads::ordered,
};
use crate::controller::api::Api;
use daedalus_deploy::ojson::OJson as J;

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
        ("dailyResetAt", F::OL(&[""], "")),
    ];
    if source.get("schemaVersion")? != &J::int(1) {
        return None;
    }
    Some(J::obj(vec![
        ("schemaVersion", J::int(1)),
        ("identity", files::obj(source.get("identity")?, ID)?),
        ("network", files::obj(source.get("network")?, NET)?),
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
}
