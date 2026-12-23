//! Dates that end (7.7): the domain, certificates, keys and tokens, with what
//! renews each and what stops if nothing does. Only what the box reads
//! already. A key nobody can date is named under `unknown`, never guessed at,
//! and no key's value is anywhere near this.
use super::deploy::site_state::TokenEnd;
use super::infrastructure::{self, Data as Infrastructure};
use super::operations::{ignored, output, Context, OpError, Reply};
use super::runs::{now, Owner, OwnerKind, Ownership};
use super::{feeds, mcp};
use daedalus_queries::release::wire::{Request, VendorQuery};
use daedalus_queries::summary::Summary;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, future::Future, path::Path, pin::Pin};

#[derive(Serialize, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct EndingList {
    pub checked_at: i64,
    /// The first to end first, then the unknown, then what never ends.
    pub dates: Vec<Ending>,
    /// Who else holds keys, of which nothing here knows whether they end.
    pub unknown: Vec<Owner>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Ending {
    pub kind: EndingKind,
    pub name: String,
    pub owner: Option<Owner>,
    pub ends: Ends,
    /// Seconds since 1970, when `ends` is `known`.
    pub ends_at: Option<i64>,
    /// Whether it is renewed without anybody, null when this cannot be seen.
    pub by_itself: Option<bool>,
    pub renews: String,
    pub stops: String,
    /// What cannot be known of it, or why its end was not read.
    pub note: Option<String>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum EndingKind {
    Domain,
    Certificate,
    /// A key or a token.
    Key,
    Vpn,
}
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Ends {
    Known,
    Unknown,
    Never,
}

impl Ending {
    fn new(kind: EndingKind, name: impl Into<String>, ends_at: Option<i64>) -> Self {
        Self {
            kind,
            name: name.into(),
            owner: None,
            ends: if ends_at.is_some() {
                Ends::Known
            } else {
                Ends::Unknown
            },
            ends_at,
            by_itself: None,
            renews: String::new(),
            stops: String::new(),
            note: None,
        }
    }
}

fn daedalus() -> Owner {
    Owner {
        kind: OwnerKind::Daedalus,
        id: "daedalus".into(),
        name: "Daedalus".into(),
    }
}
/// `a`, `a and b`, `a, b and c`.
fn and(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [a] => a.clone(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

/// `reply`: what the registry says (RDAP), its ages in seconds.
fn domain(name: &str, reply: Option<&Value>, now: i64) -> Ending {
    let left = reply.and_then(|r| r["expiresIn"].as_f64());
    let registrar = reply.and_then(|r| r["registrar"].as_str());
    Ending {
        owner: Some(daedalus()),
        renews: format!(
            "{}, when it is set to renew the domain and can charge for it.",
            registrar.unwrap_or("Its registrar")
        ),
        stops: format!(
            "Every address under {name}: the services away from home, their certificates and the mail."
        ),
        note: Some(
            match left {
                Some(_) => "Only the registrar knows whether it renews by itself.",
                None => "The registry did not say when it ends.",
            }
            .into(),
        ),
        ..Ending::new(EndingKind::Domain, name, left.map(|s| now + s as i64))
    }
}

/// `held`: each certificate the proxy holds, as (name, names, end).
fn certificates(held: &[(String, String, f64)], owner: Option<Owner>) -> Vec<Ending> {
    // The one it replaces stays beside it for a while: the last to end counts.
    let mut newest: BTreeMap<&str, f64> = BTreeMap::new();
    for (name, names, end) in held {
        let key = if names.is_empty() { name } else { names };
        let at = newest.entry(key).or_insert(*end);
        *at = at.max(*end);
    }
    let by = owner.as_ref().map_or("The proxy", |o| &o.name);
    newest
        .into_iter()
        .map(|(names, end)| Ending {
            by_itself: Some(true),
            renews: format!("{by} asks for a new one before it ends."),
            stops: "Browsers and apps refuse every address it covers.".into(),
            owner: owner.clone(),
            ..Ending::new(
                EndingKind::Certificate,
                names.replace(',', ", "),
                Some(end as i64),
            )
        })
        .collect()
}

/// One VPN exit, as the host's `publishing` export says it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Exit {
    container: String,
    subject: String,
    provider: String,
    key_expiry: String,
    exporter: String,
    tenants: Vec<String>,
}
fn vpn(exit: &Exit, own: Option<&Ownership>) -> Ending {
    let day = chrono::NaiveDate::parse_from_str(&exit.key_expiry, "%Y-%m-%d").ok();
    let at = day.and_then(|d| Some(d.and_hms_opt(0, 0, 0)?.and_utc().timestamp()));
    let mut through: Vec<String> = exit
        .tenants
        .iter()
        .filter(|t| **t != exit.exporter)
        .map(|t| match own.and_then(|o| o.container(t)) {
            // Several run for one service: each by its own name.
            Some(o) if o.kind == OwnerKind::App => o.name,
            _ => t.clone(),
        })
        .collect();
    through.dedup();
    Ending {
        owner: own.and_then(|o| o.container(&exit.container)),
        by_itself: Some(false),
        renews: format!(
            "You do: make a new key at {} and put it in the vault, with its new date.",
            exit.provider
        ),
        stops: match &through[..] {
            [] => "Nothing goes through it now.".into(),
            some => format!("The internet for {}. Nothing goes around it.", and(some)),
        },
        note: Some(format!(
            "This is the end of the key. When the {} plan ends, this server cannot see.",
            exit.provider
        )),
        ..Ending::new(EndingKind::Vpn, exit.subject.clone(), at)
    }
}

/// The accounts the box holds a credential for, each asked of its issuer.
fn accounts(
    infra: &Infrastructure,
    ends: &[(&str, TokenEnd)],
    own: Option<&Ownership>,
) -> Vec<Ending> {
    let named = |id: &String| match id.as_str() {
        "daedalus" => "Daedalus".into(),
        _ => own
            .and_then(|o| o.named(&format!("module:{id}")))
            .map_or_else(|| id.clone(), |o| o.name),
    };
    infra
        .accounts
        .iter()
        .map(|(id, account)| {
            let label = &account.label;
            let users: Vec<String> = account.users.iter().map(named).collect();
            let said = ends.iter().find(|(of, _)| of == id).map(|(_, end)| end);
            let row = Ending {
                owner: Some(daedalus()),
                by_itself: Some(false),
                renews: format!("You do: make a new one at {label} and replace it in Settings."),
                stops: match &users[..] {
                    [] => "Nothing uses it now.".into(),
                    some => format!("What {} can do at {label}.", and(some)),
                },
                ..Ending::new(EndingKind::Key, format!("{label} token"), None)
            };
            match said {
                Some(TokenEnd::Said(None)) => Ending {
                    ends: Ends::Never,
                    note: Some(format!("{label} says it has no end.")),
                    ..row
                },
                Some(TokenEnd::Said(Some(at))) => {
                    let at = chrono::DateTime::parse_from_rfc3339(at)
                        .ok()
                        .map(|t| t.timestamp());
                    Ending {
                        ends: if at.is_some() {
                            Ends::Known
                        } else {
                            Ends::Unknown
                        },
                        ends_at: at,
                        ..row
                    }
                }
                Some(TokenEnd::Unsaid(why)) => Ending {
                    note: Some(why.clone().map_or_else(
                        || format!("{label} was not asked: no token is held."),
                        |why| format!("{label} did not say when it ends: {why}"),
                    )),
                    ..row
                },
                // An App's key has no end; its short tokens are made from it.
                None if id == "github" => Ending {
                    name: "GitHub App key".into(),
                    ends: Ends::Never,
                    note: Some("The key of a GitHub App has no end.".into()),
                    ..row
                },
                None => Ending {
                    note: Some("Nothing here asks when it ends.".into()),
                    ..row
                },
            }
        })
        .collect()
}

/// The tokens Daedalus made for assistants and scripts, by their labels.
fn tokens(labels: Vec<String>) -> impl Iterator<Item = Ending> {
    labels.into_iter().map(|label| Ending {
        owner: Some(daedalus()),
        ends: Ends::Never,
        renews: "Nothing needs to: it works until you revoke it.".into(),
        stops: "What signs in with it, once revoked.".into(),
        ..Ending::new(
            EndingKind::Key,
            format!("Daedalus token \u{201c}{label}\u{201d}"),
            None,
        )
    })
}

/// The modules that hold keys, less those a row above already dates.
fn others(own: Option<&Ownership>, dates: &[Ending]) -> Vec<Owner> {
    own.into_iter()
        .flat_map(|o| o.keys.iter().filter_map(|k| o.named(k)))
        .filter(|o| {
            let dated = |d: &Ending| d.kind == EndingKind::Vpn && d.owner.as_ref() == Some(o);
            !dates.iter().any(dated)
        })
        .collect()
}

async fn registered(name: &str) -> Option<Value> {
    let socket = std::env::var_os("DAEDALUS_FEED_SOCKET")?;
    let query = VendorQuery::Registration {
        domain: name.into(),
        offset_minutes: 0,
    };
    feeds::ask(Path::new(&socket), &Request::Vendor(query)).await
}
async fn held() -> Option<Vec<(String, String, f64)>> {
    let said = mcp::ops::summary(Summary::new(mcp::ops::time()?)).await?;
    Some(
        said.certs()
            .map(|(name, names, end)| (name.into(), names.into(), end))
            .collect(),
    )
}

pub(super) async fn list(ctx: &Context) -> Result<EndingList, OpError> {
    let site = super::deploy::site().base_domain;
    let has_domain = site.contains('.');
    let (reply, certs, exits, infra, asked, made, own) = tokio::join!(
        async {
            if has_domain {
                registered(&site).await
            } else {
                None
            }
        },
        held(),
        async {
            let path = ctx.export.as_ref()?.join("publishing.json");
            feeds::snapshot(&path, Some(&[1.0]), |v| {
                serde_json::from_value::<Vec<Exit>>(v?.get("vpnEgress")?.clone()).ok()
            })
            .await
        },
        infrastructure::read(ctx),
        super::deploy::site_state::token_ends(),
        mcp::gate::list(),
        Ownership::read(ctx),
    );
    let now = now();
    let own = own.as_ref();
    let mut dates = vec![];
    if has_domain {
        dates.push(domain(&site, reply.as_ref(), now));
    }
    let infra = infra?;
    let proxy = infra
        .roles
        .get("ingress")
        .and_then(|r| r.provider.as_ref())
        .and_then(|id| own?.named(&format!("module:{id}")));
    match certs {
        Some(certs) => dates.extend(certificates(&certs, proxy)),
        // Without a proxy there is no certificate to miss.
        None if proxy.is_none() => {}
        None => dates.push(Ending {
            owner: proxy,
            note: Some("The metrics did not say when they end.".into()),
            stops: "Browsers and apps refuse the addresses they cover.".into(),
            renews: "The proxy asks for new ones before they end.".into(),
            by_itself: Some(true),
            ..Ending::new(EndingKind::Certificate, "Certificates", None)
        }),
    }
    dates.extend(exits.iter().flatten().map(|e| vpn(e, own)));
    dates.extend(accounts(&infra, &asked, own));
    let live = made.unwrap_or_default().into_iter();
    dates.extend(tokens(
        live.filter(|t| t.revoked_at.is_none())
            .map(|t| t.label)
            .collect(),
    ));
    dates.sort_by_key(|d| {
        let rank = match d.ends {
            Ends::Known => 0,
            Ends::Unknown => 1,
            Ends::Never => 2,
        };
        (rank, d.ends_at, d.name.clone())
    });
    Ok(EndingList {
        checked_at: now,
        unknown: others(own, &dates),
        dates,
    })
}

pub(super) fn list_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(async move {
        ignored(input);
        output(&list(ctx).await?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::web::runs::tests::ownership;
    use serde_json::json;

    #[test]
    fn a_domain_says_what_only_its_registrar_knows() {
        let reply = json!({"registrar": "Example Names", "expiresIn": 86400.5});
        let row = domain("example.org", Some(&reply), 1_000);
        assert_eq!((row.ends, row.ends_at), (Ends::Known, Some(87_400)));
        assert_eq!(row.by_itself, None);
        assert!(row.renews.starts_with("Example Names, when"));
        for unread in [None, Some(&json!({"registrar": null, "expiresIn": null}))] {
            let row = domain("example.org", unread, 1_000);
            assert_eq!((row.ends, row.ends_at), (Ends::Unknown, None));
            assert!(row.renews.starts_with("Its registrar"));
        }
    }

    #[test]
    fn the_certificate_that_replaces_another_is_the_one_shown() {
        let held = [
            (
                "*.example.org".into(),
                "*.example.org,example.org".into(),
                50.,
            ),
            (
                "*.example.org".into(),
                "*.example.org,example.org".into(),
                90.,
            ),
            ("alone".into(), String::new(), 70.),
        ];
        let rows = certificates(&held, ownership().named("module:web"));
        let said: Vec<_> = rows.iter().map(|r| (&*r.name, r.ends_at)).collect();
        assert_eq!(
            said,
            [
                ("*.example.org, example.org", Some(90)),
                ("alone", Some(70))
            ]
        );
        assert_eq!(rows[0].renews, "Web asks for a new one before it ends.");
    }

    #[test]
    fn a_vpn_key_names_what_loses_the_internet() {
        let exit: Exit = serde_json::from_value(json!({
            "container": "chat", "subject": "Away", "provider": "Example VPN", "job": "x",
            "keyExpiry": "2027-01-02", "exporter": "chat-exporter",
            "tenants": ["web", "app-notes", "chat-exporter"],
        }))
        .unwrap();
        let own = ownership();
        let row = vpn(&exit, Some(&own));
        assert_eq!(row.ends_at, Some(1_798_848_000));
        assert_eq!(
            row.stops,
            "The internet for web and notes. Nothing goes around it."
        );
        // Its owner's keys are dated now; the other module's are not.
        let left = others(Some(&own), &[row]);
        assert_eq!(left.iter().map(|o| &*o.id).collect::<Vec<_>>(), ["web"]);
    }

    #[test]
    fn a_token_ends_as_its_issuer_says() {
        let infra: Infrastructure = serde_json::from_value(json!({
        "roles": {}, "modules": {}, "accounts": {
            "cloudflare": {"label": "Cloudflare", "settings": null, "users": ["daedalus", "web"]},
            "github": {"label": "GitHub", "settings": null, "users": []},
            "other": {"label": "Other", "settings": null, "users": []},
            "vercel": {"label": "Vercel", "settings": null, "users": []},
        }}))
        .unwrap();
        let of = |cloudflare, vercel| {
            let ends = [("cloudflare", cloudflare), ("vercel", vercel)];
            accounts(&infra, &ends, Some(&ownership()))
        };
        let rows = of(
            TokenEnd::Said(None),
            TokenEnd::Said(Some("2027-01-02T00:00:00.000Z".into())),
        );
        let ends: Vec<_> = rows.iter().map(|r| (&*r.name, r.ends)).collect();
        assert_eq!(
            ends,
            [
                ("Cloudflare token", Ends::Never),
                ("GitHub App key", Ends::Never),
                ("Other token", Ends::Unknown),
                ("Vercel token", Ends::Known),
            ]
        );
        assert_eq!(rows[0].stops, "What Daedalus and Web can do at Cloudflare.");
        assert_eq!(rows[3].ends_at, Some(1_798_848_000));
        let refused = &of(
            TokenEnd::Unsaid(Some("expired".into())),
            TokenEnd::Unsaid(None),
        )[0];
        assert_eq!(refused.ends, Ends::Unknown);
        assert!(refused.note.as_ref().unwrap().ends_with("ends: expired"));
    }
}
