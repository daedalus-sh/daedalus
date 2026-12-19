//! lib/build-detect.ts statusWarnings. Keep the warning array in source order.
use super::{detection_from_status, strings, text};
use crate::apps::App;
use serde_json::{json, Value};

fn reaches_start(cmd: &str, repo: &Value) -> bool {
    if cmd.contains("start.mjs") {
        return true;
    }
    if cmd.starts_with(char::is_whitespace) {
        return false;
    }
    let words: Vec<_> = cmd.split_whitespace().collect();
    let name = match words.as_slice() {
        ["pnpm" | "npm" | "yarn" | "bun", name]
        | ["pnpm" | "npm" | "yarn" | "bun", "run", name] => *name,
        _ => return false,
    };
    name.bytes()
        .all(|c| c.is_ascii_alphanumeric() || b"_:.-".contains(&c))
        && repo["scripts"][name]
            .as_str()
            .is_some_and(|s| s.contains("start.mjs"))
}
fn strip_build(v: &str) -> &str {
    let v = v.trim();
    v.strip_prefix('v')
        .unwrap_or(v)
        .split('+')
        .next()
        .unwrap_or_default()
}
/// No detection is distinct from a clean detection.
pub fn status_warnings(raw: &Value, repo: &Value, app: Option<&App>) -> Option<Value> {
    let d = detection_from_status(raw).value();
    if d.is_null() {
        return None;
    }
    let mut out = vec![];
    let mut add = |code: &str, message: String| out.push(json!({"code":code,"message":message}));
    let server = app.is_some_and(|a| {
        a.postgres
            || a.object_storage
            || a.litellm
            || a.prometheus
            || a.auth_mode == "native"
            || a.egress_container.is_some()
    });
    let start = d["startCommand"].as_str();
    if repo["hasStartMjs"] == true
        && app.is_some_and(|a| a.postgres)
        && !start.is_some_and(|s| reaches_start(s, repo))
    {
        let reason=match start{
 Some(s)=>format!("The start command `{s}` does not go through start.mjs, and this app has a database"),
 None=>"Railpack found no start command, and this app has start.mjs and a database".into(),
 };
        add("start-bypasses-migrations",format!("{reason}: migrations would not run. Set deploy.startCommand to \"node start.mjs\" in railpack.json."));
    }
    let deps = strings(repo.get("dependencies"));
    if deps.contains(&"puppeteer-core")
        && !strings(d.get("aptPackages"))
            .iter()
            .any(|s| *s == "chromium" || s.starts_with("chromium-"))
    {
        add("puppeteer-core-without-chromium","puppeteer-core is a dependency, but Railpack does nothing for it and the image has no chromium apt package. Add chromium to deploy.aptPackages in railpack.json.".into());
    }
    let pm = text(repo.get("packageManager")).and_then(|s| s.trim().strip_prefix("pnpm@"));
    if (!d["pnpm"].is_null() || pm.is_some())
        && deps.contains(&"puppeteer")
        && !strings(repo.get("allowBuilds")).contains(&"puppeteer")
    {
        add("puppeteer-build-not-allowed","puppeteer is a dependency, but pnpm-workspace.yaml does not allow its build, so pnpm 11 fails the postinstall that downloads its browser. Add `puppeteer: true` under allowBuilds in pnpm-workspace.yaml.".into());
    }
    if strings(repo.get("productionDependencies")).contains(&"playwright")
        && !app.is_some_and(|a| {
            a.railpack_env.value()["RAILPACK_NODE_PLAYWRIGHT_INSTALL"]
                .as_str()
                .is_some_and(|v| !v.trim().is_empty())
        })
    {
        add("playwright-without-install","playwright is a production dependency, but RAILPACK_NODE_PLAYWRIGHT_INSTALL is not set in the app's Railpack env, so no browser is installed in the image.".into());
    }
    for (name, p) in [("Node", &d["node"]), ("pnpm", &d["pnpm"])] {
        if let (Some(version), Some(source)) = (p["version"].as_str(), p["source"].as_str()) {
            if !source.to_ascii_lowercase().contains("tool-versions") {
                add("version-not-from-tool-versions",format!("Railpack took {name} {version} from {source}, not from the app's .tool-versions. Pin {name} in .tool-versions."));
            }
        }
    }
    if let Some(want) = pm.map(strip_build) {
        let got = d["pnpm"]["version"].as_str().map(strip_build);
        if got != Some(want) {
            let answer = match got {
                None => "no pnpm".to_owned(),
                Some(g) => format!(
                    "pnpm {g} (from {})",
                    d["pnpm"]["source"].as_str().unwrap_or("unknown")
                ),
            };
            add(
                "pnpm-mismatch",
                format!("package.json pins pnpm {want}, but Railpack resolved {answer}."),
            );
        }
    }
    if d["spa"] == true && server {
        add("spa-registered-as-server","Railpack detected a static single-page app (served by Caddy), but this app is registered as a server: its server routes would not exist. Set deploy.startCommand in railpack.json to force server mode.".into());
    }
    for log in d["logs"].as_array().into_iter().flatten() {
        let level = log["level"]
            .as_str()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let message = log["message"].as_str().unwrap_or_default();
        if matches!(level.as_str(), "warn" | "suggestion" | "deprecation")
            && !message
                .to_ascii_lowercase()
                .contains("config file format is not yet finalized")
        {
            add("railpack", message.to_owned());
        }
    }
    Some(Value::Array(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn warning_order_and_absent_detection() {
        let repo = json!({"dependencies":["puppeteer","puppeteer-core"],"productionDependencies":["playwright"],"packageManager":"pnpm@v11+sha"});
        assert_eq!(status_warnings(&Value::Null, &repo, None), None);
        let d = json!({"info":{"success":true,"logs":[{"level":"Warn","message":"config file format is not yet finalized"},{"level":"suggestion","message":"try this"}]}});
        let w = status_warnings(&d, &repo, None).unwrap();
        assert_eq!(
            w.as_array()
                .unwrap()
                .iter()
                .map(|x| x["code"].as_str().unwrap())
                .collect::<Vec<_>>(),
            [
                "puppeteer-core-without-chromium",
                "puppeteer-build-not-allowed",
                "playwright-without-install",
                "pnpm-mismatch",
                "railpack"
            ]
        );
        assert_eq!(
            w[3]["message"],
            "package.json pins pnpm 11, but Railpack resolved no pnpm."
        );
        assert_eq!(
            status_warnings(&json!({"info":{"success":true}}), &Value::Null, None),
            Some(json!([]))
        );
    }
    #[test]
    fn only_the_matching_script_counts() {
        let repo = json!({"scripts":{"start:prod":"node start.mjs"}});
        assert!(reaches_start("pnpm run start:prod", &repo));
        assert!(!reaches_start("npm start:prod --other", &repo));
    }
}
