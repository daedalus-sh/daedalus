//! A module's switch and where its hostnames answer (wave 6.5.6): the app's
//! core/site/switches.ts and keys-in-force.ts `movedWeb`/`movedFiles`, read
//! from the controller's draft.
//!
//! The switch is `fleet.modules.<id>.enable`; the draft says what the next
//! Apply writes. What this file adds is the judgement nix cannot make before
//! an Apply: which ids exist on this box (the `modules.json` export), which
//! may never be switched off and why (`switches.json`), what a switch takes
//! with it (its containers: the pinned one named after it, `images.json`,
//! and the log-stack registry; its hostnames: the webApps those containers
//! serve, `publishing.json`). Under the controller's writer of the module
//! keys (`apply.json` `modules.writer = "core"`) what is committed for a
//! hostname is what modules.json and network.json hold.
//!
//! Each export is read as the app reads it: one that is missing or does not
//! decode is its empty fallback, never an error.
use super::{actor, api, identity, jobj, jstr, not_ok, raw_j, save, site_dir, Boxed};
use crate::service::web::operations::{Context, OpError};
use crate::service::web::reports::J;
use daedalus_deploy::offbox::locale_compare;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// `structuralWhy`: a module's own sentence, or the one for a module with none.
const STRUCTURAL: &str = "your home cannot do without it";

/// A hostname's override: `{ label, public }`, each null for the host's word.
#[derive(Clone, Debug, Default, PartialEq)]
struct Override {
    label: Option<String>,
    public: Option<bool>,
}
impl Override {
    fn j(&self) -> J {
        jobj(vec![
            ("label", self.label.as_deref().map_or(J::Null, jstr)),
            ("public", self.public.map_or(J::Null, J::Bool)),
        ])
    }
    /// The draft's entry as the site decoder reads it (a field it does not
    /// carry is null).
    fn of(v: &Value) -> Self {
        Self {
            label: v.get("label").and_then(Value::as_str).map(str::to_owned),
            public: v.get("public").and_then(Value::as_bool),
        }
    }
    fn value(&self) -> Value {
        serde_json::json!({ "label": self.label, "public": self.public })
    }
}

#[derive(Clone, Debug)]
struct WebApp {
    hostname: String,
    service_name: Option<String>,
    expose_remotely: bool,
    aliases: Vec<String>,
}

/// The four exports, as decoded.
#[derive(Default)]
struct Exports {
    running: BTreeMap<String, bool>,
    structural: BTreeSet<String>,
    why: BTreeMap<String, String>,
    stacks: BTreeMap<String, Vec<String>>,
    web_apps: BTreeMap<String, WebApp>,
    taken: Vec<String>,
    reserved: BTreeMap<String, String>,
    pins: BTreeSet<String>,
}

fn strings(v: Option<&Value>) -> Option<Vec<String>> {
    match v {
        None => Some(Vec::new()),
        Some(v) => v
            .as_array()?
            .iter()
            .map(|s| s.as_str().map(str::to_owned))
            .collect(),
    }
}
fn record<T>(v: Option<&Value>, each: impl Fn(&Value) -> Option<T>) -> Option<BTreeMap<String, T>> {
    match v {
        None => Some(BTreeMap::new()),
        Some(v) => v
            .as_object()?
            .iter()
            .map(|(k, x)| Some((k.clone(), each(x)?)))
            .collect(),
    }
}

pub(super) fn decode_running(v: Option<&Value>) -> Option<BTreeMap<String, bool>> {
    record(Some(v?), Value::as_bool)
}
type Switches = (
    BTreeSet<String>,
    BTreeMap<String, String>,
    BTreeMap<String, Vec<String>>,
);
fn decode_switches(v: Option<&Value>) -> Option<Switches> {
    let v = v?;
    v.as_object()?;
    let structural = strings(v.get("structural"))?.into_iter().collect();
    let why = record(v.get("why"), |s| s.as_str().map(str::to_owned))?;
    let stacks = record(v.get("stacks"), |a| strings(Some(a)))?;
    Some((structural, why, stacks))
}
type Publishing = (
    BTreeMap<String, WebApp>,
    Vec<String>,
    BTreeMap<String, String>,
);
fn decode_publishing(v: Option<&Value>) -> Option<Publishing> {
    let v = v?;
    v.as_object()?;
    let web_apps = record(v.get("webApps"), |w| {
        w.as_object()?;
        Some(WebApp {
            hostname: w.get("hostname")?.as_str()?.to_owned(),
            service_name: match w.get("serviceName") {
                None | Some(Value::Null) => None,
                Some(s) => Some(s.as_str()?.to_owned()),
            },
            expose_remotely: match w.get("exposeRemotely") {
                None => false,
                Some(b) => b.as_bool()?,
            },
            aliases: strings(w.get("aliases"))?,
        })
    })?;
    let taken = strings(v.get("takenHostnames"))?;
    let reserved = record(v.get("reservedLabels"), |s| s.as_str().map(str::to_owned))?;
    Some((web_apps, taken, reserved))
}
fn decode_pins(v: Option<&Value>) -> Option<BTreeSet<String>> {
    let v = v?;
    v.as_object()?;
    let pins = record(v.get("pins"), |p| p.as_object().map(|_| ()))?;
    Some(pins.into_keys().collect())
}

async fn exports(ctx: &Context) -> Exports {
    let Some(dir) = ctx.export.as_deref() else {
        return Exports::default();
    };
    let [m, s, p, i] = [
        "modules.json",
        "switches.json",
        "publishing.json",
        "images.json",
    ]
    .map(|name| dir.join(name));
    let (running, switches, publishing, pins) = tokio::join!(
        crate::service::web::feeds::snapshot(&m, None, decode_running),
        crate::service::web::feeds::snapshot(&s, None, decode_switches),
        crate::service::web::feeds::snapshot(&p, None, decode_publishing),
        crate::service::web::feeds::snapshot(&i, None, decode_pins),
    );
    let (structural, why, stacks) = switches.unwrap_or_default();
    let (web_apps, taken, reserved) = publishing.unwrap_or_default();
    Exports {
        running: running.unwrap_or_default(),
        structural,
        why,
        stacks,
        web_apps,
        taken,
        reserved,
        pins: pins.unwrap_or_default(),
    }
}

/// `movedFiles`: modules.json and the committed network.json, each parsed
/// (null when absent or not JSON).
fn moved_files(site: &Path) -> (Value, Value) {
    let parse = |name: &str| {
        std::fs::read(site.join(name))
            .ok()
            .and_then(|b| serde_json::from_str(&String::from_utf8_lossy(&b)).ok())
            .unwrap_or(Value::Null)
    };
    (parse("modules.json"), parse("network.json"))
}

/// `movedWeb`: a hostname's label in modules.json, its reach in network.json.
fn moved_web(modules: &Value, network: &Value, name: &str) -> Override {
    let label = modules
        .get("modules")
        .filter(|m| m.is_object())
        .and_then(|m| m.get(name))
        .and_then(|e| e.get("settings"))
        .filter(|s| s.is_object())
        .and_then(|s| s.get("label"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let reach = network
        .get("overrides")
        .filter(|o| o.is_object())
        .and_then(|o| o.get("http"))
        .filter(|h| h.is_object())
        .and_then(|h| h.get(name))
        .filter(|r| r.is_object())
        .and_then(|r| r.get("reach"))
        .and_then(Value::as_str);
    Override {
        label,
        public: match reach {
            Some("public") => Some(true),
            Some("home") => Some(false),
            _ => None,
        },
    }
}

struct Web {
    name: String,
    hostname: String,
    label: String,
    public: bool,
    aliases: Vec<String>,
    committed: Override,
    desired: Override,
}
struct Switch {
    id: String,
    running: bool,
    desired: bool,
    switched: bool,
    structural: bool,
    why: Option<String>,
    containers: Vec<String>,
    web: Vec<Web>,
    /// Where it opens instead, for one that has no hostname of its own.
    opens: Option<String>,
}
impl Switch {
    fn j(&self) -> J {
        let strs = |v: &[String]| J::Arr(v.iter().map(|s| jstr(s)).collect());
        let mut fields = vec![
            ("id", jstr(&self.id)),
            ("running", J::Bool(self.running)),
            ("desired", J::Bool(self.desired)),
            ("switched", J::Bool(self.switched)),
            ("structural", J::Bool(self.structural)),
        ];
        // `why: undefined` is no member at all.
        if let Some(why) = &self.why {
            fields.push(("why", jstr(why)));
        }
        let hostnames: Vec<String> = self
            .web
            .iter()
            .flat_map(|w| std::iter::once(w.hostname.clone()).chain(w.aliases.iter().cloned()))
            .collect();
        fields.push(("containers", strs(&self.containers)));
        fields.push(("hostnames", strs(&hostnames)));
        fields.push((
            "web",
            J::Arr(
                self.web
                    .iter()
                    .map(|w| {
                        jobj(vec![
                            ("name", jstr(&w.name)),
                            ("hostname", jstr(&w.hostname)),
                            ("label", jstr(&w.label)),
                            ("public", J::Bool(w.public)),
                            ("aliases", strs(&w.aliases)),
                            ("committed", w.committed.j()),
                            ("desired", w.desired.j()),
                        ])
                    })
                    .collect(),
            ),
        ));
        if let Some(opens) = &self.opens {
            fields.push(("opens", jstr(opens)));
        }
        jobj(fields)
    }
}

/// `labelOf`: the label under the base domain, or the whole hostname.
fn label_of(hostname: &str, domain: &str) -> String {
    hostname
        .strip_suffix(&format!(".{domain}"))
        .unwrap_or(hostname)
        .to_owned()
}

fn modules_member<'a>(doc: Option<&'a Value>, key: &str) -> Option<&'a Map<String, Value>> {
    doc?.get("modules")?.get(key)?.as_object()
}

/// `moduleSwitches`: every switch the box declares, in `localeCompare` order.
fn switches(
    ex: &Exports,
    desired: &Value,
    (modules, network): &(Value, Value),
    domain: &str,
) -> Vec<Switch> {
    let empty = Map::new();
    let enabled = modules_member(Some(desired), "enabled").unwrap_or(&empty);
    let desired_web = modules_member(Some(desired), "web").unwrap_or(&empty);
    let mut ids: Vec<(&String, &bool)> = ex.running.iter().collect();
    ids.sort_by(|(a, _), (b, _)| locale_compare(a, b));
    ids.into_iter()
        .map(|(id, &on)| {
            let mut containers: Vec<String> = Vec::new();
            let own = ex.pins.contains(id).then(|| id.clone());
            for c in own
                .into_iter()
                .chain(ex.stacks.get(id).cloned().unwrap_or_default())
            {
                if !containers.contains(&c) {
                    containers.push(c);
                }
            }
            // `webAppsOf`: by its containers, and by name for those that dial a URL.
            let web = ex
                .web_apps
                .iter()
                .filter(|(name, w)| {
                    *name == id
                        || w.service_name
                            .as_ref()
                            .is_some_and(|s| containers.contains(s) || s == id)
                })
                .map(|(name, w)| {
                    let in_files = moved_web(modules, network, name);
                    Web {
                        name: name.clone(),
                        hostname: w.hostname.clone(),
                        label: label_of(&w.hostname, domain),
                        public: w.expose_remotely,
                        aliases: w.aliases.clone(),
                        committed: in_files.clone(),
                        desired: desired_web.get(name).map(Override::of).unwrap_or(in_files),
                    }
                })
                .collect();
            Switch {
                id: id.clone(),
                running: on,
                desired: enabled.get(id).and_then(Value::as_bool).unwrap_or(on),
                switched: enabled.contains_key(id),
                structural: ex.structural.contains(id),
                why: ex.why.get(id).cloned(),
                containers,
                web,
                opens: crate::service::web::own_home::server::opens(id),
            }
        })
        .collect()
}

/// Everything `switches` needs, read once.
struct Read {
    ex: Exports,
    edit: crate::controller::api::apply::site_edit::SiteEdit,
    moved: (Value, Value),
    domain: String,
}
async fn read(ctx: &Context) -> Result<Read, OpError> {
    let ex = exports(ctx).await;
    let edit = api(|a| a.site_edit()).await?.map_err(|_| OpError::Failed)?;
    let moved = site_dir().map_or((Value::Null, Value::Null), |dir| moved_files(&dir));
    Ok(Read {
        ex,
        edit,
        moved,
        domain: identity(|n| std::env::var(n).ok()).base_domain,
    })
}
impl Read {
    fn all(&self) -> Vec<Switch> {
        switches(&self.ex, &self.edit.desired, &self.moved, &self.domain)
    }
}

/// Each switch's id and containers, as `moduleSwitches(ctx)` lists them: what
/// a module board's tab reads (web/boards).
pub(in crate::service::web) async fn containers(
    ctx: &Context,
) -> Result<Vec<(String, Vec<String>)>, OpError> {
    Ok(read(ctx)
        .await?
        .all()
        .into_iter()
        .map(|m| (m.id, m.containers))
        .collect())
}

/// Whether the next apply adds this module at the server.
pub(in crate::service::web) async fn wanted(ctx: &Context, id: &str) -> Result<bool, OpError> {
    let all = read(ctx).await?.all();
    Ok(all.iter().any(|m| m.id == id && m.desired && !m.running))
}

/// `modules.module_switches` (`fetchModuleSwitches`).
pub(in crate::service::web) fn module_switches_entry(ctx: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        crate::service::web::operations::ignored(input);
        let r = read(ctx).await?;
        raw_j(&J::Arr(r.all().iter().map(Switch::j).collect()))
    })
}

/// `modules.module_switch` (`fetchModuleSwitchFn`): `{ ids: string[] }`, the
/// switches a page's tab fronts.
pub(in crate::service::web) fn module_switch_entry(ctx: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let ids = input
            .as_object()
            .and_then(|o| strings(Some(o.get("ids")?)))
            .ok_or(OpError::Failed)?;
        let r = read(ctx).await?;
        raw_j(&J::Arr(
            r.all()
                .iter()
                .filter(|m| ids.contains(&m.id))
                .map(Switch::j)
                .collect(),
        ))
    })
}

/// `modules.set_module_enabled` (`setModuleEnabledFn`): `{ id, enabled }`.
pub(in crate::service::web) fn set_module_enabled_entry(ctx: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let o = input.as_object().ok_or(OpError::Failed)?;
        let id = o.get("id").and_then(Value::as_str).ok_or(OpError::Failed)?;
        let enabled = o
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or(OpError::Failed)?;
        let _ = actor()?;
        let r = read(ctx).await?;
        let all = r.all();
        let Some(m) = all.iter().find(|m| m.id == id) else {
            return raw_j(&not_ok(&format!("There is no service named {id} here.")));
        };
        if m.structural && !enabled {
            let why = m.why.as_deref().unwrap_or(STRUCTURAL);
            return raw_j(&not_ok(&format!("{id} stays on: {why}")));
        }
        if enabled && !m.running {
            if let Some(why) = crate::service::web::placing::elsewhere(id).await {
                return raw_j(&not_ok(&why));
            }
        }
        let mut next = modules_member(Some(&r.edit.desired), "enabled")
            .cloned()
            .unwrap_or_default();
        // The running value is the host's word only while the document is
        // silent; once it speaks, "back to what it was" is a value again.
        let committed_says = modules_member(r.edit.committed.as_ref(), "enabled")
            .and_then(|e| e.get(id))
            .is_some();
        if !committed_says && enabled == m.running {
            next.remove(id);
        } else {
            next.insert(id.into(), Value::Bool(enabled));
        }
        let mut patch = Map::new();
        patch.insert("modules.enabled".into(), Value::Object(next));
        save(ctx, patch, None).await?;
        raw_j(&jobj(vec![("ok", J::Bool(true))]))
    })
}

/// A patch field: absent is "leave it", null is "back to the host's word".
enum Field<T> {
    Leave,
    Set(Option<T>),
}
fn field<T>(
    o: &Map<String, Value>,
    key: &str,
    of: impl Fn(&Value) -> Option<T>,
) -> Option<Field<T>> {
    match o.get(key) {
        None => Some(Field::Leave),
        Some(Value::Null) => Some(Field::Set(None)),
        Some(v) => of(v).map(|t| Field::Set(Some(t))),
    }
}

/// JavaScript's `trim()` (white space and line terminators, the BOM among them).
pub(super) fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

/// `hostnameError` (lib/hostname.ts), for a value already trimmed and
/// lower-cased.
fn hostname_error(
    domain: &str,
    h: &str,
    taken: &[String],
    reserved: &BTreeMap<String, String>,
) -> Option<String> {
    if h.is_empty() {
        return None;
    }
    if taken.iter().any(|t| t == h) {
        return Some(format!("{h} is already used by something else here."));
    }
    let Some(label) = h.strip_suffix(&format!(".{domain}")) else {
        return Some(format!(
            "It must end in .{domain}, the only domain this home answers at."
        ));
    };
    if label.is_empty() {
        return Some(format!("It needs a name in front of .{domain}."));
    }
    if label.contains('.') {
        return Some(format!(
            "Only one name in front of .{domain}, without a dot in it."
        ));
    }
    let ok = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let bytes = label.as_bytes();
    if !ok(bytes[0]) || !ok(bytes[bytes.len() - 1]) || !bytes.iter().all(|&b| ok(b) || b == b'-') {
        return Some("Only lowercase letters, digits and hyphens between them.".into());
    }
    reserved
        .get(label)
        .filter(|why| !why.is_empty())
        .map(|why| format!("{label} {why} Pick another name."))
}

/// `modules.set_module_web` (`setModuleWebFn`): `{ id, name, label?, public? }`.
pub(in crate::service::web) fn set_module_web_entry(ctx: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let o = input.as_object().ok_or(OpError::Failed)?;
        let id = o.get("id").and_then(Value::as_str).ok_or(OpError::Failed)?;
        let name = o
            .get("name")
            .and_then(Value::as_str)
            .ok_or(OpError::Failed)?;
        let label = field(o, "label", |v| v.as_str().map(str::to_owned)).ok_or(OpError::Failed)?;
        let public = field(o, "public", Value::as_bool).ok_or(OpError::Failed)?;
        let _ = actor()?;
        let r = read(ctx).await?;
        let all = r.all();
        let Some(m) = all.iter().find(|m| m.id == id) else {
            return raw_j(&not_ok(&format!("There is no service named {id} here.")));
        };
        let Some(w) = m.web.iter().find(|w| w.name == name) else {
            return raw_j(&not_ok(&format!("{id} publishes no hostname named {name}")));
        };
        let mut next = w.desired.clone();
        if let Field::Set(label) = label {
            let label = label.map(|l| js_trim(&l).to_lowercase());
            if let Some(l) = label.as_deref().filter(|l| !l.is_empty()) {
                let own: Vec<&String> = std::iter::once(&w.hostname).chain(&w.aliases).collect();
                let taken: Vec<String> =
                    r.ex.taken
                        .iter()
                        .filter(|h| !own.contains(h))
                        .cloned()
                        .collect();
                let h = format!("{l}.{}", r.domain);
                if let Some(why) = hostname_error(&r.domain, &h, &taken, &r.ex.reserved) {
                    return raw_j(&not_ok(&why));
                }
            }
            next.label = label.filter(|l| !l.is_empty());
            if next.label.as_deref() == Some(w.label.as_str()) && w.committed.label.is_none() {
                next.label = None;
            }
        }
        if let Field::Set(public) = public {
            next.public = public;
            if next.public == Some(w.public) && w.committed.public.is_none() {
                next.public = None;
            }
        }
        let mut web = modules_member(Some(&r.edit.desired), "web")
            .cloned()
            .unwrap_or_default();
        // A value modules.json or network.json holds leaves it only on a null
        // the draft names.
        let held = w.committed != Override::default();
        if next == Override::default() && !held {
            web.remove(name);
        } else {
            web.insert(name.into(), next.value());
        }
        let mut patch = Map::new();
        patch.insert("modules.web".into(), Value::Object(web));
        save(ctx, patch, None).await?;
        raw_j(&jobj(vec![("ok", J::Bool(true))]))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::web::reports::stringify;
    use serde_json::json;

    fn exports() -> Exports {
        let (structural, why, stacks) = decode_switches(Some(&json!({
            "structural": ["traefik"],
            "why": {"traefik": "every hostname is its route"},
            "stacks": {"immich": ["immich-server", "immich-ml"]}
        })))
        .unwrap();
        let (web_apps, taken, reserved) = decode_publishing(Some(&json!({
            "webApps": {
                "immich": {"hostname": "photos.example.test", "serviceName": "immich-server", "exposeRemotely": true},
                "pihole": {"hostname": "pihole.example.test", "serviceName": null, "aliases": ["dns.example.test"]},
                "app-iris": {"hostname": "iris.example.test", "serviceName": "app-iris"}
            },
            "takenHostnames": ["photos.example.test", "iris.example.test"],
            "reservedLabels": {"hooks": "is the GitHub App's webhook."}
        })))
        .unwrap();
        Exports {
            running: decode_running(Some(
                &json!({"pihole": true, "immich": true, "app-db": true, "traefik": true}),
            ))
            .unwrap(),
            structural,
            why,
            stacks,
            web_apps,
            taken,
            reserved,
            pins: decode_pins(Some(&json!({"pins": {"immich": {}}}))).unwrap(),
        }
    }

    /// A server's first apps: a pick waits until an Apply wrote it, and one
    /// that carries somebody's other change is told apart.
    #[test]
    fn a_picked_app_waits_and_other_changes_are_seen() {
        let ex = exports();
        let ids = ["immich", "pihole"];
        let look = |desired: Value, modules: Value, others: bool| {
            let moved = (modules, json!({}));
            let all = switches(&ex, &json!({ "modules": desired }), &moved, "example.test");
            stand(all, &moved.0, others, &ids)
        };
        let set = |ids: &[&str]| ids.iter().map(|i| i.to_string()).collect::<BTreeSet<_>>();
        let on = |on: &str| json!({"enabled": {on: true}, "web": {}});
        let picked = look(on("immich"), json!({}), false);
        assert!(picked.waiting.contains("immich") && !picked.others);
        let wrote = json!({"modules": {"immich": {"enabled": true}}});
        let written = look(json!({"enabled": {}, "web": {}}), wrote, false);
        assert!(!written.waiting.contains("immich") && written.wanted.contains("immich"));
        assert_eq!(written.runs, set(&ids));
        let other = json!({"enabled": {"immich": true, "traefik": false}, "web": {}});
        assert!(look(other, json!({}), false).others);
        assert!(look(on("immich"), json!({}), true).others);
    }

    #[test]
    fn the_switches_read_as_the_app_answers_them() {
        let ex = exports();
        let desired = json!({"modules": {"enabled": {"immich": false}, "web": {}}});
        let moved = (
            json!({"modules": {"immich": {"settings": {"label": "pics"}}}}),
            json!({"overrides": {"http": {"pihole": {"reach": "home"}}}}),
        );
        let all = switches(&ex, &desired, &moved, "example.test");
        let ids: Vec<&str> = all.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["app-db", "immich", "pihole", "traefik"]);
        let text = stringify(Some(&J::Arr(all.iter().map(Switch::j).collect())));
        assert_eq!(
            text,
            concat!(
                r#"[{"id":"app-db","running":true,"desired":true,"switched":false,"structural":false,"containers":[],"hostnames":[],"web":[]},"#,
                r#"{"id":"immich","running":true,"desired":false,"switched":true,"structural":false,"containers":["immich","immich-server","immich-ml"],"hostnames":["photos.example.test"],"#,
                r#""web":[{"name":"immich","hostname":"photos.example.test","label":"photos","public":true,"aliases":[],"committed":{"label":"pics","public":null},"desired":{"label":"pics","public":null}}]},"#,
                r#"{"id":"pihole","running":true,"desired":true,"switched":false,"structural":false,"containers":[],"hostnames":["pihole.example.test","dns.example.test"],"#,
                r#""web":[{"name":"pihole","hostname":"pihole.example.test","label":"pihole","public":false,"aliases":["dns.example.test"],"committed":{"label":null,"public":false},"desired":{"label":null,"public":false}}]},"#,
                r#"{"id":"traefik","running":true,"desired":true,"switched":false,"structural":true,"why":"every hostname is its route","containers":[],"hostnames":[],"web":[]}]"#,
            )
        );
    }

    #[test]
    fn an_export_that_does_not_decode_is_its_fallback() {
        assert!(decode_running(Some(&json!({"a": "yes"}))).is_none());
        assert!(decode_publishing(Some(&json!({"webApps": {"x": {}}}))).is_none());
        assert!(decode_switches(Some(&json!({"structural": "traefik"}))).is_none());
        assert_eq!(decode_pins(Some(&json!({}))), Some(BTreeSet::new()));
    }

    #[test]
    fn a_label_is_checked_as_an_app_hostname_is() {
        let reserved = BTreeMap::from([("hooks".to_owned(), "is the webhook.".to_owned())]);
        let taken = vec!["photos.example.test".to_owned()];
        let e = |h: &str| hostname_error("example.test", h, &taken, &reserved);
        assert_eq!(e("pics.example.test"), None);
        assert!(e("photos.example.test")
            .unwrap()
            .starts_with("photos.example.test is already"));
        assert_eq!(
            e("-x.example.test").unwrap(),
            "Only lowercase letters, digits and hyphens between them."
        );
        assert_eq!(
            e("a.b.example.test").unwrap(),
            "Only one name in front of .example.test, without a dot in it."
        );
        assert_eq!(
            e("hooks.example.test").unwrap(),
            "hooks is the webhook. Pick another name."
        );
        assert_eq!(js_trim("\u{feff} Pics \n"), "Pics");
    }
}

/// Some modules, as the first page of a server without a domain needs them.
#[derive(Default)]
pub(in crate::service::web) struct FirstApps {
    /// On in what runs.
    pub runs: BTreeSet<String>,
    /// Switched on, whether that is applied or not.
    pub wanted: BTreeSet<String>,
    /// Of those, the ones no Apply has written yet.
    pub waiting: BTreeSet<String>,
    /// Whether an Apply would carry anything else.
    pub others: bool,
}
pub(in crate::service::web) async fn first_apps(
    ctx: &Context,
    ids: &[&str],
) -> Result<FirstApps, OpError> {
    let r = read(ctx).await?;
    // The switches are looked at one by one below: a pick is one of them.
    let others = r.edit.changes.iter().any(|f| *f != "modules.enabled");
    Ok(stand(r.all(), &r.moved.0, others, ids))
}
fn stand(all: Vec<Switch>, modules: &Value, others: bool, ids: &[&str]) -> FirstApps {
    let written = |id: &str| modules["modules"][id]["enabled"] == true;
    let mut found = FirstApps {
        others,
        ..FirstApps::default()
    };
    for m in all {
        if !ids.contains(&m.id.as_str()) {
            // One that no Apply wrote yet stands as it runs.
            let stands = modules["modules"][&m.id]["enabled"].as_bool();
            found.others |= m.switched && m.desired != stands.unwrap_or(m.running);
            continue;
        }
        if m.running {
            found.runs.insert(m.id.clone());
        }
        if m.desired && !written(&m.id) {
            found.waiting.insert(m.id.clone());
        }
        if m.desired || written(&m.id) {
            found.wanted.insert(m.id);
        }
    }
    found
}
