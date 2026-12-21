//! Settings › Network's draft and its one write (stream G, 2026-12-21):
//! `network.draft` (server/connectivity.ts `fetchNetworkDraft` →
//! core/site/network-edit.ts `networkDraft`) and `network.save_network_edit`
//! (`saveNetworkEditFn` → `saveNetworkEdit`), with the pure half of
//! core/site/network-file.ts (`body`, `decodeEditable`, `words`, `plan`).
//!
//! An edit to site/network.json rides the site draft as its `networkFile`
//! member, beside the site document's fields, and reaches the file with the
//! next Apply (controller-core apply/network.rs renders it). It is checked
//! against the network the box was built with (the `connectivity` export).
//! Values are JavaScript's (`reports::J`): the member keeps the key order the
//! app's objects have, the comparisons are `jq -S` ones (`same`), and a key
//! the app's `in` finds on `Object.prototype` is found here too.
//!
//! Every refusal of the app's is a thrown sentence, which the browser never
//! receives: here it is the empty 500. The draft is written as the app wrote
//! it, under the actor `app`; the write runs only for the request Node
//! granted, never beside it.
use super::super::operations::{ignored, Context, OpError};
use super::super::reports::{self, J};
use super::{actor, api, raw_j, site_dir, store, Boxed};
use daedalus_controller_core::apply::executor::EDITABLE;
use daedalus_store::draft::{Owner, Write};
use serde_json::Value;

/// core/site/network-file.ts `MEMBER`.
const MEMBER: &str = "networkFile";
const HEADER: &str = "{\"managedBy\":\"daedalus\",\"version\":1,";
const UNREADABLE: &str = "Cannot read network.json. Check file access before applying.";
const INVALID: &str = "Invalid network.json, or a network edit that does not decode. Check the file, or discard the draft, before applying.";
/// A save applies its edit again to a draft another edit moved, this many times.
const SAVE_ATTEMPTS: usize = 3;
/// The names `in` finds on every object (`Object.prototype`'s own).
const PROTO: [&str; 12] = [
    "constructor",
    "__defineGetter__",
    "__defineSetter__",
    "hasOwnProperty",
    "__lookupGetter__",
    "__lookupSetter__",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "toString",
    "valueOf",
    "__proto__",
    "toLocaleString",
];

// ── JavaScript objects ──────────────────────────────────────────────────────

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
fn jstr(s: &str) -> J {
    J::Str(u(s))
}
fn text(v: &[u16]) -> String {
    String::from_utf16_lossy(v)
}
fn empty() -> J {
    J::Obj(Vec::new())
}
fn fields(v: &J) -> Option<&Vec<(Vec<u16>, J)>> {
    match v {
        J::Obj(f) => Some(f),
        _ => None,
    }
}
/// An own member.
fn own<'a>(v: &'a J, key: &[u16]) -> Option<&'a J> {
    fields(v)?.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}
/// `obj[key] = value`: in place when it is there, last when it is not.
fn put_member(v: &mut J, key: &[u16], value: J) {
    if let J::Obj(f) = v {
        match f.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value,
            None => f.push((key.to_vec(), value)),
        }
    }
}
fn delete(v: &mut J, key: &[u16]) {
    if let J::Obj(f) = v {
        f.retain(|(k, _)| k != key);
    }
}
fn is_obj(v: Option<&J>) -> bool {
    matches!(v, Some(J::Obj(_)))
}
/// What `obj[key]` reads: its own member, a function off the prototype, or
/// `undefined`.
enum Lookup<'a> {
    Own(&'a J),
    Proto,
    Missing,
}
fn lookup<'a>(v: &'a J, key: &[u16]) -> Lookup<'a> {
    match own(v, key) {
        Some(found) => Lookup::Own(found),
        None if PROTO.iter().any(|p| u(p) == key) => Lookup::Proto,
        None => Lookup::Missing,
    }
}
/// `key in obj`.
fn has(v: &J, key: &[u16]) -> bool {
    !matches!(lookup(v, key), Lookup::Missing)
}
/// `x.member` of a value `lookup` found: only an object's own member is
/// anything (`undefined` otherwise); None where reading it throws.
fn member_of<'a>(found: &Lookup<'a>, key: &str) -> Option<Option<&'a J>> {
    match found {
        Lookup::Own(J::Null) | Lookup::Missing => None,
        Lookup::Own(v) => Some(own(v, &u(key))),
        Lookup::Proto => Some(None),
    }
}
/// `list.includes(item)` for a member read with `member_of`; None where the
/// call throws (no array, no string).
fn includes(list: Option<&J>, item: &[u16]) -> Option<bool> {
    match list? {
        J::Arr(a) => Some(a.iter().any(|v| matches!(v, J::Str(s) if s == item))),
        J::Str(s) => Some(item.is_empty() || s.windows(item.len()).any(|w| w == item)),
        _ => None,
    }
}

/// `jq -S .` of a value, as `same` compares them: keys sorted at every level.
fn sorted(v: &J) -> J {
    match v {
        J::Arr(a) => J::Arr(a.iter().map(sorted).collect()),
        J::Obj(f) => {
            let mut f: Vec<(Vec<u16>, J)> = f.iter().map(|(k, v)| (k.clone(), sorted(v))).collect();
            f.sort_by(|a, b| a.0.cmp(&b.0));
            J::Obj(f)
        }
        other => other.clone(),
    }
}
/// `same`: deep equality as JSON values, key order ignored; `undefined` is
/// equal only to itself.
fn same(a: Option<&J>, b: Option<&J>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            reports::stringify(Some(&sorted(a))) == reports::stringify(Some(&sorted(b)))
        }
        _ => false,
    }
}
/// `sorted` in network-file.ts: unique keys, in code-unit order.
fn key_union(a: &J, b: &J) -> Vec<Vec<u16>> {
    let mut keys: Vec<Vec<u16>> = fields(a)
        .into_iter()
        .chain(fields(b))
        .flatten()
        .map(|(k, _)| k.clone())
        .collect();
    keys.sort();
    keys.dedup();
    keys
}

// ── core/site/network-file.ts ───────────────────────────────────────────────

/// The committed file as the Apply sees it.
#[derive(Clone, Debug)]
enum Committed {
    Missing,
    Read(String),
    Unreadable,
}

/// `body`: the header line checked, `managedBy` and `version` removed, and
/// `exits` and `overrides` objects where present. None: not a managed file.
fn body(text: &str) -> Option<J> {
    if !text.starts_with(HEADER) {
        return None;
    }
    let mut parsed = reports::parse(text)?;
    fields(&parsed)?;
    delete(&mut parsed, &u("managedBy"));
    delete(&mut parsed, &u("version"));
    for part in ["exits", "overrides"] {
        if let Some(v) = own(&parsed, &u(part)) {
            if !is_obj(Some(v)) {
                return None;
            }
        }
    }
    Some(parsed)
}

/// The two edited parts, `{ exits, overrides }`.
#[derive(Clone, Debug)]
struct Editable {
    exits: J,
    overrides: J,
}
impl Editable {
    fn empty() -> Self {
        Self {
            exits: empty(),
            overrides: empty(),
        }
    }
    fn value(&self) -> J {
        J::Obj(vec![
            (u("exits"), self.exits.clone()),
            (u("overrides"), self.overrides.clone()),
        ])
    }
}
/// `decodeEditable`: exactly `exits` and `overrides`, both objects.
fn decode_editable(v: Option<&J>) -> Option<Editable> {
    let f = fields(v?)?;
    if f.len() != 2 {
        return None;
    }
    let (exits, overrides) = (own(v?, &u("exits"))?, own(v?, &u("overrides"))?);
    (is_obj(Some(exits)) && is_obj(Some(overrides))).then(|| Editable {
        exits: exits.clone(),
        overrides: overrides.clone(),
    })
}
/// `editableOf`: a body's two parts, absent ones empty.
fn editable_of(b: &J) -> Editable {
    let part = |k: &str| match own(b, &u(k)) {
        Some(v @ J::Obj(_)) => v.clone(),
        _ => empty(),
    };
    Editable {
        exits: part("exits"),
        overrides: part("overrides"),
    }
}
fn section<'a>(b: &'a J, key: &[u16]) -> std::borrow::Cow<'a, J> {
    match own(b, key) {
        Some(v @ J::Obj(_)) => std::borrow::Cow::Borrowed(v),
        _ => std::borrow::Cow::Owned(empty()),
    }
}

/// `words`: the bar's words, exits first, then each override section by
/// name, each by id.
fn words(before: &J, after: &J) -> Vec<String> {
    let mut out = Vec::new();
    let (ea, eb) = (section(before, &u("exits")), section(after, &u("exits")));
    for k in key_union(&ea, &eb) {
        let (x, y) = (own(&ea, &k), own(&eb, &k));
        let k = text(&k);
        match (x, y) {
            (None, Some(_)) => out.push(format!("exit {k} added")),
            (Some(_), None) => out.push(format!("exit {k} removed")),
            _ if !same(x, y) => out.push(format!("exit {k} changed")),
            _ => {}
        }
    }
    let (oa, ob) = (
        section(before, &u("overrides")),
        section(after, &u("overrides")),
    );
    for s in key_union(&oa, &ob) {
        let (sa, sb) = (own(&oa, &s), own(&ob, &s));
        if same(sa, sb) {
            continue;
        }
        let as_map = |v: Option<&J>| match v {
            None => Some(empty()),
            Some(v @ J::Obj(_)) => Some(v.clone()),
            Some(_) => None,
        };
        let s = text(&s);
        let (Some(ma), Some(mb)) = (as_map(sa), as_map(sb)) else {
            out.push(format!("overrides.{s} changed"));
            continue;
        };
        for id in key_union(&ma, &mb) {
            let (x, y) = (own(&ma, &id), own(&mb, &id));
            if same(x, y) {
                continue;
            }
            let exit = match y.and_then(|y| own(y, &u("exit"))) {
                Some(J::Str(e)) if is_obj(y) => Some(text(e)),
                _ => None,
            };
            let id = text(&id);
            out.push(match (s.as_str(), y, exit) {
                ("runs", None, _) => format!("{id} on its default exit"),
                ("runs", _, Some(e)) => format!("{id} through {e}"),
                ("apps", None, _) => format!("{id} (all its containers) on their default exit"),
                ("apps", _, Some(e)) => format!("{id} (all its containers) through {e}"),
                ("proxies", None, _) => format!("{id} without a forward proxy"),
                ("proxies", Some(J::Str(p)), _) => format!("{id} through {}", text(p)),
                _ => format!("{id} changed"),
            });
        }
    }
    out
}

/// `plan`'s verdict, as `view` reads it.
#[derive(Debug, PartialEq)]
enum Plan {
    Nothing,
    Blocked(&'static str),
    Fields(Vec<String>),
}
/// `plan`, without the render the screen never shows.
fn plan(committed: &Committed, member: Option<&J>) -> Plan {
    let member = match member {
        None | Some(J::Null) => return Plan::Nothing,
        Some(m) => m,
    };
    let Some(edit) = decode_editable(Some(member)) else {
        return Plan::Blocked(INVALID);
    };
    let before = match committed {
        Committed::Missing => empty(),
        Committed::Unreadable => return Plan::Blocked(UNREADABLE),
        Committed::Read(text) => match body(text) {
            Some(b) => b,
            None => return Plan::Blocked(INVALID),
        },
    };
    let mut after = before.clone();
    put_member(&mut after, &u("exits"), edit.exits);
    put_member(&mut after, &u("overrides"), edit.overrides);
    let fields = words(&before, &after);
    if fields.is_empty() {
        Plan::Nothing
    } else {
        Plan::Fields(fields)
    }
}

// ── core/site/network-edit.ts ───────────────────────────────────────────────

/// `committedEditable`: none for a file that cannot be read or decoded.
fn committed_editable(c: &Committed) -> Option<Editable> {
    match c {
        Committed::Missing => Some(Editable::empty()),
        Committed::Unreadable => None,
        Committed::Read(text) => body(text).as_ref().map(editable_of),
    }
}

/// `view`: `{ committed, desired, changes, blocked }`.
fn view(committed: &Committed, member: Option<&J>) -> J {
    let base = committed_editable(committed);
    let p = plan(committed, member);
    let desired = decode_editable(member)
        .or_else(|| base.clone())
        .unwrap_or_else(Editable::empty);
    let (changes, blocked) = match p {
        Plan::Fields(f) => (J::Arr(f.iter().map(|w| jstr(w)).collect()), J::Null),
        Plan::Nothing => (J::Arr(vec![]), J::Null),
        Plan::Blocked(why) => (J::Arr(vec![]), jstr(why)),
    };
    J::Obj(vec![
        (u("committed"), base.map_or(J::Null, |b| b.value())),
        (u("desired"), desired.value()),
        (u("changes"), changes),
        (u("blocked"), blocked),
    ])
}

/// `memberOf`: the draft's member, undecoded; None when there is none.
fn member_of_draft(value: Option<&J>) -> Option<&J> {
    own(value?, &u(MEMBER)).filter(|_| is_obj(value))
}

/// `readCommittedNetwork`: `<site>/network.json`, as the checkout holds it.
async fn committed_network() -> Result<Committed, OpError> {
    let file = site_dir().ok_or(OpError::Failed)?.join("network.json");
    Ok(match tokio::fs::read(&file).await {
        // `readFile(…, 'utf8')` replaces what is not UTF-8.
        Ok(bytes) => Committed::Read(String::from_utf8_lossy(&bytes).into_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Committed::Missing,
        Err(_) => Committed::Unreadable,
    })
}

/// `draftStore(ctx).read()`: the stored value and its revision; the 500
/// while the store does not own the draft, or for a document that is no JSON.
fn read_draft() -> Result<(Option<J>, i64), OpError> {
    let d = store()?.draft_read().map_err(|_| OpError::Failed)?;
    if d.owner != Owner::Store {
        return Err(OpError::Failed);
    }
    let value = match d.document {
        None => None,
        Some(bytes) => {
            let text = String::from_utf8(bytes).map_err(|_| OpError::Failed)?;
            Some(reports::parse(&text).ok_or(OpError::Failed)?)
        }
    };
    Ok((value, d.revision))
}

/// `network.draft` (`networkDraft`): no input read.
pub(in crate::service::web) fn network_draft_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        ignored(input);
        let draft = tokio::task::spawn_blocking(read_draft);
        let committed = committed_network().await?;
        let (value, _) = draft.await.map_err(|_| OpError::Failed)??;
        raw_j(&view(&committed, member_of_draft(value.as_ref())))
    })
}

// ── the edit ────────────────────────────────────────────────────────────────

/// `NetworkEdit`, as `isNetworkEdit` (server/connectivity.ts) admits it.
#[derive(Clone, Debug, PartialEq)]
enum Edit {
    Run {
        id: String,
        exit: Option<String>,
    },
    App {
        id: String,
        exit: Option<String>,
    },
    Proxy {
        id: String,
        peer: Option<String>,
    },
    AddExit {
        name: String,
        vault: String,
        key_expiry: String,
        reminder_dates: Vec<String>,
    },
    RemoveExit {
        name: String,
    },
}
/// `isText`: 1 to 200 UTF-16 units.
fn is_text(v: Option<&Value>) -> Option<String> {
    let s = v?.as_str()?;
    (1..=200)
        .contains(&s.encode_utf16().count())
        .then(|| s.to_owned())
}
/// `isTextOrNull`: Some(None) for null.
fn is_text_or_null(v: Option<&Value>) -> Option<Option<String>> {
    match v? {
        Value::Null => Some(None),
        other => is_text(Some(other)).map(Some),
    }
}
fn decode_edit(v: &Value) -> Option<Edit> {
    let e = v.as_object()?;
    let mut keys: Vec<&str> = e.keys().map(String::as_str).collect();
    keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    let keys = keys.join(",");
    let get = |k: &str| e.get(k);
    match e.get("kind")?.as_str()? {
        kind @ ("run" | "app") if keys == "exit,id,kind" => {
            let (id, exit) = (is_text(get("id"))?, is_text_or_null(get("exit"))?);
            Some(if kind == "run" {
                Edit::Run { id, exit }
            } else {
                Edit::App { id, exit }
            })
        }
        "proxy" if keys == "id,kind,peer" => Some(Edit::Proxy {
            id: is_text(get("id"))?,
            peer: is_text_or_null(get("peer"))?,
        }),
        "addExit" if keys == "keyExpiry,kind,name,reminderDates,vault" => {
            let dates = get("reminderDates")?.as_array()?;
            if dates.len() > 12 {
                return None;
            }
            Some(Edit::AddExit {
                name: is_text(get("name"))?,
                vault: is_text(get("vault"))?,
                key_expiry: is_text(get("keyExpiry"))?,
                reminder_dates: dates
                    .iter()
                    .map(|d| is_text(Some(d)))
                    .collect::<Option<_>>()?,
            })
        }
        "removeExit" if keys == "kind,name" => Some(Edit::RemoveExit {
            name: is_text(get("name"))?,
        }),
        _ => None,
    }
}

/// `SLUG`: `^[a-z][a-z0-9-]{0,52}$`.
fn slug(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=53).contains(&b.len())
        && b[0].is_ascii_lowercase()
        && b[1..]
            .iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}
/// `isDate`: `YYYY-MM-DD` of a day the calendar has.
fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let digits = |r: std::ops::Range<usize>| -> Option<u32> {
        let part = &s[r];
        part.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| part.parse().ok())
            .flatten()
    };
    let (Some(y), Some(m), Some(d)) = (digits(0..4), digits(5..7), digits(8..10)) else {
        return false;
    };
    if !(1000..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return false;
    }
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = match m {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    d <= days
}

/// The built facts: the `connectivity` export's `data`.
struct Facts(J);
impl Facts {
    fn part(&self, k: &str) -> &J {
        // `readFacts` checked all three are objects.
        own(&self.0, &u(k)).unwrap_or(&J::Null)
    }
}
/// `readFacts`: `<export>/connectivity.json`, domain `connectivity`, schema
/// 1, with `exits`, `runs` and `proxies` objects. None when it is not.
async fn read_facts(export: Option<&std::path::Path>) -> Option<Facts> {
    let bytes = tokio::fs::read(export?.join("connectivity.json"))
        .await
        .ok()?;
    let raw = reports::parse(&String::from_utf8_lossy(&bytes))?;
    fields(&raw)?;
    if own(&raw, &u("domain")) != Some(&jstr("connectivity"))
        || own(&raw, &u("schemaVersion")) != Some(&J::Num(1.0))
    {
        return None;
    }
    let data = own(&raw, &u("data"))?;
    for k in ["exits", "runs", "proxies"] {
        if !is_obj(own(data, &u(k))) {
            return None;
        }
    }
    Some(Facts(data.clone()))
}

/// `applyEdit`: one edit laid over the current parts. None where the app
/// throws (its sentence, or a `TypeError` on a fact of the wrong shape).
fn apply_edit(current: &Editable, edit: &Edit, facts: &Facts) -> Option<Editable> {
    let mut exits = current.exits.clone();
    let mut overrides = current.overrides.clone();
    let mut put = |key: &str, id: &str, value: Option<J>| {
        let key = u(key);
        let mut s = section(&overrides, &key).into_owned();
        match value {
            None => delete(&mut s, &u(id)),
            Some(v) => put_member(&mut s, &u(id), v),
        }
        if fields(&s).is_some_and(Vec::is_empty) {
            delete(&mut overrides, &key);
        } else {
            put_member(&mut overrides, &key, s);
        }
    };
    let exit_row = |exit: &str| J::Obj(vec![(u("exit"), jstr(exit))]);
    let runs = facts.part("runs");
    match edit {
        Edit::Run { id, exit } => {
            let run = lookup(runs, &u(id));
            if matches!(run, Lookup::Missing) {
                return None;
            }
            if let Some(exit) = exit {
                if !includes(member_of(&run, "eligible")?, &u(exit))? {
                    return None;
                }
            }
            put("runs", id, exit.as_deref().map(exit_row));
        }
        Edit::App { id, exit } => {
            let mut matched = Vec::new();
            for (run_id, r) in fields(runs)? {
                let found = Lookup::Own(r);
                let app = member_of(&found, "app")?;
                if app == Some(&jstr(id)) {
                    matched.push((run_id, found));
                }
            }
            if matched.is_empty() {
                return None;
            }
            if let Some(exit) = exit {
                for (_, r) in &matched {
                    if !includes(member_of(r, "eligible")?, &u(exit))? {
                        return None;
                    }
                }
            }
            put("apps", id, exit.as_deref().map(exit_row));
        }
        Edit::Proxy { id, peer } => {
            if !matches!(lookup(runs, &u(id)), Lookup::Missing) {
                return None;
            }
            let client = lookup(facts.part("proxies"), &u(id));
            if matches!(client, Lookup::Missing) {
                return None;
            }
            if let Some(peer) = peer {
                if !includes(member_of(&client, "allowed")?, &u(peer))? {
                    return None;
                }
            }
            put("proxies", id, peer.as_deref().map(jstr));
        }
        Edit::AddExit {
            name,
            vault,
            key_expiry,
            reminder_dates,
        } => {
            if !slug(name) || name.ends_with("-exporter") || has(&exits, &u(name)) || !slug(vault) {
                return None;
            }
            let taken = fields(&exits)?
                .iter()
                .any(|(_, row)| is_obj(Some(row)) && own(row, &u("vault")) == Some(&jstr(vault)));
            if taken || !is_date(key_expiry) {
                return None;
            }
            let before = |d: &String| is_date(d) && d.encode_utf16().lt(key_expiry.encode_utf16());
            if reminder_dates.is_empty() || !reminder_dates.iter().all(before) {
                return None;
            }
            let row = J::Obj(vec![
                (u("keyExpiry"), jstr(key_expiry)),
                (
                    u("reminderDates"),
                    J::Arr(reminder_dates.iter().map(|d| jstr(d)).collect()),
                ),
                (u("vault"), jstr(vault)),
            ]);
            put_member(&mut exits, &u(name), row);
        }
        Edit::RemoveExit { name } => {
            if !has(&exits, &u(name)) {
                return None;
            }
            // `facts.exits[name]?.tenants ?? []`, and its `length`.
            let tenants = match lookup(facts.part("exits"), &u(name)) {
                Lookup::Own(v @ J::Obj(_)) => own(v, &u("tenants")),
                _ => None,
            };
            let carried = match tenants {
                Some(J::Arr(a)) => !a.is_empty(),
                Some(J::Str(s)) => !s.is_empty(),
                _ => false,
            };
            if carried {
                return None;
            }
            // `named(overrides)`: the exits the runs and apps sections name.
            let named = ["runs", "apps"].iter().any(|key| {
                fields(&section(&overrides, &u(key))).is_some_and(|rows| {
                    rows.iter().any(|(_, row)| {
                        is_obj(Some(row)) && own(row, &u("exit")) == Some(&jstr(name))
                    })
                })
            });
            if named {
                return None;
            }
            delete(&mut exits, &u(name));
        }
    }
    Some(Editable { exits, overrides })
}

/// `changesBetween(site.committed, site.desired)` is empty: no editable
/// field differs (`sameValue`, keys sorted).
fn site_unchanged(committed: Option<&Value>, desired: &Value) -> bool {
    let Some(committed) = committed else {
        return false;
    };
    let js = |v: Option<&Value>| v.and_then(|v| reports::parse(&v.to_string()));
    EDITABLE.iter().all(|f| {
        let field = crate::controller::api::apply::site_edit::get_field;
        same(
            js(field(committed, f)).as_ref(),
            js(field(desired, f)).as_ref(),
        )
    })
}

/// What one attempt of a save wrote, or why it did not.
enum Saved {
    Written(J),
    Conflict,
}

/// `network.save_network_edit` (`saveNetworkEdit`): one edit into the site
/// draft. The member is dropped when the parts equal the committed ones, and
/// the whole draft when nothing else is in it either.
pub(in crate::service::web) fn save_network_edit_entry(ctx: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let edit = decode_edit(&input).ok_or(OpError::Invalid)?;
        // Granted to this request, and never beside the app.
        actor()?;
        let facts = read_facts(ctx.export.as_deref())
            .await
            .ok_or(OpError::Failed)?;
        let facts = std::sync::Arc::new(facts);
        for _ in 0..SAVE_ATTEMPTS {
            let (value, revision) = tokio::task::spawn_blocking(read_draft)
                .await
                .map_err(|_| OpError::Failed)??;
            let committed = committed_network().await?;
            let site = api(|a| a.site_edit()).await?.map_err(|_| OpError::Failed)?;
            let (stored, bytes) = save_once(
                &edit,
                &facts,
                &committed,
                value,
                site.committed.as_ref(),
                &site.desired,
            )?;
            let write = tokio::task::spawn_blocking(move || {
                store()?
                    .draft_write(revision, bytes.as_deref().map(str::as_bytes), "app")
                    .map_err(|_| OpError::Failed)
            })
            .await
            .map_err(|_| OpError::Failed)??;
            match written(write, &committed, stored)? {
                Saved::Written(answer) => return raw_j(&answer),
                Saved::Conflict => continue,
            }
        }
        Err(OpError::Failed)
    })
}

/// One attempt's document: the draft as it should be stored (None: dropped)
/// and its text. Err where the app throws.
fn save_once(
    edit: &Edit,
    facts: &Facts,
    committed: &Committed,
    value: Option<J>,
    site_committed: Option<&Value>,
    site_desired: &Value,
) -> Result<(Option<J>, Option<String>), OpError> {
    let base = committed_editable(committed).ok_or(OpError::Failed)?;
    let current = match member_of_draft(value.as_ref()) {
        None => base.clone(),
        Some(m) => decode_editable(Some(m)).ok_or(OpError::Failed)?,
    };
    let next = apply_edit(&current, edit, facts).ok_or(OpError::Failed)?;
    let mut doc = match value {
        Some(v @ J::Obj(_)) => v,
        _ => reports::parse(&site_desired.to_string()).ok_or(OpError::Failed)?,
    };
    let unchanged = same(Some(&next.value()), Some(&base.value()));
    if unchanged {
        delete(&mut doc, &u(MEMBER));
    } else {
        put_member(&mut doc, &u(MEMBER), next.value());
    }
    let stored = (!(unchanged && site_unchanged(site_committed, site_desired))).then_some(doc);
    let bytes = stored.as_ref().map(|d| reports::stringify(Some(d)));
    Ok((stored, bytes))
}

/// A write's outcome: the view of what was stored, another attempt, or the
/// 500 when the store no longer owns the draft.
fn written(write: Write, committed: &Committed, stored: Option<J>) -> Result<Saved, OpError> {
    match write {
        Write::Written { .. } => Ok(Saved::Written(view(
            committed,
            member_of_draft(stored.as_ref()),
        ))),
        Write::Conflict { .. } => Ok(Saved::Conflict),
        Write::NotOwner { .. } => Err(OpError::Failed),
    }
}

#[cfg(test)]
mod tests;
