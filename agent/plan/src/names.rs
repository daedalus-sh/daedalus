//! The names an app's file writes for a value it cannot know: `@app.url@`, in
//! a variable or in a read-only file. The list is closed, and there is no
//! condition, no loop and no default. Nix's reader is
//! nix/lib/manifest/names.nix.

use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part<'a> {
    Text(&'a str),
    /// What is between the two `@`.
    Name(&'a str),
}

/// A name of the list, not yet whether this app has what it asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Name<'a> {
    AppHost,
    /// One of its addresses; `web` where it does not say.
    AppUrl(&'a str),
    Timezone,
    HomeName,
    Proxy,
    SignInUrl,
    Setting(&'a str),
    Secret(&'a str),
    /// A need, and which of what it gives.
    Need(&'a str, &'a str),
    PartHost(&'a str),
}

/// A letter first, so that `a@b.c` and `@@` stay what they are.
pub fn parts(text: &str) -> Vec<Part<'_>> {
    let mut all = Vec::new();
    let (mut from, mut at) = (0, 0);
    while let Some(open) = text[at..].find('@').map(|i| at + i) {
        let rest = &text[open + 1..];
        let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && !"._-".contains(c));
        match end.filter(|e| rest[*e..].starts_with('@')) {
            Some(end) if rest.starts_with(|c: char| c.is_ascii_alphabetic()) => {
                if from < open {
                    all.push(Part::Text(&text[from..open]));
                }
                all.push(Part::Name(&rest[..end]));
                at = open + end + 2;
                from = at;
            }
            _ => at = open + 1,
        }
    }
    if from < text.len() {
        all.push(Part::Text(&text[from..]));
    }
    all
}

/// The names in a text, in order.
pub fn all(text: &str) -> impl Iterator<Item = &str> {
    parts(text).into_iter().filter_map(|p| match p {
        Part::Name(name) => Some(name),
        Part::Text(_) => None,
    })
}

pub fn read(name: &str) -> Option<Name<'_>> {
    let words: Vec<&str> = name.split('.').collect();
    Some(match words[..] {
        ["app", "url"] => Name::AppUrl("web"),
        ["app", "host"] => Name::AppHost,
        ["app", address, "url"] => Name::AppUrl(address),
        ["home", "timezone"] => Name::Timezone,
        ["home", "name"] => Name::HomeName,
        ["home", "proxy"] => Name::Proxy,
        ["home", "sign-in", "url"] => Name::SignInUrl,
        ["setting", id] => Name::Setting(id),
        ["secret", id] => Name::Secret(id),
        ["need", id, field] => Name::Need(id, field),
        ["part", id, "host"] => Name::PartHost(id),
        _ => return None,
    })
}

/// What a need gives, by what does it. `on` is `true` while it is met, for one
/// that may not be.
fn gives(need: &Value, field: &str) -> bool {
    match need["role"].as_str() {
        None | Some("ingress") => false,
        Some(_) if field == "on" => need["missing"] == "degrade",
        Some("database") => {
            matches!(
                field,
                "url" | "host" | "port" | "user" | "password" | "name"
            )
        }
        Some("ai-gateway") => matches!(field, "url" | "host" | "port" | "password"),
        Some("mail") => matches!(field, "host" | "port" | "user" | "password"),
        Some("sign-in") => false,
        Some(_) => matches!(field, "url" | "host" | "port"),
    }
}

impl Name<'_> {
    /// The source of the secret in its value, where there is one.
    pub fn secret_of_need(&self, m: &Value) -> Option<&'static str> {
        let Name::Need(id, field) = self else {
            return None;
        };
        match (m["needs"][id]["role"].as_str(), *field) {
            (Some("database"), "password" | "url") => Some("database"),
            (Some("mail"), "password") => Some("mail"),
            // The home knows the app by it.
            (Some("ai-gateway"), "password") => Some("generated"),
            _ => None,
        }
    }

    fn asks_the_sign_in(&self, m: &Value) -> bool {
        match self {
            Name::SignInUrl => true,
            Name::Need(id, _) => m["needs"][id]["role"] == "sign-in",
            _ => false,
        }
    }

    /// Why this app has no such value, or, in a file, may not have it: a
    /// variable is left out with its need, and a file cannot be.
    fn refusal(&self, m: &Value, file: bool) -> Option<String> {
        let web = |address: &str| m["services"].get(address).is_some();
        let off = |need: &Value| file && need["missing"] == "degrade";
        const OFF: &str = "That need can be off, and a file has only values that are always there";
        match self {
            Name::Timezone | Name::HomeName => None,
            Name::AppHost | Name::Proxy if !web("web") => Some("It has no page".into()),
            Name::AppUrl(a) if !web(a) => Some(format!("It has no address {a}")),
            Name::AppHost | Name::Proxy | Name::AppUrl(_) => None,
            Name::SignInUrl => {
                let mut needs = m["needs"].as_object().into_iter().flatten();
                match needs.find(|(_, n)| n["role"] == "sign-in") {
                    None => Some("It has no need with the role sign-in".into()),
                    Some((_, need)) => off(need).then(|| OFF.into()),
                }
            }
            Name::Setting(id) => match m["settings"][id]["type"].as_str() {
                None => Some(format!("It has no setting {id}")),
                Some("stringList" | "reference") => Some("That setting is not one value".into()),
                Some(_) => None,
            },
            Name::Secret(id) => {
                let secret = &m["secrets"][id];
                match secret["source"].as_str() {
                    None => Some(format!("It has no secret {id}")),
                    Some("database" | "mail") => {
                        Some("That one comes with a need. Name the need's password".into())
                    }
                    Some("entered") if secret.get("variable").is_none() => {
                        Some("Say which variable of its file that is".into())
                    }
                    _ if file && secret["required"] == false => Some(
                        "That secret can be missing, and a file has only values that are always there"
                            .into(),
                    ),
                    _ => None,
                }
            }
            Name::Need(id, field) => {
                let need = &m["needs"][id];
                if need.is_null() {
                    return Some(format!("It has no need {id}"));
                }
                if !gives(need, field) {
                    return Some(format!("The need {id} gives no {field}"));
                }
                // Its password goes by the need's name in the plan.
                let own = &m["secrets"][id]["source"];
                let source = self.secret_of_need(m);
                if source.is_some_and(|s| !own.is_null() && own != s) {
                    return Some(format!("Its secret {id} is something else"));
                }
                off(need).then(|| OFF.into())
            }
            Name::PartHost(id) => m["runs"]
                .get(id)
                .is_none()
                .then(|| format!("It has no part {id}")),
        }
    }
}

/// Every name in `text` is one this app has; `at` says where the text is.
pub fn check(m: &Value, at: &str, text: &str, file: bool) -> Result<(), String> {
    for name in all(text) {
        let why = match read(name) {
            None => Some("There is no such value".into()),
            Some(known) => known.refusal(m, file),
        };
        if let Some(why) = why {
            return Err(format!("{at} asks for {name}. {why}"));
        }
    }
    Ok(())
}

/// Every value of a manifest a name can be in: where, the text, and whether it
/// is a file. Its assets are not here: they are other files.
pub fn values(m: &Value) -> Vec<(String, &str, bool)> {
    let mut all = Vec::new();
    for (run, r) in m["runs"].as_object().into_iter().flatten() {
        for (name, v) in r["environment"].as_object().into_iter().flatten() {
            let text = v.as_str().unwrap_or_default();
            all.push((format!("runs.{run}.environment.{name}"), text, false));
        }
    }
    for (name, r) in m["resources"].as_object().into_iter().flatten() {
        if let Some(text) = r["text"].as_str() {
            all.push((format!("resources.{name}.text"), text, true));
        }
    }
    all
}

pub fn in_manifest(m: &Value) -> Vec<Name<'_>> {
    values(m)
        .into_iter()
        .flat_map(|(_, text, _)| all(text))
        .filter_map(read)
        .collect()
}

pub fn asks_the_sign_in(m: &Value, names: &[Name]) -> bool {
    names.iter().any(|n| n.asks_the_sign_in(m))
}

/// What a value may not have in it, in a file: it would end where the file
/// says it goes on.
pub fn breaks_a_file(value: &str) -> bool {
    value.contains(|c: char| c.is_control() || "\"'\\".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_between_two_ats_and_all_else_is_text() {
        use Part::{Name as N, Text as T};
        assert_eq!(parts("plain"), [T("plain")]);
        assert_eq!(parts(""), []);
        assert_eq!(parts("@app.url@/cb"), [N("app.url"), T("/cb")]);
        assert_eq!(
            parts("pg://@need.db.user@:@need.db.password@@@need.db.host@/x"),
            [
                T("pg://"),
                N("need.db.user"),
                T(":"),
                N("need.db.password"),
                T("@"),
                N("need.db.host"),
                T("/x")
            ]
        );
        for text in [
            "box@example.org, a@example.org",
            "@@",
            "@",
            "@1@",
            "a@b c@",
            "é@é@",
        ] {
            assert_eq!(parts(text), [T(text)], "{text}");
        }
    }
}
