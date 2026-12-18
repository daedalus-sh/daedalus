//! What the League MCP tools (`mcp/league.rs`, `core/league/assist.ts`)
//! read from the frames: the machine to answer about and the lookups every
//! tool wants of it (`machineOf`, `machine()`), over the same frames
//! `league.now` reads (memory over the copy's `league_latest`).
use super::super::super::machines::with_reader;
use super::super::super::operations::OpError;
use super::super::super::reports::{parse, J};
use super::super::Latest;
use super::{a, at, copied, machines, n, o, s, LIVE_KEY, PHASE_KEYS};

const CHAMPIONS: &str = super::CHAMPIONS;

/// One machine's newest frames, with the lookups every tool wants.
pub(in crate::service::web) struct Machine {
    pub(in crate::service::web) id: String,
    frames: Vec<(Latest, J)>,
    /// `client.running === true ? s(client.phase) : null`.
    pub(in crate::service::web) phase: Option<Vec<u16>>,
    pub(in crate::service::web) running: bool,
    /// Champion id → name, by assignment (`names[id] = name`).
    names: Vec<(f64, Vec<u16>)>,
    /// Champion name → classes, the first copy's.
    kinds: Vec<(Vec<u16>, Vec<Vec<u16>>)>,
    pub(in crate::service::web) patch: Option<String>,
    #[allow(dead_code)] // the shop's catalogue, next commit
    pub(in crate::service::web) locale: String,
    /// `screenMeta(m.id, 'game')`: when, width and height of the newest picture.
    pub(in crate::service::web) screen: Option<(String, f64, f64)>,
}

impl Machine {
    /// `m.body(kind, key)`: the newest body, null when none.
    pub(in crate::service::web) fn body(&self, kind: &str, key: &str) -> &J {
        self.frames
            .iter()
            .find(|(f, _)| f.kind == kind && f.key == key)
            .map_or(&J::Null, |(_, b)| b)
    }
    /// `m.names[id]`.
    pub(in crate::service::web) fn name(&self, id: f64) -> Option<&[u16]> {
        self.names
            .iter()
            .find(|(k, _)| *k == id)
            .map(|(_, v)| v.as_slice())
    }
    /// `m.kinds[name]`.
    pub(in crate::service::web) fn kinds(&self, name: &[u16]) -> Option<&[Vec<u16>]> {
        self.kinds
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_slice())
    }
    /// Whether a game is being played (`m.body('live', LIVE_KEY) !== null`).
    pub(in crate::service::web) fn live(&self) -> bool {
        *self.body("live", LIVE_KEY) != J::Null
    }
}

fn phase_key(name: &str) -> &'static str {
    PHASE_KEYS
        .iter()
        .find(|(k, _)| *k == name)
        .map_or("", |(_, v)| v)
}

/// `machineOf(id, frames)`.
pub(in crate::service::web) fn machine_of(
    id: String,
    frames: Vec<Latest>,
) -> Result<Machine, OpError> {
    let mut parsed = vec![];
    for f in frames {
        let body = parse(&f.body).ok_or(OpError::Failed)?;
        parsed.push((f, body));
    }
    let body = |kind: &str, key: &str| {
        parsed
            .iter()
            .find(|(f, _)| f.kind == kind && f.key == key)
            .map(|(_, b)| b)
    };
    let client = o(body("client", ""));
    let running = at(client, "running") == Some(&J::Bool(true));
    let mut names: Vec<(f64, Vec<u16>)> = vec![];
    let mut kinds: Vec<(Vec<u16>, Vec<Vec<u16>>)> = vec![];
    for c in a(body("lcu", CHAMPIONS)) {
        let c = o(Some(c));
        let (Some(cid), Some(name)) = (n(at(c, "id")), s(at(c, "name"))) else {
            continue;
        };
        // Special modes add copies of a champion under high ids; the first is the one.
        if !kinds.iter().any(|(k, _)| k == name) {
            let roles = a(at(c, "roles"))
                .iter()
                .filter_map(|r| match r {
                    J::Str(r) => Some(r.clone()),
                    _ => None,
                })
                .collect();
            kinds.push((name.to_vec(), roles));
        }
        match names.iter_mut().find(|(k, _)| *k == cid) {
            Some(slot) => slot.1 = name.to_vec(),
            None => names.push((cid, name.to_vec())),
        }
    }
    let version =
        s(at(o(body("lcu", phase_key("builds"))), "version")).map(String::from_utf16_lossy);
    let patch = version.as_deref().and_then(patch_of);
    let locale = s(at(o(body("lcu", phase_key("region"))), "locale"))
        .map_or_else(|| "en_US".to_owned(), String::from_utf16_lossy);
    let phase = if running {
        s(at(client, "phase")).map(<[u16]>::to_vec)
    } else {
        None
    };
    Ok(Machine {
        id,
        frames: parsed,
        phase,
        running,
        names,
        kinds,
        patch,
        locale,
        screen: None,
    })
}

/// `/^(\d+)\.(\d+)/` → "a.b".
fn patch_of(version: &str) -> Option<String> {
    let digits = |t: &str| t.bytes().take_while(u8::is_ascii_digit).count();
    let major = digits(version);
    if major == 0 || version.as_bytes().get(major) != Some(&b'.') {
        return None;
    }
    let rest = &version[major + 1..];
    let minor = digits(rest);
    (minor > 0).then(|| format!("{}.{}", &version[..major], &rest[..minor]))
}

/// `machine()`'s choice among every machine: the one in a game, else the one
/// whose client runs, else the first.
pub(in crate::service::web) fn pick(all: Vec<Machine>) -> Option<Machine> {
    let i = all
        .iter()
        .position(Machine::live)
        .or_else(|| all.iter().position(|m| m.running))
        .or(if all.is_empty() { None } else { Some(0) })?;
    all.into_iter().nth(i)
}

/// `machine()`: the machine to answer about, from memory over the copy.
pub(in crate::service::web) async fn machine() -> Result<Option<Machine>, OpError> {
    let seen = super::super::seen().await;
    let (copy, _) = with_reader(copied).await?;
    let mut all = vec![];
    for (id, frames) in machines(&seen.league, copy) {
        let mut m = machine_of(id, frames)?;
        m.screen = seen
            .screens
            .get(&m.id)
            .filter(|s| s.window == "game")
            .map(|s| (s.at.clone(), s.width, s.height));
        all.push(m);
    }
    Ok(pick(all))
}

/// A `Latest` from its parts, as the tests and fixtures hold them.
#[cfg(test)]
pub(in crate::service::web) fn latest(
    kind: &str,
    key: &str,
    at: &str,
    seq: f64,
    body: &J,
) -> Latest {
    Latest {
        kind: kind.into(),
        key: key.into(),
        seq,
        at: at.into(),
        body: super::super::super::reports::stringify(Some(body)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_is_the_first_two_numbers() {
        assert_eq!(patch_of("16.24.731.2490").as_deref(), Some("16.24"));
        assert_eq!(patch_of("16.24").as_deref(), Some("16.24"));
        assert_eq!(patch_of("16."), None);
        assert_eq!(patch_of(".24"), None);
        assert_eq!(patch_of("x16.24"), None);
    }
}
