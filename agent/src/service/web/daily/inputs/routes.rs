//! Network › Proxy's routing table (`buildRoutes`, `network/data/proxy.ts`):
//! one row per published hostname, from Traefik's HTTP router table (the
//! metrics reader, `daedalus_queries::traefik::ROUTES`) and Pocket ID's
//! client list (the services reader, `daedalus_queries::services`), which
//! tells an app doing its own OIDC from an open door. It fills before the
//! proxy's route kinds (`BEFORE_ROUTES`), which join their request counts
//! on the rows and the router names it gives.
use super::{read_fixed, Path, Result, Value};
use anyhow::Context;
use daedalus_queries::services::Read;
use daedalus_queries::traefik::{ROUTES, ROUTES_REPLY};
use serde_json::json;
use std::collections::BTreeSet;

pub(super) async fn routes(data: &mut Value, path: &Path) -> Result<()> {
    let socket = std::env::var_os("DAEDALUS_SERVICES_SOCKET").context("no services reader")?;
    let (routers, clients) = tokio::join!(
        read_fixed(path.to_owned(), ROUTES, ROUTES_REPLY),
        super::services::read(Path::new(&socket), Read::Clients),
    );
    let routers: Value = serde_json::from_slice(&routers?)?;
    build(data, &routers, &clients?);
    Ok(())
}

/// `clientHost`: the host of a client's launch URL, else its first
/// callback's (`new URL(url).hostname`): the authority after `://`,
/// without credentials or port, lowercased; none without an authority.
pub(super) fn client_host(client: &Value) -> Option<String> {
    let url = client["launchURL"]
        .as_str()
        .or_else(|| client["callbackURLs"][0].as_str())?;
    let (scheme, rest) = url.split_once("://")?;
    if scheme.is_empty()
        || !scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
    {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    let host = match host.rsplit_once(':') {
        Some((h, port)) if port.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => host,
    };
    Some(host.to_ascii_lowercase())
}

fn build(data: &mut Value, routers: &Value, clients: &Value) {
    let native: BTreeSet<String> = clients["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(client_host)
        .collect();
    // A request count the tab already carries for a host (the app's, at
    // `both`, joined after it read) stays with that host's row.
    let requests = |host: &str| {
        data["routes"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|r| r["host"] == host)
            .map_or(Value::Null, |r| r["requests"].clone())
    };
    let mut rows: Vec<(Value, Vec<Value>)> = Vec::new();
    for r in routers.as_array().into_iter().flatten() {
        let Some(host) = r["host"].as_str() else {
            continue;
        };
        let at = match rows.iter().position(|(row, _)| row["host"] == host) {
            Some(at) => at,
            None => {
                let protection = if native.contains(host) {
                    "client"
                } else {
                    "app"
                };
                rows.push((
                    json!({
                        "host": host,
                        "remote": false,
                        "protection": protection,
                        "via": null,
                        "requests": requests(host),
                        "disabled": false,
                    }),
                    vec![],
                ));
                rows.len() - 1
            }
        };
        let (row, names) = &mut rows[at];
        if r["remote"] == true {
            row["remote"] = json!(true);
        }
        if let Some(name) = r["name"].as_str().filter(|n| !n.is_empty()) {
            names.push(json!(name));
        }
        if r["disabled"] == true {
            row["disabled"] = json!(true);
        }
        if let Some(oidc) = r["oidc"].as_str() {
            row["protection"] = json!("gate");
            row["via"] = json!(oidc.strip_suffix("@file").unwrap_or(oidc));
        }
    }
    let order = |p: &Value| match p.as_str() {
        Some("app") => 0,
        Some("gate") => 1,
        _ => 2,
    };
    // `localeCompare` on host names (lowercase letters, digits, `-`, `.`)
    // orders as their bytes do.
    rows.sort_by(|(a, _), (b, _)| {
        order(&a["protection"])
            .cmp(&order(&b["protection"]))
            .then_with(|| a["host"].as_str().cmp(&b["host"].as_str()))
    });
    let (routes, names): (Vec<Value>, Vec<Value>) = rows
        .into_iter()
        .map(|(row, n)| (row, Value::Array(n)))
        .unzip();
    data["routes"] = Value::Array(routes);
    // The private join keys go only where the tab still carries them: the
    // proxy's summary strips them once it has joined.
    if let Some(object) = data.as_object_mut() {
        if object.contains_key("routerNames") {
            object.insert("routerNames".into(), Value::Array(names));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_per_host_protected_and_ordered_as_the_app_does() {
        let routers = json!([
            {"name": "web@file", "host": "web.example", "remote": false, "oidc": null, "disabled": false},
            {"name": "web-cf@file", "host": "web.example", "remote": true, "oidc": "oidc-web@file", "disabled": false},
            {"name": "own@file", "host": "own.example", "remote": false, "oidc": null, "disabled": true},
            {"name": "", "host": "open.example", "remote": false, "oidc": null, "disabled": false},
            {"name": "x", "host": null}
        ]);
        let clients = json!({"data": [
            {"name": "own", "launchURL": "https://own.example/", "callbackURLs": ["https://own.example/cb"]},
            {"name": "app", "callbackURLs": ["app.immich:///oauth-callback"]}
        ]});
        let mut data =
            json!({"routes": [{"host": "web.example", "requests": 7}], "routerNames": []});
        build(&mut data, &routers, &clients);
        assert_eq!(
            data["routes"],
            json!([
                {"host": "open.example", "remote": false, "protection": "app", "via": null, "requests": null, "disabled": false},
                {"host": "web.example", "remote": true, "protection": "gate", "via": "oidc-web", "requests": 7, "disabled": false},
                {"host": "own.example", "remote": false, "protection": "client", "via": null, "requests": null, "disabled": true}
            ])
        );
        assert_eq!(
            data["routerNames"],
            json!([[], ["web@file", "web-cf@file"], ["own@file"]])
        );
        // Without the join keys (stripped already), none are added.
        let mut data = json!({"routes": []});
        build(&mut data, &routers, &Value::Null);
        assert!(data.get("routerNames").is_none());
        assert_eq!(
            data["routes"][1],
            json!({"host": "own.example", "remote": false, "protection": "app", "via": null, "requests": null, "disabled": true})
        );
    }

    #[test]
    fn a_client_host_is_its_url_s_host_name() {
        let host = |url: &str| client_host(&json!({"launchURL": url}));
        assert_eq!(
            host("https://Own.Example:8443/x?y#z").as_deref(),
            Some("own.example")
        );
        assert_eq!(
            host("https://user:pw@own.example/").as_deref(),
            Some("own.example")
        );
        assert_eq!(host("app.immich:///oauth-callback").as_deref(), Some(""));
        assert_eq!(host("not a url"), None);
        assert_eq!(
            client_host(&json!({"callbackURLs": ["https://cb.example/cb"]})).as_deref(),
            Some("cb.example")
        );
    }
}
