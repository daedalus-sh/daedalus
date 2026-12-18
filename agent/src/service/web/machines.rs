//! Area 6.3's reads, answered beside Node (wave 6.3.2) from what the
//! controller itself holds: its API's own state, asked in-process through
//! the same verbs Node asks over the socket, and the passive copy of the
//! game history the mirror keeps in the store (`service/history.rs`).
//!
//! | operation                    | Node                                        | here                         |
//! |------------------------------|---------------------------------------------|------------------------------|
//! | `claude.action`              | `fetchClaudeActionFn` → `actions.get`       | `actions.get`, in-process    |
//! | `providers.provider_action`  | `fetchProviderActionFn` → `actions.get`     | `actions.get`, in-process    |
//! | `nodes.session_host`         | `readSessionHost` → `santree.status`        | `santree.status`, its line   |
//! | `league.history`             | `readGames` over league_games and _latest   | the store's copy of both     |
//!
//! Writes stay with Node (spec 4): nothing here changes a machine, a table
//! or a file. Every reply is the bytes Node writes; `own_fields` lists what
//! each side answers from its own source, with the reason.
use super::operations::{ignored, input, output, Context, OpError, Reply};
use super::reports::{number, parse, stringify, J};
use crate::api::wire::{ActionQuery, ApiRequest};
use crate::controller::api::Api;
use crate::ipc::rpc::{ApiError, ErrorCode};
use daedalus_store::history::read::{Field, Reader};
use daedalus_store::history::Table;
use serde::{Deserialize, Serialize};
use serde_json::{value::RawValue, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

/// What the handlers read, given once when the controller opens its doors.
struct Sources {
    /// The controller's API, called in-process: the very methods Node calls.
    api: Option<Arc<Api>>,
    /// The store file the history mirror keeps (`DAEDALUS_CONTROLLER_STORE`).
    store: Option<PathBuf>,
    /// One read-only connection to it, opened on first use and dropped on
    /// an error, so the next read opens it afresh.
    reader: Mutex<Option<Reader>>,
}
static SOURCES: OnceLock<Sources> = OnceLock::new();

/// Called once by the controller (`service/controller.rs`), before the web
/// front serves: without it every handler here fails, as a 500.
pub(in crate::service) fn provide(api: Option<Arc<Api>>) {
    let _ = SOURCES.set(Sources {
        api,
        store: std::env::var_os("DAEDALUS_CONTROLLER_STORE").map(PathBuf::from),
        reader: Mutex::new(None),
    });
}

/// In tests, what the handlers read instead of the controller's API and the
/// mirror's store: canned answers by method, and a store file of their own.
#[cfg(test)]
pub(super) type Answer = Box<dyn Fn(&ApiRequest) -> Result<Box<RawValue>, ApiError> + Send + Sync>;
#[cfg(test)]
pub(super) type Vendor =
    Box<dyn Fn(&daedalus_queries::release::wire::Request) -> Option<String> + Send + Sync>;
#[cfg(test)]
pub(super) struct Fake {
    pub(super) answer: Answer,
    /// The feed reader: its reply to one request, none for no reply.
    pub(super) vendor: Vendor,
    pub(super) store: PathBuf,
}
#[cfg(test)]
tokio::task_local! {
    pub(super) static FAKE: Fake;
}

/// The controller's API itself, for a caller already on a blocking thread
/// (`machine_writes`): none before `provide`, or on a build without it.
pub(super) fn api() -> Option<Arc<Api>> {
    SOURCES.get().and_then(|s| s.api.clone())
}

/// One API method, on a blocking thread (the registry takes locks).
pub(super) async fn call(request: ApiRequest) -> Result<Result<Box<RawValue>, ApiError>, OpError> {
    #[cfg(test)]
    if let Ok(answer) = FAKE.try_with(|f| (f.answer)(&request)) {
        return Ok(answer);
    }
    let api = SOURCES
        .get()
        .and_then(|s| s.api.clone())
        .ok_or(OpError::Failed)?;
    tokio::task::spawn_blocking(move || api.call(request))
        .await
        .map_err(|_| OpError::Failed)
}

// ── actions.get ─────────────────────────────────────────────────────────────

/// `NODE_ID` in `app/src/lib/contract/fields.ts`, as the API checks it too.
pub(super) fn node_id(id: &str) -> bool {
    crate::api::wire::valid_node_id(id)
}

/// `claude.action` (`app/src/server/claude.ts`): `{ node?: id | null,
/// request }`, null node being the box's own session.
pub(super) async fn claude_action(value: Value) -> Reply {
    #[derive(Deserialize)]
    struct In {
        #[serde(default)]
        node: Option<String>,
        request: String,
    }
    let In { node, request } = input(value)?;
    if node.as_deref().is_some_and(|n| !node_id(n)) {
        return Err(OpError::Invalid);
    }
    action(call(ApiRequest::ActionsGet(ActionQuery { node, request })).await?)
}

/// `providers.provider_action` (`app/src/server/providers.ts`): `{ machine,
/// request }`, the request not blank.
pub(super) async fn provider_action(value: Value) -> Reply {
    #[derive(Deserialize)]
    struct In {
        machine: String,
        request: String,
    }
    let In { machine, request } = input(value)?;
    // `nonBlankField`: JavaScript's `trim`, which also strips U+FEFF.
    let blank = request.chars().all(js_space);
    if !node_id(&machine) || blank {
        return Err(OpError::Invalid);
    }
    action(
        call(ApiRequest::ActionsGet(ActionQuery {
            node: Some(machine),
            request,
        }))
        .await?,
    )
}

/// Node returns the answer as its wire decoder rebuilt it (`{state,
/// detail}`, or null), the order the controller writes it in; an error is
/// its 500.
fn action(answer: Result<Box<RawValue>, ApiError>) -> Reply {
    answer.map_err(|_| OpError::Failed)
}

/// What JavaScript's `trim` strips: White_Space but U+0085, and U+FEFF.
pub(super) fn js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

// ── santree.status ──────────────────────────────────────────────────────────

/// `nodes.session_host` (`app/src/server/nodes.ts`, `readSessionHost`).
/// Node declares no input.
pub(super) async fn session_host(value: Value) -> Reply {
    ignored(value);
    session_host_line(call(ApiRequest::SantreeStatus).await?)
}

/// `sessionHostLine` and `readSessionHost` (`app/src/host/session-host.ts`):
/// null where the box has no session host, a line saying why when the
/// controller could not read it.
pub(super) fn session_host_line(answer: Result<Box<RawValue>, ApiError>) -> Reply {
    #[derive(Deserialize)]
    struct Status {
        state: State,
        version: Option<String>,
        restart_pending: bool,
        live_ptys: u32,
        connections: Vec<Connections>,
        error: Option<String>,
    }
    #[derive(Deserialize, Clone, Copy, PartialEq)]
    #[serde(rename_all = "lowercase")]
    enum State {
        Running,
        Stale,
        Stopped,
        Missing,
    }
    #[derive(Deserialize)]
    struct Connections {
        node: String,
        name: Option<String>,
        count: u32,
    }
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Line {
        chip: &'static str,
        tone: &'static str,
        version: Option<String>,
        facts: Vec<String>,
        restart_pending: bool,
        confirm: String,
        error: Option<String>,
    }
    fn plural(n: u32, one: &str) -> String {
        format!("{n} {one}{}", if n == 1 { "" } else { "s" })
    }
    let s: Status = match answer {
        Ok(raw) => serde_json::from_str(raw.get()).map_err(|_| OpError::Failed)?,
        Err(e) if e.code == ErrorCode::Unsupported => return output(&()),
        Err(e) => {
            return output(&Line {
                chip: "unknown",
                tone: "muted",
                version: None,
                facts: vec![],
                restart_pending: false,
                confirm: "Restarting the session host ends every live terminal.".into(),
                error: Some(e.msg),
            });
        }
    };
    let (chip, tone) = match s.state {
        State::Running => ("running", "ok"),
        State::Stale => ("not answering", "warn"),
        State::Stopped => ("stopped", "bad"),
        State::Missing => ("not running", "bad"),
    };
    let up = matches!(s.state, State::Running | State::Stale);
    let mut facts = vec![];
    if up {
        facts.push(plural(s.live_ptys, "live terminal"));
        facts.push(if s.connections.is_empty() {
            "no machine connected".into()
        } else {
            s.connections
                .iter()
                .map(|c| format!("{} ({})", c.name.as_ref().unwrap_or(&c.node), c.count))
                .collect::<Vec<_>>()
                .join(", ")
        });
    }
    let live = if up { s.live_ptys } else { 0 };
    output(&Line {
        chip,
        tone,
        version: s.version,
        facts,
        restart_pending: s.restart_pending,
        confirm: if live == 0 {
            "No terminal is live, so restarting the session host ends nothing.".into()
        } else {
            format!(
                "Restarting the session host ends {}.",
                plural(live, "live terminal")
            )
        },
        error: s.error,
    })
}

// ── league.history, from the passive copy ──────────────────────────────────

/// `readGames`'s default: the newest fifty.
const GAMES_LISTED: usize = 50;
/// The champion list whose names fill a game named by id alone.
const CHAMPIONS: &str = "/lol-champions/v1/owned-champions-minimal";

/// `league.history` (`app/src/server/league.ts` → `core/league/read.ts`
/// `readGames`). Node declares no input.
pub(super) async fn league_history(value: Value) -> Reply {
    ignored(value);
    with_reader(league_games).await
}

/// `f` over the store's copy on a blocking thread, with the shared
/// read-only connection.
pub(super) async fn with_reader<T: Send + 'static>(
    f: impl FnOnce(&mut Reader) -> Result<T, OpError> + Send + 'static,
) -> Result<T, OpError> {
    #[cfg(test)]
    if let Ok(file) = FAKE.try_with(|f| f.store.clone()) {
        return tokio::task::spawn_blocking(move || {
            f(&mut Reader::open(&file).map_err(|_| OpError::Failed)?)
        })
        .await
        .map_err(|_| OpError::Failed)?;
    }
    let sources = SOURCES.get().ok_or(OpError::Failed)?;
    let file = sources.store.clone().ok_or(OpError::Failed)?;
    tokio::task::spawn_blocking(move || {
        let mut slot = sources.reader.lock().map_err(|_| OpError::Failed)?;
        if slot.is_none() {
            *slot = Some(Reader::open(&file).map_err(|_| OpError::Failed)?);
        }
        let reply = f(slot.as_mut().unwrap());
        if reply.is_err() {
            *slot = None;
        }
        reply
    })
    .await
    .map_err(|_| OpError::Failed)?
}

/// A JavaScript object built by assignment: integer-index keys iterate
/// first, ascending, the rest in insertion order.
#[derive(Default)]
struct JsObject(Vec<(String, String)>);
impl JsObject {
    fn set(&mut self, key: String, value: String) {
        match self.0.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = value,
            None => self.0.push((key, value)),
        }
    }
    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
    fn entries(&self) -> impl Iterator<Item = &(String, String)> {
        let index = |k: &str| {
            k.parse::<u32>()
                .ok()
                .filter(|n| *n != u32::MAX && n.to_string() == k)
        };
        let mut indices: Vec<_> = self
            .0
            .iter()
            .filter_map(|e| index(&e.0).map(|n| (n, e)))
            .collect();
        indices.sort_by_key(|(n, _)| *n);
        indices
            .into_iter()
            .map(|(_, e)| e)
            .chain(self.0.iter().filter(move |e| index(&e.0).is_none()))
    }
}

pub(super) fn s16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
pub(super) fn member<'a>(fields: &'a [(Vec<u16>, J)], key: &str) -> Option<&'a J> {
    let key = s16(key);
    fields.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
}
/// `obj[key] = value` on a parsed object: in place when present, else last.
pub(super) fn assign(fields: &mut Vec<(Vec<u16>, J)>, key: &str, value: J) {
    let key = s16(key);
    match fields.iter_mut().find(|(k, _)| *k == key) {
        Some(slot) => slot.1 = value,
        None => fields.push((key, value)),
    }
}
/// `String(v)` for what a property lookup does with a key.
fn property_key(v: &J) -> Option<String> {
    match v {
        J::Num(n) => Some(number(*n)),
        J::Str(s) => String::from_utf16(s).ok(),
        J::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}
/// `Date.prototype.toISOString` of a `timestamptz` as `to_jsonb` writes it,
/// which postgres-js hands over as a `Date`: to the millisecond, truncated.
pub(super) fn iso(text: &str) -> Option<String> {
    let t = chrono::DateTime::parse_from_rfc3339(text).ok()?;
    Some(
        t.with_timezone(&chrono::Utc)
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string(),
    )
}
pub(super) fn micros(text: &str) -> Option<i64> {
    Some(
        chrono::DateTime::parse_from_rfc3339(text)
            .ok()?
            .timestamp_micros(),
    )
}
fn timestamp(field: &Option<String>) -> Result<Option<String>, OpError> {
    match field.as_deref().map(parse) {
        None | Some(Some(J::Null)) => Ok(None),
        Some(Some(J::Str(s))) => String::from_utf16(&s)
            .ok()
            .as_deref()
            .and_then(iso)
            .map(Some)
            .ok_or(OpError::Failed),
        Some(_) => Err(OpError::Failed),
    }
}

fn league_games(reader: &mut Reader) -> Reply {
    league_games_limit(reader, GAMES_LISTED)
}

/// `readGames(limit)` (read.ts): the MCP tools read 200 where the tab reads 50.
#[allow(dead_code)] // league.now, next commit
pub(super) async fn league_games_up_to(limit: usize) -> Reply {
    with_reader(move |r| league_games_limit(r, limit)).await
}

fn league_games_limit(reader: &mut Reader, limit: usize) -> Reply {
    struct Row {
        at: i64,
        game_id: J,
        started: Option<String>,
        ended: Option<String>,
        summary: Vec<(Vec<u16>, J)>,
        frames: J,
        has: [bool; 3],
    }
    let read = reader.read(|view| {
        let mut games: Vec<Row> = vec![];
        let fail = || anyhow::anyhow!("league_games");
        view.rows(
            Table::LeagueGames,
            &[
                Field::Json("$.game_id"),
                Field::Json("$.started_at"),
                Field::Json("$.ended_at"),
                Field::Json("$.updated_at"),
                Field::Json("$.summary"),
                Field::Json("$.frames"),
                Field::Present("$.detail"),
                Field::Present("$.timeline"),
                Field::Present("$.eog"),
            ],
            |v| {
                let text = |i: usize| match v[i].as_deref().map(parse) {
                    Some(Some(J::Str(s))) => String::from_utf16(&s).ok(),
                    _ => None,
                };
                // coalesce(started_at, updated_at): the order of the list.
                let at = text(1)
                    .or_else(|| text(3))
                    .as_deref()
                    .and_then(micros)
                    .ok_or_else(fail)?;
                let Some(J::Obj(summary)) = v[4].as_deref().and_then(parse) else {
                    return Err(fail());
                };
                games.push(Row {
                    at,
                    game_id: v[0].as_deref().and_then(parse).ok_or_else(fail)?,
                    started: timestamp(&v[1]).map_err(|_| fail())?,
                    ended: timestamp(&v[2]).map_err(|_| fail())?,
                    summary,
                    frames: v[5].as_deref().and_then(parse).ok_or_else(fail)?,
                    has: [v[6].is_some(), v[7].is_some(), v[8].is_some()],
                });
                Ok(())
            },
        )?;
        // championNames over every machine's newest champion list, merged
        // in the order the machines come (Object.assign).
        let mut names = JsObject::default();
        view.rows(
            Table::LeagueLatest,
            &[
                Field::Json("$.kind"),
                Field::Json("$.key"),
                Field::Json("$.body"),
            ],
            |v| {
                let is = |i: usize, want: &str| {
                    matches!(v[i].as_deref().map(parse), Some(Some(J::Str(s))) if s == s16(want))
                };
                if !(is(0, "lcu") && is(1, CHAMPIONS)) {
                    return Ok(());
                }
                if let Some(J::Arr(items)) = v[2].as_deref().and_then(parse) {
                    for item in &items {
                        // `c.id` on null throws in Node: a failed read.
                        let J::Obj(c) = item else {
                            if matches!(item, J::Null) {
                                return Err(fail());
                            }
                            continue;
                        };
                        if let (Some(J::Num(id)), Some(J::Str(name))) =
                            (member(c, "id"), member(c, "name"))
                        {
                            names.set(
                                number(*id),
                                String::from_utf16(name).map_err(|_| fail())?,
                            );
                        }
                    }
                }
                Ok(())
            },
        )?;
        let mut storage = vec![];
        for table in [Table::LeagueLatest, Table::LeagueGames, Table::LeagueFrames] {
            let (rows, bytes) = view.size(table)?;
            storage.push((table.name(), bytes, rows));
        }
        Ok((games, names, storage))
    });
    let Ok(Some((_, (mut games, names, storage)))) = read else {
        return Err(OpError::Failed);
    };
    // The lowest id for a name: special modes add copies (Warwick 60019).
    let mut ids: Vec<(&str, f64)> = vec![];
    for (k, v) in names.entries() {
        if !ids.iter().any(|(name, _)| *name == v.as_str()) {
            ids.push((v.as_str(), k.parse().map_err(|_| OpError::Failed)?));
        }
    }
    games.sort_by_key(|g| std::cmp::Reverse(g.at));
    games.truncate(limit);
    let key = |k: &str| (s16(k), J::Null);
    let text = |s: &Option<String>| s.as_deref().map_or(J::Null, |s| J::Str(s16(s)));
    let list = games
        .into_iter()
        .map(|mut g| {
            let id = member(&g.summary, "championId")
                .cloned()
                .filter(|v| !matches!(v, J::Null));
            let champion = member(&g.summary, "champion")
                .cloned()
                .filter(|v| !matches!(v, J::Null));
            let name = champion.clone().unwrap_or_else(|| {
                id.as_ref()
                    .and_then(property_key)
                    .and_then(|k| names.get(&k))
                    .map_or(J::Null, |n| J::Str(s16(n)))
            });
            let found = id.unwrap_or_else(|| match &champion {
                Some(J::Str(c)) => ids
                    .iter()
                    .find(|(n, _)| s16(n) == *c)
                    .map_or(J::Null, |(_, k)| J::Num(*k)),
                _ => J::Null,
            });
            assign(&mut g.summary, "champion", name);
            assign(&mut g.summary, "championId", found);
            let mut fields = vec![
                key("gameId"),
                key("startedAt"),
                key("endedAt"),
                key("summary"),
                key("frames"),
                key("has"),
            ];
            fields[0].1 = g.game_id;
            fields[1].1 = text(&g.started);
            fields[2].1 = text(&g.ended);
            fields[3].1 = J::Obj(g.summary);
            fields[4].1 = g.frames;
            fields[5].1 = J::Obj(
                ["detail", "timeline", "eog"]
                    .iter()
                    .zip(g.has)
                    .map(|(k, b)| (s16(k), J::Bool(b)))
                    .collect(),
            );
            J::Obj(fields)
        })
        .collect();
    let storage = storage
        .into_iter()
        .map(|(table, bytes, rows)| {
            J::Obj(vec![
                (s16("table"), J::Str(s16(table))),
                (s16("bytes"), J::Num(bytes as f64)),
                (s16("rows"), J::Num(rows as f64)),
            ])
        })
        .collect();
    let value = J::Obj(vec![
        (s16("games"), J::Arr(list)),
        (s16("storage"), J::Arr(storage)),
    ]);
    RawValue::from_string(stringify(Some(&value))).map_err(|_| OpError::Failed)
}

// ── the registry's entries (operations.rs `HANDLERS`) ──────────────────────

type Entry<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Reply> + Send + 'a>>;
pub(super) fn claude_action_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(claude_action(v))
}
pub(super) fn provider_action_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(provider_action(v))
}
pub(super) fn session_host_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(session_host(v))
}
pub(super) fn league_history_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(league_history(v))
}

// ── what each side answers from its own source ─────────────────────────────

/// Fields of a reply that describe the source that answered rather than
/// the data, so each side's is its own (spec 4: volatile fields, listed
/// with their reason):
///
/// - `league.history` `storage` (2026-12-17): the size and row count of the
///   League tables. Node reads PostgreSQL's (`pg_total_relation_size`,
///   `n_live_tup`, an estimate); the controller its store's copy. Every
///   other byte is compared; the two lists must name the same tables.
/// - `aoe.history` `storage` (2026-12-17): the same, for the Age of Empires
///   tables (aoe_clients, aoe_games, aoe_ops).
/// - `league.match` `keys` (2026-12-17): how many frames each key of the
///   game has, and their bytes. Node groups them in PostgreSQL, in no
///   order, and sizes each body as PostgreSQL stores it
///   (`pg_column_size`); the controller sizes its copy's text. Every other
///   byte is compared; the two lists must hold the same keys and counts.
///
/// True when `rust` is Node's reply byte for byte apart from those fields.
pub(super) fn own_fields(id: &str, rust: &[u8], legacy: &[u8]) -> bool {
    if id == "league.match" {
        return frame_keys(rust, legacy);
    }
    if id != "league.history" && id != "aoe.history" {
        return false;
    }
    const TAG: &[u8] = br#","storage":["#;
    let find = |body: &[u8]| body.windows(TAG.len()).rposition(|w| w == TAG);
    let (Some(r), Some(l)) = (find(rust), find(legacy)) else {
        return false;
    };
    if rust[..r] != legacy[..l] {
        return false;
    }
    // The array, then the value's and the envelope's closing braces.
    let tables = |tail: &[u8]| -> Option<Vec<String>> {
        let tail = tail.strip_suffix(b"}}")?;
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        #[allow(dead_code)]
        struct Size {
            table: String,
            bytes: f64,
            rows: f64,
        }
        let mut names: Vec<String> = serde_json::from_slice::<Vec<Size>>(tail)
            .ok()?
            .into_iter()
            .map(|s| s.table)
            .collect();
        names.sort();
        Some(names)
    };
    let at = TAG.len() - 1;
    matches!(
        (tables(&rust[r + at..]), tables(&legacy[l + at..])),
        (Some(a), Some(b)) if a == b
    )
}

/// `league.match` beside Node: the replies equal with `keys` emptied, and
/// the two `keys` lists name the same (kind, key, count)s.
fn frame_keys(rust: &[u8], legacy: &[u8]) -> bool {
    type Keys = Vec<(Vec<u16>, Vec<u16>, u64)>;
    // The reply with its `keys` taken out, and what they held.
    let split = |body: &[u8]| -> Option<(String, Keys)> {
        let text = std::str::from_utf8(body).ok()?;
        let mut envelope = parse(text)?;
        // Only a reply this model writes back as it came is compared.
        if stringify(Some(&envelope)) != text {
            return None;
        }
        let J::Obj(fields) = &mut envelope else {
            return None;
        };
        let (_, J::Obj(value)) = fields.iter_mut().find(|(k, _)| *k == s16("value"))? else {
            return None;
        };
        let (_, J::Arr(items)) = value.iter_mut().find(|(k, _)| *k == s16("keys"))? else {
            return None;
        };
        let mut keys = vec![];
        for item in std::mem::take(items) {
            let J::Obj(m) = item else { return None };
            let names: Vec<String> = m.iter().map(|(k, _)| String::from_utf16_lossy(k)).collect();
            if names != ["kind", "key", "count", "bytes"] {
                return None;
            }
            match (&m[0].1, &m[1].1, &m[2].1, &m[3].1) {
                (J::Str(kind), J::Str(key), J::Num(count), J::Num(_) | J::Null)
                    if count.fract() == 0.0 && *count >= 0.0 =>
                {
                    keys.push((kind.clone(), key.clone(), *count as u64));
                }
                _ => return None,
            }
        }
        keys.sort();
        Some((stringify(Some(&envelope)), keys))
    };
    matches!((split(rust), split(legacy)), (Some(a), Some(b)) if a == b)
}
#[cfg(test)]
mod tests {
    use super::super::operations::envelope;
    use super::*;
    use daedalus_store::history::{Change, Checkpoint};

    fn fixture() -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/service/web/fixtures/machines.json");
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }
    /// The controller's answer as the fixture names it: its `ok`, or its error.
    fn answer(case: &Value) -> Result<Box<RawValue>, ApiError> {
        let a = &case["answer"];
        match a["ok"].as_str() {
            Some(ok) => Ok(RawValue::from_string(ok.into()).unwrap()),
            None => Err(serde_json::from_value(serde_json::json!({
                "code": a["err"][0], "msg": a["err"][1]
            }))
            .unwrap()),
        }
    }
    fn body(id: &str, reply: Reply) -> String {
        String::from_utf8(envelope(id, &reply.unwrap()).unwrap()).unwrap()
    }

    #[test]
    fn actions_and_the_session_host_answer_as_node() {
        let f = fixture();
        let id = f["requestId"].as_str().unwrap();
        let cases = f["cases"].as_object().unwrap();
        assert_eq!(cases.len(), 13);
        for (name, case) in cases {
            let reply = if name.starts_with("actions/") {
                action(answer(case))
            } else {
                session_host_line(answer(case))
            };
            assert_eq!(body(id, reply), case["reply"].as_str().unwrap(), "{name}");
        }
        // The controller's own serialization of an outcome, not only the
        // fixture's text of it, reaches the browser as Node sends it.
        let outcome = crate::api::wire::ActionOutcome {
            state: crate::claude::ActionState::Refused,
            detail: "no session \"x\" here — \u{1f} ✓ 😀".into(),
        };
        let raw = serde_json::value::to_raw_value(&Some(outcome)).unwrap();
        assert_eq!(
            body(id, action(Ok(raw))),
            cases["actions/refused"]["reply"].as_str().unwrap()
        );
    }

    #[tokio::test]
    async fn inputs_are_node_s() {
        // No sources here: a valid input reaches the controller and fails
        // there; an invalid one is refused before.
        let ok = serde_json::json!({"node": null, "request": "x", "extra": 1});
        assert_eq!(claude_action(ok).await.unwrap_err(), OpError::Failed);
        let absent = serde_json::json!({"request": "x"});
        assert_eq!(claude_action(absent).await.unwrap_err(), OpError::Failed);
        for bad in [
            serde_json::json!({"node": "ABC", "request": "x"}),
            serde_json::json!({"node": null}),
            serde_json::json!(null),
        ] {
            assert_eq!(claude_action(bad).await.unwrap_err(), OpError::Invalid);
        }
        let machine = "0123456789abcdef";
        for bad in [
            serde_json::json!({"machine": machine, "request": " \u{feff}\t"}),
            serde_json::json!({"machine": "x", "request": "r"}),
        ] {
            assert_eq!(provider_action(bad).await.unwrap_err(), OpError::Invalid);
        }
        let ok = serde_json::json!({"machine": machine, "request": "\u{85}"});
        assert_eq!(provider_action(ok).await.unwrap_err(), OpError::Failed);
        // No input declared: what they are given is ignored, as Node does.
        let given = || serde_json::json!({"x": 1});
        assert_ne!(session_host(given()).await.err(), Some(OpError::Invalid));
        assert_ne!(league_history(given()).await.err(), Some(OpError::Invalid));
    }

    #[test]
    fn league_history_answers_as_node_from_the_copy() {
        let f = fixture();
        let history = &f["history"];
        let dir = std::env::temp_dir().join(format!("machines-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("core.sqlite");
        let images = |key: &str, table: Table| -> Vec<(Table, String)> {
            history[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| (table, t.as_str().unwrap().to_owned()))
                .collect()
        };
        let mut rows = images("games", Table::LeagueGames);
        rows.extend(images("latest", Table::LeagueLatest));
        let changes: Vec<Change<'_>> = rows
            .iter()
            .map(|(table, json)| Change {
                table: *table,
                json,
                delete: false,
            })
            .collect();
        let mut store = daedalus_store::Store::open(&file).unwrap();
        // Before the first seed the copy cannot answer.
        let mut reader = Reader::open(&file).unwrap();
        assert_eq!(league_games(&mut reader).unwrap_err(), OpError::Failed);
        store
            .seed_history(
                Checkpoint {
                    epoch: [1; 16],
                    position: 9,
                },
                &changes,
            )
            .unwrap();
        let id = f["requestId"].as_str().unwrap();
        let rust = body(id, league_games(&mut reader));
        let node = history["reply"].as_str().unwrap();
        // Apart from the source's own sizes, byte for byte.
        assert_ne!(rust, node);
        assert!(own_fields(
            "league.history",
            rust.as_bytes(),
            node.as_bytes()
        ));
        assert!(!own_fields("league.history", rust.as_bytes(), b"{}"));
        assert!(!own_fields(
            "league.timezones",
            rust.as_bytes(),
            node.as_bytes()
        ));
        let altered = node.replacen("Annie", "Annie2", 1);
        assert!(!own_fields(
            "league.history",
            rust.as_bytes(),
            altered.as_bytes()
        ));
        let fewer = node.replacen(
            r#"{"table":"league_frames""#,
            r#"{"table":"league_framez""#,
            1,
        );
        assert!(!own_fields(
            "league.history",
            rust.as_bytes(),
            fewer.as_bytes()
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_games_frame_keys_are_compared_without_order_or_bytes() {
        let reply = |keys: &str, t: &str| {
            format!(
                r#"{{"version":1,"requestId":"r","value":{{"gameId":1,"series":[{{"t":{t}}}],"keys":[{keys}],"bodies":{{"live":{{"keys":[]}}}}}}}}"#
            )
        };
        let a = r#"{"kind":"live","key":"/l","count":3,"bytes":90}"#;
        let b = r#"{"kind":"lcu","key":"/s","count":1,"bytes":null}"#;
        let node = reply(&format!("{a},{b}"), "1.5");
        let same = |rust: String| own_fields("league.match", rust.as_bytes(), node.as_bytes());
        assert!(same(reply(
            &format!("{b},{}", a.replace("90", "71")),
            "1.5"
        )));
        assert!(!same(reply(
            &format!("{b},{}", a.replace("3,", "4,")),
            "1.5"
        )));
        assert!(!same(reply(a, "1.5")));
        assert!(!same(reply(&format!("{a},{b}"), "2")));
        // A reply this model would not write back as it came is not compared.
        assert!(!same(reply(&format!("{a},{b}"), "1.50")));
        assert!(!own_fields("league.match", b"null", b"null"));
    }
}
