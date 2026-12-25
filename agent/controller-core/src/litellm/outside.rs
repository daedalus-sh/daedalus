//! The models that come from outside the house (wave 7.10): a source is a
//! service with a key (Vercel AI Gateway, OpenRouter, OpenAI, Anthropic, or
//! any address that speaks OpenAI's language), and its models are LiteLLM
//! rows beside the computers'. Pure: the rows a source wants, the rows added
//! by hand it takes over, and [`follow`], which brings LiteLLM there through
//! an [`Outside`].
//!
//! The key is LiteLLM's alone: one of its credentials, encrypted in its
//! table, named by every row of the source (`litellm_credential_name`). So a
//! new key changes one credential and no row, a key added by hand is copied
//! inside LiteLLM without leaving it, and the controller keeps the name only.
//!
//! A row's id says what is in it ([`Want::id`]), so an add whose answer was
//! lost is found again rather than sent twice. Every row wanted is there
//! before one that is not goes: no name is ever missing in between.
use super::{rev_of, Gateway, Row};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// `model_info.daedalus.node` of a source's row; no machine's id is a word.
pub const NODE: &str = "outside";
/// The names of the credentials the sync owns in LiteLLM.
const CREDENTIAL: &str = "daedalus-source-";
/// The most models one source serves by name.
pub const MOST: usize = 200;
/// How many models are asked before a row added by hand is let go.
const PROOFS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Vercel,
    Openrouter,
    Openai,
    Anthropic,
    /// Any address that speaks OpenAI's language.
    Compatible,
}

impl Kind {
    pub const NAMED: [Kind; 4] = [
        Kind::Vercel,
        Kind::Openrouter,
        Kind::Openai,
        Kind::Anthropic,
    ];

    /// LiteLLM's own word for the service, before every model's name; it is
    /// also the id of the one source of that kind. None for an address.
    pub fn prefix(self) -> Option<&'static str> {
        Some(match self {
            Kind::Vercel => "vercel_ai_gateway",
            Kind::Openrouter => "openrouter",
            Kind::Openai => "openai",
            Kind::Anthropic => "anthropic",
            Kind::Compatible => return None,
        })
    }

    pub fn of_prefix(prefix: &str) -> Option<Kind> {
        Kind::NAMED.into_iter().find(|k| k.prefix() == Some(prefix))
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Vercel => "Vercel AI Gateway",
            Kind::Openrouter => "OpenRouter",
            Kind::Openai => "OpenAI",
            Kind::Anthropic => "Anthropic",
            Kind::Compatible => "Another service",
        }
    }
}

/// One model a source said it has. `mode` is LiteLLM's word for what it
/// does, None where the source does not say.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offered {
    pub id: String,
    pub name: String,
    pub mode: Option<String>,
}

/// One model served by name: the source's id for it, and the name apps ask
/// LiteLLM for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Chosen {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// Fixed when it is added: every model's name begins with it.
    pub id: String,
    pub kind: Kind,
    pub name: String,
    /// Where an address answers; None for the services LiteLLM knows.
    pub base: Option<String>,
    pub on: bool,
    /// Every model it has, those to come included; `chosen` then holds only
    /// the names that are not its own.
    pub every: bool,
    pub chosen: Vec<Chosen>,
    pub models: Vec<Offered>,
    /// Being removed: the record goes once LiteLLM holds nothing of it.
    pub leaving: bool,
}

/// A service's own id, or a plain word of an address's name.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= 32 {
            break;
        }
    }
    out.trim_end_matches('-').to_owned()
}

/// The name of a source's key in LiteLLM.
pub fn credential(source: &str) -> String {
    format!("{CREDENTIAL}{source}")
}

/// The source a key in LiteLLM belongs to, if the sync made it.
pub fn credential_owner(name: &str) -> Option<&str> {
    name.strip_prefix(CREDENTIAL)
}

impl Source {
    /// The name `model` is asked for by, unless another was given.
    pub fn called(&self, model: &str) -> String {
        format!("{}/{model}", self.id)
    }

    fn upstream(&self, model: &str) -> String {
        format!("{}/{model}", self.kind.prefix().unwrap_or("openai"))
    }

    /// LiteLLM serves names it was never told of, for the services it knows.
    fn wild(&self) -> bool {
        self.kind.prefix().is_some()
    }

    fn want(&self, model: &str, name: &str) -> Want {
        let mut params = json!({
            "model": self.upstream(model),
            "litellm_credential_name": credential(&self.id),
        });
        if let Some(base) = &self.base {
            params["api_base"] = json!(base);
        }
        let mut route = json!({
            "model_name": name,
            "litellm_params": params,
            "model_info": {"daedalus": {"node": NODE, "kind": self.id, "id": model}},
        });
        let mode = self.models.iter().find(|m| m.id == model);
        if let Some(mode) = mode.and_then(|m| m.mode.as_deref()) {
            route["model_info"]["mode"] = json!(mode);
        }
        let id = format!("daedalus-{NODE}-{}-{}", self.id, rev_of(&route));
        route["model_info"]["id"] = json!(id);
        Want {
            id,
            name: name.to_owned(),
            route,
        }
    }

    /// The rows LiteLLM should hold for it.
    pub fn wanted(&self) -> Vec<Want> {
        if !self.on || self.leaving {
            return vec![];
        }
        let mut out: BTreeMap<String, Want> = BTreeMap::new();
        if self.every && self.wild() {
            out.insert(self.called("*"), self.want("*", &self.called("*")));
        } else if self.every {
            for m in self.models.iter().take(MOST) {
                let name = self.called(&m.id);
                out.insert(name.clone(), self.want(&m.id, &name));
            }
        }
        for c in &self.chosen {
            if !(self.every && c.name == self.called(&c.id)) {
                out.insert(c.name.clone(), self.want(&c.id, &c.name));
            }
        }
        out.into_values().collect()
    }

    /// Whether a row added by hand serves nothing this source would not.
    fn covers(&self, hand: &Hand) -> bool {
        let own = hand.called == self.called(&hand.model);
        let named = |c: &Chosen| c.id == hand.model && c.name == hand.called;
        self.kind == hand.kind && ((self.every && own) || self.chosen.iter().any(named))
    }

    /// The names of the models it is known to have, while it answers.
    pub fn names(&self) -> Vec<String> {
        if !self.on || self.leaving {
            return vec![];
        }
        let every = self.models.iter().filter(|_| self.every);
        let every = every.map(|m| self.called(&m.id));
        every
            .chain(self.chosen.iter().map(|c| c.name.clone()))
            .collect()
    }

    /// Whether an app that asks for `name` is answered by this source.
    pub fn answers(&self, name: &str) -> bool {
        let own = name
            .strip_prefix(&self.id)
            .is_some_and(|r| r.starts_with('/'));
        self.chosen.iter().any(|c| c.name == name) || (self.every && own)
    }
}

/// One row a source wants.
#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    pub id: String,
    pub name: String,
    pub route: Value,
}

/// What [`follow`] asks of LiteLLM beside its rows.
pub trait Outside: Gateway {
    /// The row `id` as it was added: `/model/info` lists one that ends in
    /// `*` as the models LiteLLM knows, and none at all once each is served
    /// by a row of its own.
    fn row(&mut self, id: &str) -> Result<Option<Row>, String>;
    /// The names of the keys it holds.
    fn credentials(&mut self) -> Result<Vec<String>, String>;
    /// Keep the key of the row `id` under `name`, inside LiteLLM.
    fn copy_credential(&mut self, name: &str, id: &str) -> Result<(), String>;
    fn drop_credential(&mut self, name: &str) -> Result<(), String>;
    /// The models each app's key names, by who holds it.
    fn allowed(&mut self) -> Result<Vec<(String, Vec<String>)>, String>;
}

/// The source a row of the sync's belongs to.
pub fn owner(row: &Row) -> Option<&str> {
    row.tag
        .as_ref()
        .filter(|t| t.node == NODE)
        .map(|t| &*t.kind)
}

/// A row someone added by hand for a service a source can be: `called` and
/// `model` as it was added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hand {
    pub row: String,
    pub kind: Kind,
    pub called: String,
    pub model: String,
    /// The models LiteLLM lists for it.
    pub listed: Vec<Offered>,
}

/// Every row added by hand that a source can take over: in LiteLLM's table,
/// not its file, of a service it knows at that service's own address, for
/// one model or for all of them.
pub fn hands(gw: &mut dyn Outside, rows: &[Row]) -> Result<Vec<Hand>, String> {
    let mut out: Vec<Hand> = vec![];
    for row in rows {
        if row.tag.is_some() || !row.db_model || row.api_base.is_some() {
            continue;
        }
        let Some((kind, model)) = row
            .upstream
            .split_once('/')
            .and_then(|(p, m)| Some((Kind::of_prefix(p)?, m)))
        else {
            continue;
        };
        let offered = Offered {
            id: model.into(),
            name: model.into(),
            mode: row
                .model_info
                .get("mode")
                .and_then(Value::as_str)
                .map(Into::into),
        };
        if let Some(seen) = out.iter_mut().find(|h| h.row == row.id) {
            seen.listed.push(offered);
            continue;
        }
        let Some(raw) = gw.row(&row.id)? else {
            continue;
        };
        let Some(model) = raw.upstream.split_once('/').map(|(_, m)| m.to_owned()) else {
            continue;
        };
        out.push(Hand {
            row: row.id.clone(),
            kind,
            called: raw.model_name,
            model,
            listed: vec![offered],
        });
    }
    // One that serves only some names of a service, or all of them under
    // another word, has no equal here: it stays as it is.
    out.retain(|h| {
        let whole = h
            .kind
            .prefix()
            .is_some_and(|p| h.called == format!("{p}/*"));
        !(h.called.contains('*') || h.model.contains('*')) || (h.model == "*" && whole)
    });
    Ok(out)
}

/// `source` with every name `hands` serve, those of its kind.
pub fn joined(mut source: Source, hands: &[Hand]) -> Source {
    for h in hands.iter().filter(|h| h.kind == source.kind) {
        if h.model == "*" {
            source.every = true;
            for m in &h.listed {
                if !source.models.iter().any(|x| x.id == m.id) {
                    source.models.push(m.clone());
                }
            }
        } else if !source.chosen.iter().any(|c| c.name == h.called) {
            source.chosen.push(Chosen {
                id: h.model.clone(),
                name: h.called.clone(),
            });
        }
    }
    tidy(&mut source);
    source
}

/// Under "all of them", only the names that are not its own are kept.
pub fn tidy(source: &mut Source) {
    if source.every {
        let id = source.id.clone();
        source.chosen.retain(|c| c.name != format!("{id}/{}", c.id));
    }
    source.chosen.sort();
}

/// The source of `kind` that a row added by hand, with no record, becomes.
pub fn taken(kind: Kind, hands: &[Hand]) -> Source {
    joined(
        Source {
            id: kind.prefix().unwrap_or_default().into(),
            kind,
            name: kind.name().into(),
            base: None,
            on: true,
            every: false,
            chosen: vec![],
            models: vec![],
            leaving: false,
        },
        hands,
    )
}

/// The source `id` read back from its rows, for a store that lost it.
pub fn recovered(id: &str, rows: &[Row]) -> Source {
    let kind = Kind::of_prefix(id).unwrap_or(Kind::Compatible);
    let mine: Vec<&Row> = rows.iter().filter(|r| owner(r) == Some(id)).collect();
    let model = |r: &Row| r.tag.as_ref().map(|t| t.id.clone()).unwrap_or_default();
    let mut source = Source {
        id: id.into(),
        kind,
        name: kind.prefix().map_or(id, |_| kind.name()).into(),
        base: mine.iter().find_map(|r| r.api_base.clone()),
        on: true,
        every: mine.iter().any(|r| model(r) == "*"),
        chosen: mine
            .iter()
            .filter(|r| model(r) != "*")
            .map(|r| Chosen {
                id: model(r),
                name: r.model_name.clone(),
            })
            .collect(),
        models: vec![],
        leaving: false,
    };
    source.models = mine
        .iter()
        .filter(|r| model(r) != "*")
        .map(|r| Offered {
            id: model(r),
            name: model(r),
            mode: r
                .model_info
                .get("mode")
                .and_then(Value::as_str)
                .map(Into::into),
        })
        .collect();
    tidy(&mut source);
    source
}

/// What one source's turn did to LiteLLM, by the names apps ask for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Followed {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub kept: Vec<String>,
}

/// What LiteLLM holds, as one sync read it.
pub struct Held<'a> {
    pub rows: &'a [Row],
    pub hands: &'a [Hand],
    pub credentials: &'a [String],
}

/// Bring LiteLLM to what `source` wants. An error says why it is not there
/// yet: what served before still does.
pub fn follow(gw: &mut dyn Outside, source: &Source, held: &Held) -> Result<Followed, String> {
    let key = credential(&source.id);
    let wants = source.wanted();
    let wanted: BTreeSet<&str> = wants.iter().map(|w| &*w.id).collect();
    let mine: Vec<&Row> = held
        .rows
        .iter()
        .filter(|r| owner(r) == Some(&source.id))
        .collect();
    let mut extra: Vec<(String, String)> = mine
        .iter()
        .filter(|r| !wanted.contains(&*r.id))
        .map(|r| (r.id.clone(), r.model_name.clone()))
        .collect();
    // The row for all of them may be held and not listed.
    if source.wild() {
        let all = source.want("*", &source.called("*"));
        let listed = mine.iter().any(|r| r.id == all.id);
        if !wanted.contains(&*all.id) && !listed && gw.row(&all.id)?.is_some() {
            extra.push((all.id, all.name));
        }
    }
    let mut out = Followed::default();
    let hands: Vec<&Hand> = held.hands.iter().filter(|h| source.covers(h)).collect();
    // Before a row added by hand goes, even one of a source switched off:
    // it may hold the only copy of the key.
    if !held.credentials.contains(&key) && !source.leaving {
        let from = hands.iter().find(|h| h.model == "*").or(hands.first());
        match from {
            Some(h) => gw.copy_credential(&key, &h.row)?,
            None if wants.is_empty() => {}
            None => return Err("LiteLLM no longer has its key. Give the key again.".into()),
        }
    }
    if !wants.is_empty() {
        if !hands.is_empty() {
            prove(gw, source, &hands)?;
        }
        for w in &wants {
            if mine.iter().any(|r| r.id == w.id) || gw.row(&w.id)?.is_some() {
                out.kept.push(w.name.clone());
                continue;
            }
            let sent = gw.add(&w.route);
            // Read back before anything goes, whatever the answer said.
            if gw.row(&w.id)?.is_none() {
                return Err(match sent {
                    Err(e) => e,
                    Ok(()) => format!("LiteLLM did not keep {}", w.name),
                });
            }
            out.added.push(w.name.clone());
        }
    }
    for h in &hands {
        gw.remove(&h.row)?;
    }
    for (id, name) in extra {
        gw.remove(&id)?;
        if !wants.iter().any(|w| w.name == name) {
            out.removed.push(name);
        }
    }
    if source.leaving && held.credentials.contains(&key) {
        gw.drop_credential(&key)?;
    }
    Ok(out)
}

/// One answer through the source's own key, before a row added by hand is
/// let go: of a model an app's key names, else of one LiteLLM lists.
fn prove(gw: &mut dyn Outside, source: &Source, hands: &[&Hand]) -> Result<(), String> {
    let mut names: Vec<String> = gw
        .allowed()?
        .into_iter()
        .flat_map(|(_, models)| models)
        .filter(|m| !m.contains('*') && source.answers(m))
        .collect();
    names.sort();
    names.dedup();
    if names.is_empty() {
        let chat = |m: &&Offered| m.mode.as_deref().is_none_or(|m| m == "chat");
        let listed = hands.iter().flat_map(|h| &h.listed).filter(chat);
        names = listed.map(|m| source.called(&m.id)).collect();
    }
    let mut why = "it has no model to ask".to_owned();
    for name in names.iter().take(PROOFS) {
        let model = match source.chosen.iter().find(|c| c.name == *name) {
            Some(c) => c.id.clone(),
            None => name[source.id.len() + 1..].to_owned(),
        };
        match gw.probe(&asked(source, &model)) {
            Ok(()) => return Ok(()),
            Err(e) => why = e,
        }
    }
    Err(format!(
        "{} did not answer with its key: {why}",
        source.name
    ))
}

/// The route `probe` asks `model` of the source by.
pub fn asked(source: &Source, model: &str) -> Value {
    let mut route = source.want(model, &source.called(model)).route;
    if route["model_info"]["mode"].is_null() {
        route["model_info"]["mode"] = json!("chat");
    }
    route
}

/// The model to try a source by: a chat model it serves.
pub fn trial(source: &Source) -> Option<String> {
    let chat = |id: &str| {
        let m = source.models.iter().find(|m| m.id == id);
        m.is_none_or(|m| m.mode.as_deref().is_none_or(|m| m == "chat"))
    };
    let chosen = source.chosen.iter().map(|c| &c.id).find(|id| chat(id));
    let any = || source.models.iter().map(|m| &m.id).find(|id| chat(id));
    chosen.or_else(any).cloned()
}

#[cfg(test)]
mod tests;
