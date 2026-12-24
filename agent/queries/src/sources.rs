//! What a source of models outside the house says it has (wave 7.10): asked
//! before it is added, with the key someone just pasted. Only the sealed
//! `daedalus-sources` container (`agent/edge/src/sources.rs`) sends it, and
//! only what [`check`] says: one GET of the list of models, to a service's own
//! fixed address or to the one address given, and where that list is public,
//! one GET that proves the key. The key is used for these calls alone: never
//! kept, logged or answered, and `Debug` never shows it.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::{Host, Url};

/// The question crossing the socket, one JSON line, and its answer.
pub const FRAME: usize = 4096;
pub const REPLY: usize = 2 * 1024 * 1024;
/// A list of models, at most: the largest today is a megabyte.
pub const BODY: usize = 8 * 1024 * 1024;
/// The most models read out of one list.
const MOST: usize = 3000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Vercel,
    Openrouter,
    Openai,
    Anthropic,
    Compatible,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::Vercel,
        Kind::Openrouter,
        Kind::Openai,
        Kind::Anthropic,
        Kind::Compatible,
    ];

    /// The service's own address; None for one that is given.
    fn home(self) -> Option<&'static str> {
        Some(match self {
            Kind::Vercel => "https://ai-gateway.vercel.sh/v1",
            Kind::Openrouter => "https://openrouter.ai/api/v1",
            Kind::Openai => "https://api.openai.com/v1",
            Kind::Anthropic => "https://api.anthropic.com/v1",
            Kind::Compatible => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Kind::Vercel => "Vercel",
            Kind::Openrouter => "OpenRouter",
            Kind::Openai => "OpenAI",
            Kind::Anthropic => "Anthropic",
            Kind::Compatible => "This address",
        }
    }

    /// Its list of models needs no key.
    pub fn open(self) -> bool {
        matches!(self, Kind::Vercel | Kind::Openrouter)
    }
}

/// A key on its way through.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Key(pub String);
impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(..)")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub kind: Kind,
    /// Where an address answers, as [`address`] writes it.
    pub base: Option<String>,
    /// None asks as nobody: a list that is open, or an address without keys.
    pub key: Option<Key>,
}

impl Ask {
    pub fn frame(&self) -> Vec<u8> {
        let mut out = serde_json::to_vec(self).unwrap_or_default();
        out.push(b'\n');
        out
    }
    pub fn decode(line: &[u8]) -> Option<Ask> {
        if line.len() > FRAME || line.last() != Some(&b'\n') {
            return None;
        }
        serde_json::from_slice(line).ok()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    /// LiteLLM's word for what it does; None where the source does not say.
    pub mode: Option<String>,
}

/// What it has, or the sentence saying why it could not be told.
pub type Answer = Result<Vec<Model>, String>;

/// Why `key` cannot be one; it is trimmed first.
pub fn key_error(kind: Kind, key: &str) -> Option<&'static str> {
    let key = key.trim();
    if key.is_empty() {
        return (kind != Kind::Compatible).then_some("Paste the key.");
    }
    if key.chars().any(char::is_whitespace) {
        return Some("A key has no spaces or line breaks.");
    }
    let plain = key.bytes().all(|b| b.is_ascii_graphic());
    (!plain || !(8..=1024).contains(&key.len())).then_some("That does not look like a key.")
}

/// Whether plain HTTP to `host` stays in the house.
fn inside(host: &Host<&str>) -> bool {
    match host {
        Host::Ipv4(ip) => ip.is_private(),
        Host::Ipv6(ip) => ip.segments()[0] & 0xfe00 == 0xfc00,
        Host::Domain(name) => {
            !name.contains('.')
                || [".lan", ".local", ".home", ".internal", ".home.arpa"]
                    .iter()
                    .any(|end| name.ends_with(end))
        }
    }
}

/// Where a given address answers, or what is wrong with it. One without a
/// path gets the usual `/v1`.
pub fn address(text: &str) -> Result<String, &'static str> {
    const NOT: &str = "Give a whole address, like https://models.example.com/v1";
    let text = text.trim();
    if text.is_empty() || text.len() > 300 {
        return Err(NOT);
    }
    let url = Url::parse(text).map_err(|_| NOT)?;
    let host = url.host().ok_or(NOT)?;
    if !matches!(url.scheme(), "http" | "https")
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(NOT);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Leave the name and password out of the address.");
    }
    // Both this server's own reader and LiteLLM would be asking themselves.
    let own = match &host {
        Host::Ipv4(ip) => ip.is_loopback() || ip.is_unspecified() || ip.is_link_local(),
        Host::Ipv6(ip) => ip.is_loopback() || ip.is_unspecified() || ip.segments()[0] == 0xfe80,
        Host::Domain(name) => *name == "localhost" || name.ends_with(".localhost"),
    };
    if own {
        return Err("Give the address other computers reach it at, not localhost.");
    }
    if url.scheme() == "http" && !inside(&host) {
        return Err("Use https: the key would travel in the open.");
    }
    let base = url.as_str().trim_end_matches('/').to_owned();
    Ok(match url.path() {
        "/" => format!("{base}/v1"),
        _ => base,
    })
}

/// One GET, and the headers that carry the key.
#[derive(Clone, PartialEq, Eq)]
pub struct Call {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
}

/// Why a GET gave no JSON.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    Status(u16),
    /// Nothing answered.
    Silent,
    /// It answered something that is not JSON, or too much of it.
    Odd,
}

fn sentence(kind: Kind, keyed: bool, fail: Fail) -> String {
    let who = kind.name();
    match fail {
        Fail::Status(401 | 403) if keyed => format!("{who} does not accept this key."),
        Fail::Status(401 | 403) => format!("{who} asks for a key."),
        Fail::Status(402) => format!("{who} says this account has no credit left."),
        Fail::Status(429) => format!("{who} is being asked too often. Try again in a minute."),
        Fail::Status(300..=399) => {
            format!("{who} sends to another one. Give the one it ends at.")
        }
        Fail::Status(404) if kind == Kind::Compatible => {
            "There is no list of models at this address. Most end in /v1.".into()
        }
        Fail::Status(s) => format!("{who} answered with an error ({s})."),
        Fail::Silent => format!("{who} did not answer."),
        Fail::Odd => format!("{who} answered something that is not a list of models."),
    }
}

/// What `ask` has, each GET sent through `get`.
pub fn check(ask: &Ask, get: &mut dyn FnMut(&Call) -> Result<Value, Fail>) -> Answer {
    let kind = ask.kind;
    let base = match (kind.home(), &ask.base) {
        (Some(home), None) => home.to_owned(),
        (None, Some(given)) => address(given)?,
        _ => return Err("That is not a source Daedalus knows.".into()),
    };
    let key = ask.key.as_ref().map(|k| k.0.trim());
    if let Some(why) = key.and_then(|k| key_error(kind, k)) {
        return Err(why.into());
    }
    let headers = match key {
        None | Some("") => vec![],
        Some(key) if kind == Kind::Anthropic => vec![("x-api-key", key.to_owned())],
        Some(key) => vec![("Authorization", format!("Bearer {key}"))],
    };
    let keyed = !headers.is_empty();
    let mut ask = |path: &str| {
        let mut headers = headers.clone();
        if kind == Kind::Anthropic {
            headers.push(("anthropic-version", "2023-06-01".into()));
        }
        let url = format!("{base}{path}");
        get(&Call { url, headers }).map_err(|f| sentence(kind, keyed, f))
    };
    // OpenRouter lists its models to anyone, whatever key comes with it.
    if kind == Kind::Openrouter && keyed {
        ask("/key")?;
    }
    let list = ask(match kind {
        Kind::Anthropic => "/models?limit=1000",
        _ => "/models",
    })?;
    let models = models(kind, &list).ok_or_else(|| sentence(kind, keyed, Fail::Odd))?;
    if models.is_empty() {
        return Err(format!("{} has no models to offer.", kind.name()));
    }
    Ok(models)
}

/// What a model does, by what its maker calls it; None for one that talks.
fn mode_by_id(id: &str) -> Option<&'static str> {
    let has = |word: &str| id.to_ascii_lowercase().contains(word);
    if has("embed") {
        Some("embedding")
    } else if has("whisper") || has("transcribe") {
        Some("audio_transcription")
    } else if has("tts") {
        Some("audio_speech")
    } else if has("gpt-image") || has("dall-e") {
        Some("image_generation")
    } else {
        None
    }
}

/// Whether LiteLLM can serve `m` for its service, and as what.
fn mode(kind: Kind, id: &str, m: &Value) -> Option<Option<&'static str>> {
    match kind {
        Kind::Vercel => match m["type"].as_str() {
            Some("language") => Some(Some("chat")),
            Some("embedding") => Some(Some("embedding")),
            Some("evaluation") => Some(Some("decisions")),
            _ => None,
        },
        Kind::Openrouter => {
            let out = m.pointer("/architecture/output_modalities");
            let writes = out
                .and_then(Value::as_array)
                .is_none_or(|a| a.iter().any(|x| x == "text"));
            writes.then_some(Some("chat"))
        }
        Kind::Anthropic => Some(Some("chat")),
        Kind::Openai => {
            let not = ["moderation", "realtime", "sora", "live"];
            (!not.iter().any(|w| id.contains(w))).then(|| mode_by_id(id))
        }
        Kind::Compatible => Some(mode_by_id(id)),
    }
}

fn models(kind: Kind, list: &Value) -> Option<Vec<Model>> {
    // Some addresses answer the bare list.
    let data = list.get("data").unwrap_or(list).as_array()?;
    let mut out: Vec<Model> = vec![];
    for m in data {
        let Some(id) = m["id"].as_str() else { continue };
        let plain = |s: &str| !s.is_empty() && s.len() <= 200 && !s.chars().any(char::is_control);
        if !plain(id) || id.contains(char::is_whitespace) || id.contains('*') {
            continue;
        }
        let Some(mode) = mode(kind, id, m) else {
            continue;
        };
        let said = m["display_name"].as_str().or(m["name"].as_str());
        out.push(Model {
            id: id.into(),
            name: said.filter(|n| plain(n)).unwrap_or(id).into(),
            mode: mode.map(Into::into),
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out.dedup_by(|a, b| a.id == b.id);
    out.truncate(MOST);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ask(kind: Kind, base: Option<&str>, key: Option<&str>) -> Ask {
        Ask {
            kind,
            base: base.map(Into::into),
            key: key.map(|k| Key(k.into())),
        }
    }

    /// `check`, with each GET as `url [header…]`.
    fn run(ask: &Ask, answers: &[Result<Value, Fail>]) -> (Answer, Vec<String>) {
        let mut asked = vec![];
        let mut left = answers.iter().cloned();
        let got = check(ask, &mut |call| {
            let headers: Vec<&str> = call.headers.iter().map(|h| h.0).collect();
            asked.push(format!("{} {}", call.url, headers.join(",")));
            left.next().expect("one answer more")
        });
        assert!(left.next().is_none(), "every answer asked for");
        (got, asked)
    }

    #[test]
    fn each_service_is_asked_its_own_way() {
        let key = Some("a-long-key");
        let one = || Ok(json!({"data": [{"id": "m"}]}));
        let (got, asked) = run(&ask(Kind::Openai, None, key), &[one()]);
        assert_eq!(asked, ["https://api.openai.com/v1/models Authorization"]);
        assert_eq!(got.unwrap()[0].name, "m");
        let (_, asked) = run(&ask(Kind::Anthropic, None, key), &[one()]);
        assert_eq!(
            asked,
            ["https://api.anthropic.com/v1/models?limit=1000 x-api-key,anthropic-version"]
        );
        // The list is open, so the key is proven by itself.
        let (_, asked) = run(&ask(Kind::Openrouter, None, key), &[Ok(json!({})), one()]);
        assert_eq!(asked[0], "https://openrouter.ai/api/v1/key Authorization");
        let (_, asked) = run(&ask(Kind::Openrouter, None, None), &[one()]);
        assert_eq!(asked, ["https://openrouter.ai/api/v1/models "]);
        let lab = ask(Kind::Compatible, Some("http://lab.lan:8080"), Some(""));
        assert_eq!(run(&lab, &[one()]).1, ["http://lab.lan:8080/v1/models "]);
    }

    #[test]
    fn a_service_has_no_other_address_and_an_address_needs_one() {
        for a in [
            ask(
                Kind::Openai,
                Some("https://x.example/v1"),
                Some("a-long-key"),
            ),
            ask(Kind::Compatible, None, None),
        ] {
            assert!(run(&a, &[]).0.is_err());
        }
    }

    #[test]
    fn only_what_litellm_can_serve_is_offered() {
        let list = json!({"data": [
            {"id": "z/talk", "name": "Talk", "type": "language"},
            {"id": "a/vec", "type": "embedding"},
            {"id": "a/pic", "type": "image"},
            {"id": "a/judge", "type": "evaluation"},
            {"id": "z/talk", "type": "language"},
            {"id": "bad *", "type": "language"}, {"name": "no id"},
        ]});
        let got = models(Kind::Vercel, &list).unwrap();
        let said: Vec<_> = got
            .iter()
            .map(|m| (&*m.id, &*m.name, m.mode.as_deref()))
            .collect();
        assert_eq!(
            said,
            [
                ("a/judge", "a/judge", Some("decisions")),
                ("a/vec", "a/vec", Some("embedding")),
                ("z/talk", "Talk", Some("chat")),
            ]
        );
        let list = json!([{"id": "gpt-9"}, {"id": "omni-moderation-1"}, {"id": "tts-9"},
            {"id": "text-embedding-9"}]);
        let got = models(Kind::Openai, &list).unwrap();
        let said: Vec<_> = got.iter().map(|m| (&*m.id, m.mode.as_deref())).collect();
        assert_eq!(
            said,
            [
                ("gpt-9", None),
                ("text-embedding-9", Some("embedding")),
                ("tts-9", Some("audio_speech")),
            ]
        );
        let pics = json!({"data": [{"id": "p", "architecture": {"output_modalities": ["image"]}}]});
        assert_eq!(models(Kind::Openrouter, &pics).unwrap(), vec![]);
    }

    #[test]
    fn a_refusal_is_a_sentence_and_never_the_key() {
        let vercel = ask(Kind::Vercel, None, Some("a-long-key"));
        let lab = ask(Kind::Compatible, Some("https://lab.example"), None);
        for (a, fail, says) in [
            (
                &vercel,
                Fail::Status(401),
                "Vercel does not accept this key.",
            ),
            (&vercel, Fail::Silent, "Vercel did not answer."),
            (&lab, Fail::Status(401), "This address asks for a key."),
            (
                &lab,
                Fail::Odd,
                "This address answered something that is not a list of models.",
            ),
            (
                &lab,
                Fail::Status(308),
                "This address sends to another one. Give the one it ends at.",
            ),
        ] {
            assert_eq!(run(a, &[Err(fail)]).0, Err(says.to_owned()));
        }
        assert_eq!(
            run(&vercel, &[Ok(json!({"data": []}))]).0,
            Err("Vercel has no models to offer.".into())
        );
        assert!(!format!("{vercel:?}").contains("a-long-key"));
        assert!(run(&ask(Kind::Openai, None, Some("two words")), &[])
            .0
            .is_err());
    }

    #[test]
    fn an_address_is_whole_and_a_key_never_travels_in_the_open() {
        for (text, base) in [
            (" https://x.example ", "https://x.example/v1"),
            ("https://x.example/api/v3/", "https://x.example/api/v3"),
            ("http://192.168.1.9:8080/v1", "http://192.168.1.9:8080/v1"),
            ("http://desk:1234", "http://desk:1234/v1"),
        ] {
            assert_eq!(address(text).as_deref(), Ok(base), "{text}");
        }
        for text in [
            "",
            "x.example",
            "ftp://x.example",
            "http://x.example/v1",
            "http://8.8.8.8",
            "https://me:pw@x.example",
            "https://x.example/v1?key=1",
            "http://localhost:8080",
            "http://127.0.0.1",
            "http://169.254.1.2",
            "http://[::1]/v1",
        ] {
            assert!(address(text).is_err(), "{text}");
        }
    }

    #[test]
    fn the_question_crosses_whole_or_not_at_all() {
        let a = ask(Kind::Compatible, Some("https://x.example/v1"), Some("k"));
        assert_eq!(Ask::decode(&a.frame()), Some(a));
        assert_eq!(Ask::decode(b"{}\n"), None);
        assert_eq!(
            Ask::decode(br#"{"kind":"openai","base":null,"key":null}"#),
            None
        );
    }
}
