//! What a loader is handed beside its calls (`Ctx`, `PageMeta`): the module
//! switches (`ctx.modules`), the faces export (`frontedBy`), the pins and
//! labels (`imageTag`, `imageVersion`, `imageFreshness`), the env nix hands
//! the app (`ctx.env`), the web apps' hostnames (`ctx.hosts.base`) and the
//! host snapshot (`hostFacts`). Node keeps the snapshots a minute; these are
//! read on each request.
use super::super::feeds::{self, Images, Labels};
use super::super::operations::Context;
use super::super::reports::{decode, Fallback, J, S};
use super::{o, s, Selected, NULL};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub(in crate::service::web) struct Facts {
    pub(super) ctx: Context,
    pub(super) export: Option<PathBuf>,
    pub(super) selected: Selected,
    modules: BTreeMap<String, bool>,
    faces: Option<Vec<u8>>,
    images: Images,
    labels: BTreeMap<String, Labels>,
    /// The labels file whole (`releaseSourceFor` reads its sources).
    pub(super) labels_doc: Option<Value>,
}

impl Facts {
    pub(super) async fn read(ctx: &Context, selected: Selected) -> Self {
        let export = ctx.export.clone();
        let modules = match &export {
            Some(dir) => {
                feeds::snapshot(&dir.join("modules.json"), None, |v| {
                    v?.as_object()?
                        .iter()
                        .map(|(k, v)| Some((k.clone(), v.as_bool()?)))
                        .collect::<Option<BTreeMap<_, _>>>()
                })
                .await
            }
            None => None,
        }
        .unwrap_or_default();
        let faces = super::super::tabs::read_faces(ctx).await.ok();
        let images = match &export {
            Some(dir) => {
                feeds::snapshot(&dir.join("images.json"), Some(&[2.0]), feeds::decode_images).await
            }
            None => None,
        }
        .unwrap_or_default();
        let labels = match &ctx.labels {
            Some(path) => feeds::snapshot(path, None, feeds::decode_labels).await,
            None => None,
        }
        .unwrap_or_default();
        let labels_doc = match &ctx.labels {
            Some(path) => feeds::snapshot(path, None, |v| v.cloned()).await,
            None => None,
        };
        Self {
            ctx: ctx.clone(),
            export,
            selected,
            modules,
            faces,
            images,
            labels,
            labels_doc,
        }
    }

    /// A fixed set of facts, for the tests.
    #[cfg(test)]
    pub(super) fn fixed(
        modules: &[(&str, bool)],
        tags: &[(&str, &str)],
        faces: Option<Vec<u8>>,
        selected: Selected,
    ) -> Self {
        Self {
            ctx: Context {
                export: None,
                zoneinfo: "/etc/zoneinfo".into(),
                labels: None,
                feeds: None,
                bridge_status: None,
                matrix_status: None,
            },
            export: None,
            selected,
            modules: modules.iter().map(|(k, v)| ((*k).into(), *v)).collect(),
            faces,
            images: Images {
                tags: tags
                    .iter()
                    .map(|(k, v)| ((*k).into(), (*v).into()))
                    .collect(),
                manual: BTreeMap::new(),
            },
            labels: BTreeMap::new(),
            labels_doc: None,
        }
    }

    /// `ctx.modules.state(id) === 'on'`.
    pub(super) fn on(&self, module: &str) -> bool {
        self.modules.get(module) == Some(&true)
    }
    /// `frontedBy`: none where the export is missing or unreadable.
    pub(super) fn fronted_by(&self, category: &str, tab: &str) -> Vec<String> {
        self.faces
            .as_deref()
            .map(|bytes| super::super::tabs::fronted_by(bytes, category, tab))
            .unwrap_or_default()
    }
    /// `ctx.env(name) || null`: the value nix hands the app, which the
    /// controller gets as `DAEDALUS_<name>` (`*_VERSION`, `*_REV`).
    pub(super) fn env(&self, name: &str) -> Option<String> {
        std::env::var(format!("DAEDALUS_{name}"))
            .ok()
            .filter(|v| !v.is_empty())
    }
    pub(super) fn env_j(&self, name: &str) -> J {
        self.env(name).map_or(NULL, |v| s(&v))
    }
    /// `imageTag(container)`.
    pub(super) fn image_tag(&self, container: &str) -> Option<String> {
        feeds::as_version(self.images.tags.get(container).map(String::as_str))
    }
    pub(super) fn image_tag_j(&self, container: &str) -> J {
        self.image_tag(container).map_or(NULL, |v| s(&v))
    }
    /// `imageVersion(container)`: `{ version, source, revision }`.
    pub(super) fn image_version(&self, container: &str) -> J {
        let (version, revision) = feeds::image_version(&self.images, &self.labels, container);
        let label = self.labels.get(container);
        let source = if self.image_tag(container).is_some() {
            "pin"
        } else if feeds::as_version(label.and_then(|l| l.version.as_deref())).is_some() {
            "label"
        } else if feeds::as_version(label.and_then(|l| l.config_version.as_deref())).is_some() {
            "config"
        } else {
            "unknown"
        };
        o(vec![
            ("version", version.as_deref().map_or(NULL, s)),
            ("source", s(source)),
            ("revision", revision.as_deref().map_or(NULL, s)),
        ])
    }
    /// `imageFreshness(container)`: the probe's row reconciled against the
    /// pin, or null.
    pub(super) fn freshness(&self, container: &str) -> J {
        let text = super::super::deploy::builder::freshness_of(container);
        super::super::reports::parse(&text).unwrap_or(J::Null)
    }
    /// `ctx.hosts.base(app)`.
    pub(super) async fn base(&self, app: &str) -> String {
        super::super::site::doors::base(self.export.as_deref(), app).await
    }
    /// `hostFacts()`: the host snapshot decoded whole, or `NO_FACTS`.
    pub(super) async fn host_facts(&self) -> J {
        let path = std::env::var_os("DAEDALUS_CONTROLLER_HOST_FACTS").map(PathBuf::from);
        let decoded = match path {
            Some(p) => {
                feeds::snapshot(&p, None, |v: Option<&Value>| {
                    super::super::nodes::head::facts_of(v)
                })
                .await
            }
            None => None,
        };
        let facts = decoded.unwrap_or_else(no_facts);
        // A snapshot without `hardware` decodes it as null: `NO_HARDWARE`.
        match super::field(&facts, "hardware") {
            Some(J::Null) | None => super::with(facts, "hardware", no_hardware()),
            _ => facts,
        }
    }
}

/// One VPN exit as `vpnEgress` decodes it (lib/contract/vpn-egress.ts): what
/// `tunnelOf` reads of it.
#[derive(Clone)]
pub(super) struct Exit {
    pub(super) container: String,
    pub(super) job: String,
    pub(super) port_forwarding: bool,
    pub(super) tenants: Vec<String>,
}
impl Facts {
    /// `publishingFacts().vpnEgress`: none where the file does not decode.
    pub(super) async fn vpn_egress(&self) -> Vec<Exit> {
        let Some(dir) = self.export.as_deref() else {
            return vec![];
        };
        feeds::snapshot(&dir.join("publishing.json"), Some(&[1.0]), |v| {
            let v = v?;
            super::super::site::doors::web_app_hostnames(v)?;
            let rows = match v.get("vpnEgress") {
                None => return Some(vec![]),
                Some(rows) => rows.as_array()?,
            };
            rows.iter()
                .map(|r| {
                    let text = |k: &str| r.get(k).and_then(Value::as_str).map(str::to_owned);
                    Some(Exit {
                        container: text("container")?,
                        job: text("job")?,
                        port_forwarding: r
                            .get("portForwarding")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        tenants: r
                            .get("tenants")
                            .and_then(Value::as_array)
                            .map(|t| {
                                t.iter()
                                    .filter_map(Value::as_str)
                                    .map(str::to_owned)
                                    .collect()
                            })
                            .unwrap_or_default(),
                    })
                })
                .collect()
        })
        .await
        .unwrap_or_default()
    }
    /// `tabTunnel`: the one exit the tab's switched-on modules' containers
    /// ride, from `moduleSwitches` and the publishing export.
    pub(super) async fn tab_tunnel(
        &self,
        nix: &[&str],
    ) -> Result<Option<Exit>, super::super::operations::OpError> {
        let containers: Vec<String> = super::super::site::switches::containers(&self.ctx)
            .await?
            .into_iter()
            .filter(|(id, _)| nix.contains(&id.as_str()) && self.on(id))
            .flat_map(|(_, c)| c)
            .collect();
        if containers.is_empty() {
            return Ok(None);
        }
        Ok(tunnel_of(&self.vpn_egress().await, &containers))
    }
    /// `declaredSsoClients()`: whether the export read, and how many clients.
    pub(super) async fn declared_sso(&self) -> (bool, usize) {
        let Some(dir) = self.export.as_deref() else {
            return (false, 0);
        };
        feeds::snapshot(&dir.join("sso.json"), Some(&[1.0]), |v| {
            let o = v?.as_object()?;
            match o.get("clients") {
                None => Some(0),
                Some(c) => {
                    let c = c.as_array()?;
                    c.iter()
                        .all(|x| {
                            x.get("id").is_some_and(Value::is_string)
                                && x.get("displayName").is_some_and(Value::is_string)
                        })
                        .then_some(c.len())
                }
            }
        })
        .await
        .map_or((false, 0), |n| (true, n))
    }
}
/// `{ smartd, zed }` absent: `NO_NOTIFIERS`.
const NB: S = S::Optional(&S::Nullable(&S::Bool), Fallback::Null);
/// `mailIdentity` (host/contract/domains/site.ts).
const MAIL: S = S::Obj(&[
    ("sender", S::Optional(&S::Str, Fallback::Empty)),
    ("alertTo", S::Optional(&S::Str, Fallback::Empty)),
    ("smtpHost", S::Optional(&S::Str, Fallback::Empty)),
    (
        "smtpPort",
        S::Optional(&S::Nullable(&S::Num), Fallback::Null),
    ),
    ("tls", NB),
    ("starttls", NB),
    (
        "trustFile",
        S::Optional(&S::Nullable(&S::Str), Fallback::Null),
    ),
    ("auth", NB),
    ("user", S::Optional(&S::Nullable(&S::Str), Fallback::Null)),
    ("notifiers", S::Obj(&[("smartd", NB), ("zed", NB)])),
]);
/// `siteMail()`: the export's mail identity, null while the export is
/// missing, does not decode, or names no sender (as mcp/ops.rs reads it).
fn mail_of(v: Option<&Value>) -> Option<J> {
    feeds::decode_site(v)?;
    let raw = v?.get("mail")?;
    let mut mail = super::super::reports::parse(&raw.to_string())?;
    if let (J::Obj(fields), None) = (&mut mail, raw.get("notifiers")) {
        fields.push(("notifiers".encode_utf16().collect(), J::Obj(vec![])));
    }
    let mail = decode(&MAIL, Some(&mail), "").ok()?;
    super::text(super::field(&mail, "sender"))
        .is_some_and(|s| !s.is_empty())
        .then_some(mail)
}
impl Facts {
    pub(super) async fn site_mail(&self) -> J {
        match self.export.as_deref() {
            Some(dir) => feeds::snapshot(&dir.join("site.json"), Some(&[1.0]), mail_of)
                .await
                .unwrap_or(J::Null),
            None => J::Null,
        }
    }
    /// `monitoredJobsList()`: `(unit, email, slug)`, none where the export
    /// does not decode.
    pub(super) async fn monitored_jobs(&self) -> Vec<(String, bool, Option<String>)> {
        let Some(dir) = self.export.as_deref() else {
            return vec![];
        };
        feeds::snapshot(&dir.join("jobs.json"), Some(&[1.0]), |v| {
            let o = v?.as_object()?;
            let Some(rows) = o.get("monitoredJobs") else {
                return Some(vec![]);
            };
            rows.as_array()?
                .iter()
                .map(|r| {
                    let slug = match r.get("slug") {
                        None | Some(Value::Null) => None,
                        Some(Value::String(s)) => Some(s.clone()),
                        Some(_) => return None,
                    };
                    Some((
                        r.get("unit")?.as_str()?.to_owned(),
                        r.get("email")?.as_bool()?,
                        slug,
                    ))
                })
                .collect()
        })
        .await
        .unwrap_or_default()
    }
}

/// `tunnelOf(exits, containers)`: the exit, when exactly one carries them.
pub(super) fn tunnel_of(exits: &[Exit], containers: &[String]) -> Option<Exit> {
    let matches: Vec<&Exit> = exits
        .iter()
        .filter(|e| e.tenants.iter().any(|t| containers.contains(t)))
        .collect();
    match matches.as_slice() {
        [one] => Some((*one).clone()),
        _ => None,
    }
}

/// `NO_HARDWARE` (lib/dashboard/host-facts.ts).
pub(super) fn no_hardware() -> J {
    o(vec![
        (
            "board",
            o(vec![
                ("vendor", NULL),
                ("model", NULL),
                ("version", NULL),
                (
                    "bios",
                    o(vec![("vendor", NULL), ("version", NULL), ("date", NULL)]),
                ),
            ]),
        ),
        ("chassis", o(vec![("vendor", NULL)])),
        (
            "cpu",
            o(vec![
                ("model", NULL),
                ("socket", NULL),
                ("cores", NULL),
                ("threads", NULL),
                ("maxMhz", NULL),
            ]),
        ),
        (
            "memory",
            o(vec![
                ("slots", NULL),
                ("maxCapacityGb", NULL),
                ("populated", NULL),
                ("totalGb", NULL),
                ("modules", J::Arr(vec![])),
            ]),
        ),
    ])
}
/// `NO_FACTS`.
fn no_facts() -> J {
    let empty = || J::Arr(vec![]);
    o(vec![
        ("disks", empty()),
        ("pools", empty()),
        ("datasets", empty()),
        ("replication", empty()),
        ("generations", empty()),
        ("kernel", NULL),
        ("hardware", no_hardware()),
        ("failedUnits", empty()),
        ("jobs", empty()),
    ])
}

impl Facts {
    /// One export file's payload, whole (`readSnapshot` without its decoder):
    /// the caller checks the shape its loader decodes.
    pub(super) async fn export_value(&self, file: &str, accept: &[f64]) -> Option<Value> {
        let dir = self.export.as_deref()?;
        feeds::snapshot(&dir.join(file), Some(accept), |v| v.cloned()).await
    }
    /// `publishingFacts()`: the export when it decodes, else none (`EMPTY`).
    pub(super) async fn publishing(&self) -> Option<Value> {
        self.export_value("publishing.json", &[1.0])
            .await
            .filter(|v| super::super::site::doors::web_app_hostnames(v).is_some())
    }
    /// `publishing.webApps[app]?.hostname`.
    pub(super) async fn web_app_host(&self, app: &str) -> Option<String> {
        let p = self.publishing().await?;
        super::super::site::doors::web_app_hostnames(&p)?
            .into_iter()
            .find(|(name, _)| name == app)
            .map(|(_, host)| host)
    }
    /// `webApps[app] === undefined ? null : https://<hostname>`.
    pub(super) async fn web_app_url(&self, app: &str) -> J {
        self.web_app_host(app)
            .await
            .map_or(NULL, |h| s(&format!("https://{h}")))
    }
    /// `siteIdentity().data`: the export when it decodes, else none (`NO_SITE`).
    pub(super) async fn site(&self) -> Option<Value> {
        self.export_value("site.json", &[1.0])
            .await
            .filter(|v| feeds::decode_site(Some(v)).is_some())
    }
    /// `lanIp()`.
    pub(super) async fn lan_ip(&self) -> String {
        self.site()
            .await
            .and_then(|v| v.get("lanIp").and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_default()
    }
    /// `gatewayIp()`.
    pub(super) async fn gateway_ip(&self) -> Option<String> {
        self.site().await.and_then(|v| {
            v.get("network")?
                .get("gateway")?
                .as_str()
                .map(str::to_owned)
        })
    }
    /// `ctx.site.baseDomain`: the env nix binds, else `localhost` (`siteFrom`).
    pub(super) fn base_domain(&self) -> String {
        self.env("BASE_DOMAIN")
            .unwrap_or_else(|| "localhost".into())
    }
    /// `networkFacts()`: the export when it decodes, else none (`EMPTY`).
    pub(super) async fn network(&self) -> Option<Value> {
        self.export_value("network.json", &[1.0])
            .await
            .filter(network_decodes)
    }
}

/// `network.json`'s shape (host/contract/domains/network.ts).
fn network_decodes(v: &Value) -> bool {
    let Some(o) = v.as_object() else { return false };
    let opt = |k: &str, f: &dyn Fn(&Value) -> bool| o.get(k).is_none_or(f);
    let strs = |v: &Value| v.as_array().is_some_and(|a| a.iter().all(Value::is_string));
    let host = |h: &Value| {
        h.get("ip").is_some_and(Value::is_string)
            && h.get("host").is_some_and(Value::is_string)
            && h.is_object()
    };
    let dhcp = |d: &Value| {
        let Some(d) = d.as_object() else { return false };
        d.get("active").is_none_or(Value::is_boolean)
            && ["router", "start", "end", "leaseTime"]
                .iter()
                .all(|k| d.get(*k).is_none_or(Value::is_string))
    };
    opt("lanDomain", &Value::is_string)
        && opt("lanHosts", &|v| {
            v.as_array().is_some_and(|a| a.iter().all(host))
        })
        && opt("dnsUpstreams", &strs)
        && opt("dhcp", &dhcp)
}

impl Facts {
    /// An export's payload in the file's own key order (`JSON.parse`), when
    /// `accept` takes its envelope and `valid` its data (`readSnapshot`).
    pub(super) async fn export_ordered(
        &self,
        file: &str,
        accept: &[f64],
        valid: impl Fn(Option<&Value>) -> bool,
    ) -> Option<J> {
        let path = self.export.as_deref()?.join(file);
        feeds::snapshot(&path, Some(accept), |v| valid(v).then_some(())).await?;
        let bytes = tokio::fs::read(&path).await.ok()?;
        let doc = super::super::reports::parse(&String::from_utf8_lossy(&bytes))?;
        match super::field(&doc, "daedalusExport") {
            Some(_) => super::field(&doc, "data").cloned(),
            None => Some(doc),
        }
    }
}
