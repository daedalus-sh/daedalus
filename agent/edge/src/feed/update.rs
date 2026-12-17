//! Expanded Updates rows, compared offline. The label of an arbitrary
//! publisher is never a binding. The body belongs to the selected source,
//! and the coverage evidence stays separate from the legacy UI shape.
use super::{bounded, catalog, commits, notes, Snapshot};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{io, sync::Arc};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manual {
    upstream: Option<String>,
    branch: Option<String>,
    containers: Vec<String>,
    version: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    container: String,
    version: Option<String>,
    // For a borrowed binding this is the FIRST container's observed commit.
    revision: Option<String>,
    manual: Option<Manual>,
    // Null means an upstream failure. Missing input must not look successful.
    response: Value,
    more: bool,
}

fn project(input: Input) -> io::Result<Value> {
    let Input {
        container,
        version,
        revision,
        manual,
        response,
        more,
    } = input;
    let inventory = if manual.as_ref().is_some_and(|p| p.upstream.is_some()) {
        catalog::inventory()?
    } else {
        catalog::curated()?
    };
    let (binding, version, revision) = match &manual {
        None => (
            Some(container.as_str()),
            version.as_deref(),
            revision.as_deref(),
        ),
        Some(pin) => {
            let pinned = Some(pin.version.as_str());
            match pin.upstream.as_deref() {
                Some(repo) => (
                    Some(catalog::manual_binding(
                        &inventory,
                        repo,
                        pin.branch.as_deref(),
                    )?),
                    // A release is compared as its number, as `notes` does.
                    match pin.branch {
                        None => Some(super::live::release_number(&pin.version)),
                        Some(_) => pinned,
                    },
                    pinned,
                ),
                None => (
                    pin.containers.first().map(String::as_str),
                    pinned,
                    revision.as_deref(),
                ),
            }
        }
    };
    let source = binding.and_then(|id| inventory.get(id));
    let mut row = json!({"container":container,"repo":null,"gap":null,"build":null});
    let mut partial = false;
    let mut omitted = false;
    let mut failed = false;
    if let Some(src) = source {
        row["repo"] = json!(src.repo);
        if src.kind == catalog::Kind::Postgres {
            // Several pages per row: the vendor replay covers it.
            return Err(io::Error::other(
                "a postgres binding is replayed as a vendor query",
            ));
        }
        if src.branch.is_some() {
            let running = revision.filter(|s| !s.is_empty());
            failed = running.is_some() && response.is_null();
            let (build, incomplete) = commits::project(src, running, &response, more)?;
            row["build"] = build;
            partial = incomplete;
        } else if version.is_none() && !src.notes_when_unknown {
            row["gap"] = empty(
                None,
                "this pin names a channel, so there is no version to compare against",
            );
        } else if response.is_null() {
            failed = true;
            let note = if src.kind == catalog::Kind::Python {
                "python.org did not answer"
            } else if src.repo == catalog::GARAGE {
                "git.deuxfleurs.fr did not answer"
            } else {
                "GitHub did not answer — its unauthenticated rate limit is 60 requests an hour"
            };
            row["gap"] = empty(version, note);
        } else {
            let page = src
                .decode(serde_json::to_vec(&response)?.as_slice(), more)
                .map_err(|_| io::Error::other("invalid release page"))?;
            let view = Snapshot {
                page: Arc::new(page),
                age: 0,
                failed_refresh: None,
            };
            let mut result = notes::project(src, &view, version)?;
            partial = result["partial"] == true;
            omitted = result["notesOmitted"] == true;
            row["gap"] = result["gap"].take();
        }
    }
    Ok(json!({"row":row,"partial":partial,"notesOmitted":omitted,"failed":failed}))
}

fn empty(installed: Option<&str>, note: &str) -> Value {
    json!({"installed":installed,"latest":null,"behind":[],"releases":[],"note":note})
}

pub(super) fn replay() -> io::Result<()> {
    let bytes =
        bounded(io::stdin().lock()).map_err(|_| io::Error::other("invalid replay input"))?;
    let input: Input = serde_json::from_slice(&bytes)?;
    println!("{}", project(input)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(value: Value) -> io::Result<Value> {
        project(serde_json::from_value(value)?)
    }

    #[test]
    fn an_explicit_project_never_falls_back_to_the_container() {
        let mut input = json!({"container":"alloy","more":false,"response":null,
            "manual":{"version":"1.2.3","upstream":"unknown/project","containers":["alloy"]}});
        assert!(run(input.clone()).is_err());
        input["manual"]["upstream"] = json!("nodejs/node");
        input["manual"]["branch"] = json!("master");
        assert!(run(input).is_err());
    }

    #[test]
    fn mismatched_evidence_does_not_become_empty_notes() {
        let mut input = json!({"container":"alloy","version":"1.0.0","more":false,
            "response":[{"tag_name":"v1.1.0","draft":false,"prerelease":false,
            "html_url":"https://github.com/other/project/releases/tag/v1.1.0"}]});
        assert!(run(input.clone()).is_err());
        input["container"] = json!("gluetun");
        input["revision"] = json!("abcdef0");
        assert!(run(input.clone()).is_err());
        input["revision"] = json!("main");
        input["response"] = Value::Null;
        assert!(run(input).is_err());
    }
}
