//! `machine.report` (`loadNodeSystem`, lib/dashboard/node-system.ts) and
//! `machines.accessory_system` (`loadAccessorySystem`,
//! lib/dashboard/accessory-system.ts): the System page of a machine that is
//! not the box, and of a phone's watch. The machine's row is the copy of
//! `nodes`; what the controller holds for it is its own API; Apple's, the
//! browser vendors' and MSI's lists are the feed reader's vendor answers, on
//! its fixed hosts; a Gigabyte board's list is the page the box's browser
//! read into the boards directory.
//!
//! The processor history is the controller's own: this answer is Node's
//! when the controller selects that metric (`cpuSpark` empty,
//! `metricsState` pending), and the controller's history reader fills it
//! (daily/direct.rs), as it does for Node's answer.
use super::*;
use daedalus_queries::release::wire::{Request, VendorQuery};

// ── Node's key order for what the reader answers ────────────────────────────

/// The keys of an object in the order Node's code writes them. The reader's
/// replies arrive with their keys sorted (its `json!` objects), so each is
/// put back in Node's order before it is embedded.
pub(super) enum Shape {
    Leaf,
    Obj(&'static [(&'static str, Shape)]),
    Arr(&'static Shape),
}
use Shape::{Arr, Leaf, Obj};

const NOTES: Shape = Arr(&Obj(&[("area", Leaf), ("kind", Leaf), ("items", Leaf)]));
/// `BoardReleases` (lib/dashboard/board-releases.ts).
const BOARD: Shape = Obj(&[
    ("make", Leaf),
    ("source", Leaf),
    (
        "releases",
        Arr(&Obj(&[
            ("version", Leaf),
            ("date", Leaf),
            ("notes", Leaf),
            ("url", Leaf),
            ("sizeBytes", Leaf),
        ])),
    ),
    ("running", Leaf),
    ("behind", Leaf),
    ("checkedAt", Leaf),
    ("note", Leaf),
    ("error", Leaf),
]);
/// `BrowserLatest[]` (lib/dashboard/browser-releases.ts).
const BROWSERS: Shape = Arr(&Obj(&[
    ("kind", Leaf),
    ("latest", Leaf),
    ("publishedAt", Leaf),
    ("source", Leaf),
    ("error", Leaf),
]));
const MAC_RELEASE: Shape = Obj(&[
    ("version", Leaf),
    ("name", Leaf),
    ("build", Leaf),
    ("date", Leaf),
    ("securityUrl", Leaf),
    ("cves", Leaf),
    ("securityNote", Leaf),
    ("notesUrl", Leaf),
    ("notes", NOTES),
]);
/// `MacReleases` (lib/dashboard/macos-releases.ts).
const MACOS: Shape = Obj(&[
    (
        "running",
        Obj(&[("version", Leaf), ("build", Leaf), ("name", Leaf)]),
    ),
    ("line", Arr(&MAC_RELEASE)),
    ("next", MAC_RELEASE),
    ("checkedAt", Leaf),
    ("source", Leaf),
    ("error", Leaf),
]);
/// `AppleOsReleases` (lib/dashboard/ios-releases.ts).
const APPLE_OS: Shape = Obj(&[
    ("os", Leaf),
    ("current", Obj(&[("version", Leaf), ("build", Leaf)])),
    ("latest", Leaf),
    ("behind", Leaf),
    (
        "releases",
        Arr(&Obj(&[
            ("version", Leaf),
            ("build", Leaf),
            ("date", Leaf),
            ("notesUrl", Leaf),
            ("securityUrl", Leaf),
            ("cves", Leaf),
            ("summary", Leaf),
            ("notes", NOTES),
        ])),
    ),
    ("checkedAt", Leaf),
    ("source", Leaf),
    ("error", Leaf),
]);

pub(super) fn reorder(v: J, shape: &Shape) -> J {
    match (shape, v) {
        (Obj(keys), J::Obj(mut fields)) => {
            let mut out = Vec::with_capacity(fields.len());
            for (key, sub) in *keys {
                let key = s16(key);
                if let Some(i) = fields.iter().position(|(k, _)| *k == key) {
                    let (k, v) = fields.remove(i);
                    out.push((k, reorder(v, sub)));
                }
            }
            out.extend(fields);
            J::Obj(out)
        }
        (Arr(item), J::Arr(items)) => J::Arr(items.into_iter().map(|v| reorder(v, item)).collect()),
        (_, v) => v,
    }
}

/// One vendor answer, in Node's order; None when the reader gave none, which
/// is where Node's own read throws (or a question it would not ask).
async fn vendor(env: &Env, query: VendorQuery, shape: &Shape) -> Result<J, OpError> {
    let request = Request::Vendor(query);
    #[cfg(test)]
    if let Ok(answer) = super::super::machines::FAKE.try_with(|f| (f.vendor)(&request)) {
        return answer
            .and_then(|text| parse(&text))
            .map(|v| reorder(v, shape))
            .ok_or(OpError::Failed);
    }
    let socket = env.feeds.as_deref().ok_or(OpError::Failed)?;
    let raw: Box<RawValue> = super::super::feeds::ask(socket, &request)
        .await
        .ok_or(OpError::Failed)?;
    Ok(reorder(json(&raw)?, shape))
}

// ── the board ───────────────────────────────────────────────────────────────

fn js_trim(s: &str) -> &str {
    s.trim_matches(js_space)
}
/// `boardMake(vendor)`: its case-insensitive patterns are ASCII.
fn board_make(vendor: Option<&str>) -> Option<&'static str> {
    let v = vendor?.to_ascii_lowercase();
    if v.contains("micro-star") {
        Some("msi")
    } else if v.contains("gigabyte") {
        Some("gigabyte")
    } else if v.starts_with("apple") {
        Some("apple")
    } else {
        None
    }
}
/// `gigabyteRevision(biosVersion)?.pageSuffix`.
fn gigabyte_suffix(bios: Option<&str>) -> &'static str {
    let b = bios.unwrap_or("").as_bytes();
    match b {
        [f, l, d, ..]
            if f.eq_ignore_ascii_case(&b'F') && l.is_ascii_alphabetic() && d.is_ascii_digit() =>
        {
            "-rev-12"
        }
        [f, d, ..] if f.eq_ignore_ascii_case(&b'F') && d.is_ascii_digit() => "-rev-10-11",
        _ => "",
    }
}
/// `/\bV\d\b/i`: a word of its own, V and one digit.
fn has_v_number(product: &str) -> bool {
    let b: Vec<u16> = product.encode_utf16().collect();
    let word = |i: Option<usize>| {
        i.and_then(|i| b.get(i)).is_some_and(|c| {
            *c < 128 && ((*c as u8).is_ascii_alphanumeric() || *c == u16::from(b'_'))
        })
    };
    (0..b.len().saturating_sub(1)).any(|i| {
        (b[i] == u16::from(b'V') || b[i] == u16::from(b'v'))
            && b[i + 1] < 128
            && (b[i + 1] as u8).is_ascii_digit()
            && !word(i.checked_sub(1))
            && !word(Some(i + 2))
    })
}
/// `gigabytePageSlug(product, biosVersion)`.
fn gigabyte_slug(product: &str, bios: Option<&str>) -> String {
    let mut base = String::new();
    let mut space = false;
    for c in js_trim(product).chars() {
        if js_space(c) {
            space = true;
        } else {
            if space {
                base.push('-');
                space = false;
            }
            base.push(c);
        }
    }
    let suffix = if has_v_number(product) {
        ""
    } else {
        gigabyte_suffix(bios)
    };
    format!("{}{suffix}", base.to_uppercase())
}
/// `smbiosDate(s)`: "12/21/2023" or an ISO date → "2023-12-21".
fn smbios_date(s: Option<&str>) -> Option<String> {
    let s = js_trim(s?);
    let us: Vec<&str> = s.split('/').collect();
    let digits = |p: &str, lo: usize, hi: usize| {
        (lo..=hi).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit())
    };
    if let [m, d, y] = us[..] {
        if digits(m, 1, 2) && digits(d, 1, 2) && digits(y, 4, 4) {
            return Some(format!("{y}-{m:0>2}-{d:0>2}"));
        }
    }
    let b = s.as_bytes();
    let iso = b.len() >= 10
        && b[..10].iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        });
    iso.then(|| s[..10].to_owned())
}

/// `gigabyteReleases(id)`, from the page the box's browser wrote. A page not
/// read yet is asked for (`request_page`, Node's `requestPage`, moved with the
/// Motherboard's read in 6.2.4): the box's browser job reads each page
/// `request.json` names, and the next read draws it.
async fn gigabyte(
    env: &Env,
    product: Option<&str>,
    bios: Option<&str>,
    bios_date: Option<&str>,
) -> J {
    let none = |source: J, error: &str| {
        obj(vec![
            ("make", jstr("gigabyte")),
            ("source", source),
            ("releases", J::Arr(vec![])),
            ("running", J::Null),
            ("behind", J::Null),
            ("checkedAt", J::Null),
            ("note", J::Null),
            ("error", jstr(error)),
        ])
    };
    let product = js_trim(product.unwrap_or(""));
    if product.is_empty() {
        return none(J::Null, "no board name to look up");
    }
    let slug = gigabyte_slug(product, bios);
    let url = format!("https://www.gigabyte.com/Motherboard/{slug}/support");
    let page = format!("gigabyte-{}.json", slug.to_lowercase());
    let snap = match &env.boards {
        Some(dir) => tokio::fs::read(dir.join(page))
            .await
            .ok()
            .and_then(|b| parse(std::str::from_utf8(&b).ok()?)),
        None => None,
    };
    let rows = match snap
        .as_ref()
        .map(|s| (prop(Some(s), "version"), prop(Some(s), "rows")))
    {
        Some((Some(J::Num(v)), Some(J::Arr(rows)))) if *v == 1.0 => rows.clone(),
        _ => {
            if let Some(dir) = &env.boards {
                let id = format!("gigabyte-{}", slug.to_lowercase());
                if let Err(e) = request_page(dir, &id, &url).await {
                    tracing::warn!(error = %e, page = %id, "board page request not filed");
                }
            }
            return none(
                jstr(&url),
                "gigabyte.com refuses every plain client, so the box\u{2019}s browser reads the page for it; that job has not answered yet (it runs when a page is asked for, and daily).",
            );
        }
    };
    let field = |r: &J, k: &str, keep: fn(&J) -> bool| match prop(Some(r), k) {
        Some(v) if keep(v) => v.clone(),
        _ => J::Null,
    };
    let releases: Vec<J> = rows
        .iter()
        .filter(|r| matches!(prop(Some(r), "version"), Some(J::Str(_))))
        .map(|r| {
            let notes = match prop(Some(r), "notes") {
                Some(J::Arr(n)) => n
                    .iter()
                    .filter(|n| matches!(n, J::Str(_)))
                    .cloned()
                    .collect(),
                _ => vec![],
            };
            obj(vec![
                ("version", field(r, "version", |v| matches!(v, J::Str(_)))),
                ("date", field(r, "date", |v| matches!(v, J::Str(_)))),
                ("notes", J::Arr(notes)),
                ("url", field(r, "url", |v| matches!(v, J::Str(_)))),
                (
                    "sizeBytes",
                    field(r, "sizeBytes", |v| matches!(v, J::Num(_))),
                ),
            ])
        })
        .collect();
    let version = |r: &J| text(prop(Some(r), "version")).unwrap_or_default();
    let listed = bios.and_then(|b| {
        let b = b.to_lowercase();
        releases.iter().map(version).find(|v| v.to_lowercase() == b)
    });
    let built = smbios_date(bios_date);
    let (behind, note) = match (&listed, bios, &built) {
        (Some(l), _, _) => (
            releases
                .iter()
                .position(|r| version(r) == *l)
                .map_or(J::Null, |i| J::Num(i as f64)),
            J::Null,
        ),
        (None, Some(b), Some(built)) => {
            let newer = releases
                .iter()
                .filter(|r| text(prop(Some(r), "date")).is_some_and(|d| s16(&d) > s16(built)))
                .count();
            (
                J::Num(newer as f64),
                jstr(&format!(
                    "{b} is no longer on Gigabyte\u{2019}s page; counted against its build date, {built}."
                )),
            )
        }
        _ => (J::Null, J::Null),
    };
    let snap = snap.as_ref();
    let fetched = match prop(snap, "fetchedAt") {
        Some(J::Str(s)) if !s.is_empty() => J::Str(s.clone()),
        _ => J::Null,
    };
    let error = match prop(snap, "error") {
        Some(J::Str(s)) => J::Str(s.clone()),
        _ => J::Null,
    };
    obj(vec![
        ("make", jstr("gigabyte")),
        ("source", jstr(&url)),
        ("releases", J::Arr(releases)),
        (
            "running",
            listed.map_or_else(|| bios.map_or(J::Null, jstr), |l| jstr(&l)),
        ),
        ("behind", behind),
        ("checkedAt", fetched),
        ("note", note),
        ("error", error),
    ])
}

/// The pages the box's browser job reads (`<boards>/request.json`, version 1):
/// `{id, url}` each, one per id.
#[derive(serde::Serialize, serde::Deserialize)]
struct PageRequest {
    version: u32,
    pages: Vec<RequestedPage>,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct RequestedPage {
    id: String,
    url: String,
}

/// Ask the box's job for a page, once: the request is rewritten only when it
/// changes, through a temporary file and a rename, as the job may read it at
/// any moment. An unreadable request is no request yet.
async fn request_page(dir: &std::path::Path, id: &str, url: &str) -> std::io::Result<()> {
    let path = dir.join("request.json");
    let mut pages = match tokio::fs::read(&path).await {
        Ok(bytes) => match serde_json::from_slice::<PageRequest>(&bytes) {
            Ok(doc) if doc.version == 1 => doc.pages,
            _ => vec![],
        },
        Err(_) => vec![],
    };
    if pages.iter().any(|p| p.id == id && p.url == url) {
        return Ok(());
    }
    pages.retain(|p| p.id != id);
    pages.push(RequestedPage {
        id: id.to_owned(),
        url: url.to_owned(),
    });
    tokio::fs::create_dir_all(dir).await?;
    let body = serde_json::to_string_pretty(&PageRequest { version: 1, pages })
        .map_err(std::io::Error::other)?;
    let tmp = dir.join("request.json.tmp");
    tokio::fs::write(&tmp, format!("{body}\n")).await?;
    tokio::fs::rename(&tmp, &path).await
}

/// `boardReleases(id)` of a node, from its row.
async fn board(env: &Env, machine: Option<&J>) -> Result<J, OpError> {
    let s = |k: &str| text(prop(machine, k));
    let maker = s("board_manufacturer").or_else(|| s("manufacturer"));
    let product = s("board_product").or_else(|| s("model"));
    board_of(env, maker, product, s("bios_version"), s("bios_date")).await
}

/// The box's own Motherboard tab (`system.board.feeds`,
/// daily/inputs/releases.rs): `boardReleases` of the board its host snapshot
/// names, read as a node's is, through the feed reader at `feeds` and the
/// pages the box's browser read (`DAEDALUS_CONTROLLER_BOARDS`). `None` where
/// Node's own read throws or the reader gave no answer.
pub(in crate::service::web) async fn box_board(
    feeds: &std::path::Path,
    maker: Option<String>,
    product: Option<String>,
    bios: Option<String>,
    bios_date: Option<String>,
) -> Option<Value> {
    let env = Env {
        site: None,
        export: None,
        dhcp: None,
        can_pair: false,
        feeds: Some(feeds.to_owned()),
        boards: std::env::var_os("DAEDALUS_CONTROLLER_BOARDS").map(PathBuf::from),
    };
    let board = board_of(&env, maker, product, bios, bios_date).await.ok()?;
    serde_json::from_str(&stringify(Some(&board))).ok()
}

/// `boardReleases({vendor, product, biosVersion, biosDate})`.
async fn board_of(
    env: &Env,
    maker: Option<String>,
    product: Option<String>,
    bios: Option<String>,
    bios_date: Option<String>,
) -> Result<J, OpError> {
    if board_make(maker.as_deref()) == Some("gigabyte") {
        return Ok(gigabyte(
            env,
            product.as_deref(),
            bios.as_deref(),
            bios_date.as_deref(),
        )
        .await);
    }
    let q = VendorQuery::Board {
        vendor: maker,
        product,
        bios_version: bios,
    };
    vendor(env, q, &BOARD).await
}

// ── a phone's watch ─────────────────────────────────────────────────────────

/// `bareVersion`: "watchOS 26.1" → "26.1"; null when nothing is left.
fn bare_version(v: Option<&J>) -> J {
    let Some(J::Str(s)) = v else { return J::Null };
    let s = String::from_utf16_lossy(s);
    let rest = s
        .get(..7)
        .filter(|p| p.eq_ignore_ascii_case("watchos"))
        .map(|_| &s[7..])
        .filter(|r| r.starts_with(js_space))
        .map_or(s.as_str(), |r| r.trim_start_matches(js_space));
    let rest = js_trim(rest);
    if rest.is_empty() {
        J::Null
    } else {
        jstr(rest)
    }
}
/// `accessoriesOf(t, at)`: the watches of one sample.
fn accessories_of(t: &J, at: &str) -> Vec<J> {
    let list = match prop(Some(t), "accessories") {
        Some(J::Arr(a)) => a.clone(),
        _ => vec![],
    };
    let get = |a: &J, k: &str| prop(Some(a), k).cloned().unwrap_or(J::Null);
    list.iter()
        .filter(|a| text(prop(Some(a), "kind")).as_deref() == Some("watch"))
        .map(|a| {
            let battery = match prop(Some(a), "battery") {
                None | Some(J::Null) => J::Null,
                b => obj(vec![
                    ("percent", prop(b, "percent").cloned().unwrap_or(J::Null)),
                    ("charging", prop(b, "charging").cloned().unwrap_or(J::Null)),
                ]),
            };
            let (total, free) = (get(a, "storage_total_bytes"), get(a, "storage_free_bytes"));
            let storage = if total == J::Null && free == J::Null {
                J::Null
            } else {
                obj(vec![("totalBytes", total), ("freeBytes", free)])
            };
            let sampled = text(prop(Some(a), "sampled_at")).filter(|s| date_parse(s).is_some());
            obj(vec![
                ("kind", jstr("watch")),
                ("name", get(a, "name")),
                ("model", get(a, "model")),
                ("osVersion", bare_version(prop(Some(a), "os_version"))),
                ("osBuild", get(a, "os_build")),
                ("battery", battery),
                ("storage", storage),
                ("at", jstr(sampled.as_deref().unwrap_or(at))),
            ])
        })
        .collect()
}
/// `watchReleases(a)`: Apple's watchOS list past what a watch runs.
async fn watch_releases(env: &Env, a: &J) -> Result<J, OpError> {
    let Some(version) = text(prop(Some(a), "osVersion")) else {
        return Ok(J::Null);
    };
    let os_version = match text(prop(Some(a), "osBuild")) {
        Some(build) => format!("{version} ({build})"),
        None => version,
    };
    let q = VendorQuery::Apple {
        os: "watchos".into(),
        os_version,
        model: text(prop(Some(a), "model")),
    };
    vendor(env, q, &APPLE_OS).await
}
fn with_releases(a: &J, releases: J) -> J {
    let mut a = a.clone();
    if let J::Obj(f) = &mut a {
        assign(f, "releases", releases);
    }
    a
}
fn now_iso() -> String {
    iso_ms(now_ms()).unwrap_or_default()
}

// ── machine.report ──────────────────────────────────────────────────────────

struct Flags {
    board: bool,
    browsers: bool,
    macos: bool,
    ios: bool,
    /// A phone's watches with Apple's watchOS list past each (the phone
    /// API's page of the phone; `opts.watch`).
    watch: bool,
}
/// `obj({id: nodeIdField, board: flagField, …})`: only `true` is on.
fn report_input(value: &Value) -> Result<(String, Flags), OpError> {
    let o = value.as_object().ok_or(OpError::Invalid)?;
    let id = o.get("id").and_then(Value::as_str).filter(|s| node_id(s));
    let id = id.ok_or(OpError::Invalid)?.to_owned();
    let on = |k: &str| o.get(k) == Some(&Value::Bool(true));
    Ok((
        id,
        Flags {
            board: on("board"),
            browsers: on("browsers"),
            macos: on("macos"),
            ios: on("ios"),
            watch: on("watch"),
        },
    ))
}

pub(in crate::service::web) async fn machine_report(env: &Env, value: Value) -> Reply {
    let (id, flags) = report_input(&value)?;
    let (detail, error, answered) = read_node(&id, true).await?;
    let Some(node) = get_node(env, &id, detail.as_ref(), answered).await? else {
        return reply(&J::Null);
    };
    let os = text(prop(Some(&node), "os")).unwrap_or_default();
    let device = prop(Some(&node), "device").filter(|d| **d != J::Null);
    let status = prop(detail.as_ref(), "status").filter(|s| **s != J::Null);
    // A phone's list is read from what it last said it runs, live or kept.
    let ios = if flags.ios && light(&os) {
        let live = text(prop(status, "os_version")).filter(|v| !v.is_empty());
        let version = live.or_else(|| text(prop(device, "osVersion")));
        match version.filter(|v| !v.is_empty()) {
            None => J::Null,
            Some(os_version) => {
                let model = text(prop(device, "model"));
                vendor(
                    env,
                    VendorQuery::Apple {
                        os: os.clone(),
                        os_version,
                        model,
                    },
                    &APPLE_OS,
                )
                .await?
            }
        }
    } else {
        J::Null
    };
    let telemetry = prop(detail.as_ref(), "telemetry").filter(|t| **t != J::Null);
    let accessories = if light(&os) {
        let live = match (status, telemetry) {
            (_, Some(t)) => Some(accessories_of(t, &now_iso())),
            (Some(_), None) => match prop(device, "accessories") {
                Some(J::Arr(a)) => Some(a.clone()),
                _ => Some(vec![]),
            },
            (None, None) => None,
        };
        let list = live.unwrap_or_else(|| match prop(device, "accessories") {
            Some(J::Arr(a)) => a.clone(),
            _ => vec![],
        });
        let mut out = Vec::with_capacity(list.len());
        for a in &list {
            let releases = if flags.watch {
                watch_releases(env, a).await?
            } else {
                J::Null
            };
            out.push(with_releases(a, releases));
        }
        out
    } else {
        vec![]
    };
    let answer =
        |status: J, telemetry: J, providers: J, releases: J, browsers: J, macos: J, error: J| {
            obj(vec![
                ("node", node.clone()),
                ("status", status),
                ("telemetry", telemetry),
                ("providers", providers),
                ("releases", releases),
                ("browserLatest", browsers),
                ("macos", macos),
                ("ios", ios.clone()),
                ("accessories", J::Arr(accessories.clone())),
                ("cpuSpark", J::Arr(vec![])),
                ("metricsState", jstr("pending")),
                ("error", error),
            ])
        };
    let n = || J::Null;
    let Some(d) = detail.as_ref() else {
        return reply(&answer(n(), n(), n(), n(), n(), n(), error));
    };
    let Some(status) = status else {
        let why = if truthy(prop(Some(d), "connected")) {
            "connected, but no status has arrived yet"
        } else {
            "not connected"
        };
        return reply(&answer(n(), n(), n(), n(), n(), n(), jstr(why)));
    };
    let providers = prop(Some(d), "providers").cloned().unwrap_or(J::Null);
    let Some(t) = telemetry else {
        return reply(&answer(
            status.clone(),
            n(),
            providers,
            n(),
            n(),
            n(),
            J::Null,
        ));
    };
    let machine = prop(Some(t), "machine");
    let releases = if flags.board {
        board(env, machine).await?
    } else {
        J::Null
    };
    let browsers = if flags.browsers {
        let kinds = match prop(Some(t), "browsers") {
            Some(J::Arr(b)) => b
                .iter()
                .map(|b| text(prop(Some(b), "kind")).unwrap_or_default())
                .collect(),
            _ => vec![],
        };
        let q = VendorQuery::Browsers {
            kinds,
            os: os.clone(),
            arch: text(prop(Some(&node), "arch")).unwrap_or_default(),
        };
        vendor(env, q, &BROWSERS).await?
    } else {
        J::Null
    };
    // The Mac's own version is on the status document.
    let macos = if flags.macos && os == "macos" {
        let q = VendorQuery::Apple {
            os: "macos".into(),
            os_version: text(prop(Some(status), "os_version")).unwrap_or_default(),
            model: text(prop(machine, "target")),
        };
        vendor(env, q, &MACOS).await?
    } else {
        J::Null
    };
    reply(&answer(
        status.clone(),
        t.clone(),
        providers,
        releases,
        browsers,
        macos,
        J::Null,
    ))
}

// ── machines.accessory_system ───────────────────────────────────────────────

/// `obj({id: accessoryIdField, releases: flagField})`.
fn accessory_input(value: &Value) -> Result<(String, bool), OpError> {
    let o = value.as_object().ok_or(OpError::Invalid)?;
    let id = o
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| s.strip_suffix(".watch").is_some_and(node_id))
        .ok_or(OpError::Invalid)?;
    Ok((id.to_owned(), o.get("releases") == Some(&Value::Bool(true))))
}
/// `x?.trim() || fallback` for a label Node trims: a value that is not text
/// is a TypeError there, so a failed read here.
fn trimmed(v: Option<&J>) -> Result<Option<String>, OpError> {
    match v {
        None | Some(J::Null) => Ok(None),
        Some(J::Str(s)) => {
            Ok(Some(js_trim(&String::from_utf16_lossy(s)).to_owned()).filter(|s| !s.is_empty()))
        }
        Some(_) => Err(OpError::Failed),
    }
}

pub(in crate::service::web) async fn accessory_system(env: &Env, value: Value) -> Reply {
    let (id, releases) = accessory_input(&value)?;
    let phone_id = id.trim_end_matches(".watch").to_owned();
    let (detail, _, answered) = read_node(&phone_id, true).await?;
    let Some(phone) = get_node(env, &phone_id, detail.as_ref(), answered).await? else {
        return reply(&J::Null);
    };
    let first_watch = |list: Option<&J>| match list {
        Some(J::Arr(a)) => a
            .iter()
            .find(|a| text(prop(Some(a), "kind")).as_deref() == Some("watch"))
            .cloned(),
        _ => None,
    };
    let telemetry = prop(detail.as_ref(), "telemetry").filter(|t| **t != J::Null);
    let fresh = telemetry.and_then(|t| first_watch(Some(&J::Arr(accessories_of(t, &now_iso())))));
    // `accessoryOf(phone, fresh)`: an approved phone's watch, while its
    // kept facts list one.
    let approved = text(prop(Some(&phone), "state")).as_deref() == Some("approved");
    let device = prop(Some(&phone), "device").filter(|d| **d != J::Null);
    let kept = first_watch(prop(device, "accessories"));
    let (true, true, Some(kept)) = (truthy(prop(Some(&phone), "light")), approved, kept) else {
        return reply(&J::Null);
    };
    let live = fresh.is_some();
    let facts = fresh.unwrap_or(kept);
    let given = trimmed(prop(prop(Some(&phone), "policy"), "watchName"))?;
    let name = match given {
        Some(g) => g,
        None => trimmed(prop(Some(&facts), "name"))?.unwrap_or_else(|| "Apple Watch".into()),
    };
    let list = if releases {
        watch_releases(env, &facts).await?
    } else {
        J::Null
    };
    reply(&obj(vec![
        ("id", jstr(&format!("{phone_id}.watch"))),
        ("name", jstr(&name)),
        ("accessory", with_releases(&facts, list)),
        ("phone", phone),
        ("live", J::Bool(live)),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gigabyte_pages_are_named_as_node_names_them() {
        assert_eq!(
            gigabyte_slug(" B650 AORUS  ELITE AX ", Some("FA4")),
            "B650-AORUS-ELITE-AX-rev-12"
        );
        assert_eq!(
            gigabyte_slug("B550 GAMING X", Some("F15")),
            "B550-GAMING-X-rev-10-11"
        );
        assert_eq!(
            gigabyte_slug("B550 GAMING X V2", Some("F15")),
            "B550-GAMING-X-V2"
        );
        assert_eq!(gigabyte_slug("X570 UD", Some("D1")), "X570-UD");
        assert_eq!(gigabyte_slug("B550V2", Some("F15")), "B550V2-rev-10-11");
    }

    #[tokio::test]
    async fn a_page_not_read_yet_is_asked_for_once() {
        let dir = std::env::temp_dir().join(format!("boards-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let env = Env {
            site: None,
            export: None,
            dhcp: None,
            can_pair: false,
            feeds: None,
            boards: Some(dir.clone()),
        };
        let answer = gigabyte(&env, Some("B650 AORUS ELITE AX"), Some("FA4"), None).await;
        assert!(text(prop(Some(&answer), "error")).is_some());
        let file = || std::fs::read_to_string(dir.join("request.json")).unwrap();
        let url = "https://www.gigabyte.com/Motherboard/B650-AORUS-ELITE-AX-rev-12/support";
        let page = serde_json::json!({"id": "gigabyte-b650-aorus-elite-ax-rev-12", "url": url});
        let doc = || serde_json::from_str::<serde_json::Value>(&file()).unwrap();
        assert_eq!(doc(), serde_json::json!({"version": 1, "pages": [page]}));
        assert!(file().ends_with("}\n"));
        // Asked again: one page, no duplicate.
        gigabyte(&env, Some("B650 AORUS ELITE AX"), Some("FA4"), None).await;
        assert_eq!(doc()["pages"].as_array().unwrap().len(), 1);
        // Another board's page joins the list; a changed url replaces its own.
        request_page(&dir, "gigabyte-x570-ud", "https://a")
            .await
            .unwrap();
        request_page(&dir, "gigabyte-x570-ud", "https://b")
            .await
            .unwrap();
        assert_eq!(doc()["pages"].as_array().unwrap().len(), 2);
        assert_eq!(doc()["pages"][0], page);
        assert_eq!(
            doc()["pages"][1],
            serde_json::json!({"id": "gigabyte-x570-ud", "url": "https://b"})
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn smbios_dates_read_as_node_reads_them() {
        assert_eq!(
            smbios_date(Some(" 2/3/2024 ")).as_deref(),
            Some("2024-02-03")
        );
        assert_eq!(
            smbios_date(Some("2024-01-05T00:00")).as_deref(),
            Some("2024-01-05")
        );
        assert_eq!(smbios_date(Some("1/2/24")), None);
        assert_eq!(smbios_date(None), None);
    }

    #[test]
    fn a_watch_version_loses_its_name() {
        let v = |s: &str| bare_version(Some(&jstr(s)));
        assert_eq!(v("watchOS 26.1"), jstr("26.1"));
        assert_eq!(v("WATCHOS\u{a0}11"), jstr("11"));
        assert_eq!(v("watchOS26"), jstr("watchOS26"));
        assert_eq!(v("  "), J::Null);
    }

    #[test]
    fn only_true_asks_for_a_list() {
        let (_, f) = report_input(
            &serde_json::json!({"id": "0123456789abcdef", "ios": true, "watch": true, "board": "yes"}),
        )
        .unwrap();
        assert!(f.ios && f.watch && !f.board && !f.browsers && !f.macos);
        let (_, f) = report_input(&serde_json::json!({"id": "0123456789abcdef"})).unwrap();
        assert!(!f.watch);
    }

    #[test]
    fn reader_answers_take_node_order() {
        let sorted =
            parse(r#"{"error":null,"kind":"chrome","latest":"1","publishedAt":null,"source":"s"}"#)
                .unwrap();
        let v = reorder(J::Arr(vec![sorted]), &BROWSERS);
        assert_eq!(
            stringify(Some(&v)),
            r#"[{"kind":"chrome","latest":"1","publishedAt":null,"source":"s","error":null}]"#
        );
    }
}
