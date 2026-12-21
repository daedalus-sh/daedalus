//! The one carry-over of the app's preferences into the store (wave 6.5.6).
//!
//! The commit switch and the theme were rows of the app's Postgres `settings`
//! table until the controller took them (`site.set_site_commit`,
//! `settings.save_theme`). Each moves once, declaratively: the first time
//! the controller serves them it asks the app for both values on the same
//! socket and under the same rules as the Apply's inputs (one declared GET,
//! `GET /api/controller/preferences`, from this agent's own uid, bounded and
//! decoded strictly), and writes each into its store where it was never
//! written ([`daedalus_store::Store::carry`]). The app's rows are only read,
//! never written; Postgres is never touched from here.
//!
//! An Apply never runs ahead of it: until the carry is done the commit switch
//! is not answered ([`commit_switch`]), so an Apply cannot build and switch
//! without committing because the switch had not come over yet.
use super::*;
use daedalus_store::preferences::Key;
use std::sync::Mutex;
use std::time::Instant;

const PATH: &str = "/api/controller/preferences";
/// A failed ask is not repeated sooner than this (the theme is read on every
/// page; an app that is down must not slow each one).
const RETRY: Duration = Duration::from_secs(15);

/// What the app answers: its rows as it reads them, `null` for none.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Answer {
    version: u8,
    theme: Option<Value>,
    site_commit: Option<Value>,
}

/// lib/theme.ts `isThemeChoice` and the preset ids `saveTheme` accepts.
pub(crate) fn theme_choice(v: &Value) -> bool {
    v["presetId"].is_string()
        && v["scheme"]
            .as_str()
            .is_some_and(|s| ["light", "dark", "system"].contains(&s))
}

/// The values to carry: a theme the app would have drawn with (its
/// `{ presetId, scheme }`), a commit switch that is a boolean. A row of any
/// other shape is what the app itself read as absent, so it is not carried.
fn values(answer: Answer) -> Result<Vec<(Key, Value)>, ApiError> {
    if answer.version != 1 {
        return Err(unavailable("the app's preferences are of another version"));
    }
    let mut out = Vec::new();
    if let Some(t) = answer.theme.filter(theme_choice) {
        out.push((
            Key::Theme,
            serde_json::json!({"presetId": t["presetId"], "scheme": t["scheme"]}),
        ));
    }
    if let Some(c) = answer.site_commit.filter(Value::is_boolean) {
        out.push((Key::SiteCommit, c));
    }
    Ok(out)
}

fn ask() -> Result<Vec<(Key, Value)>, ApiError> {
    let data = request(
        format!("GET {PATH} HTTP/1.0\r\nHost: localhost\r\nAccept: application/json\r\n\r\n")
            .as_bytes(),
    )?;
    let answer: Answer = serde_json::from_slice(&data)
        .map_err(|_| unavailable("the app's preferences do not decode"))?;
    values(answer)
}

/// Carry the app's values over unless that was done. Ok once it is done.
pub(crate) fn ensure() -> Result<(), ApiError> {
    static LAST_FAILED: Mutex<Option<Instant>> = Mutex::new(None);
    let mut store = open_store()?;
    let done = store
        .preferences_carried()
        .map_err(|_| unavailable("the controller's preferences cannot be read"))?;
    if done {
        return Ok(());
    }
    let mut last = LAST_FAILED.lock().unwrap_or_else(|p| p.into_inner());
    if last.is_some_and(|at| at.elapsed() < RETRY) {
        return Err(not_carried());
    }
    let carried = ask().and_then(|values| {
        store
            .carry(&values)
            .map_err(|_| unavailable("the app's preferences could not be kept"))
    });
    match carried {
        Ok(fresh) => {
            *last = None;
            if fresh {
                tracing::info!("the app's preferences were carried into the store");
            }
            Ok(())
        }
        Err(e) => {
            *last = Some(Instant::now());
            tracing::warn!(error = %e.msg, "the app's preferences are not carried yet");
            Err(not_carried())
        }
    }
}

fn not_carried() -> ApiError {
    unavailable(
        "the commit switch and the theme have not been carried over from the app yet; nothing was applied",
    )
}

/// Whether an Apply commits what it writes under site/: the store's switch,
/// false when it was never set. A switch set here stands whatever the app
/// held; one never set is refused while the app's value has not been
/// carried over.
pub(crate) fn commit_switch() -> Result<bool, ApiError> {
    let read = || -> Result<Option<bool>, ApiError> {
        Ok(open_store()?
            .preference(Key::SiteCommit)
            .map_err(|_| unavailable("the controller's preferences cannot be read"))?
            .and_then(|v| v.as_bool()))
    };
    if let Some(on) = read()? {
        return Ok(on);
    }
    ensure()?;
    Ok(read()?.unwrap_or(false))
}

/// `preferences.theme`: the theme the store holds, for the app's sign-in
/// page, which only the app serves (a sign-in door never moves). Carried
/// over first when it never was, as `settings.theme` does; a stored value
/// that is no theme choice is none. Never written from here.
pub(crate) fn theme_preference() -> Result<wire::ThemePreference, ApiError> {
    let read = || -> Result<Option<Value>, ApiError> {
        open_store()?
            .preference(Key::Theme)
            .map_err(|_| unavailable("the controller's preferences cannot be read"))
    };
    let stored = match read()? {
        Some(t) => Some(t),
        None => {
            ensure()?;
            read()?
        }
    };
    Ok(wire::ThemePreference {
        theme: stored.filter(theme_choice).and_then(|t| choice(&t)),
    })
}

fn choice(t: &Value) -> Option<wire::ThemeChoice> {
    Some(wire::ThemeChoice {
        preset_id: t["presetId"].as_str()?.to_owned(),
        scheme: t["scheme"].as_str()?.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_theme_answers_as_the_sign_in_page_reads_it() {
        let t = serde_json::json!({"presetId": "moss", "scheme": "light"});
        assert!(theme_choice(&t));
        assert_eq!(
            choice(&t),
            Some(wire::ThemeChoice {
                preset_id: "moss".into(),
                scheme: "light".into()
            })
        );
        let odd = serde_json::json!({"presetId": "moss", "scheme": "sepia"});
        assert!(!theme_choice(&odd));
        assert_eq!(choice(&serde_json::json!({"presetId": 1})), None);
    }

    fn answer(text: &str) -> Result<Vec<(Key, Value)>, ApiError> {
        values(serde_json::from_str(text).unwrap())
    }

    #[test]
    fn only_values_the_app_would_have_read_are_carried() {
        let v = answer(
            r#"{"version":1,"theme":{"presetId":"moss","scheme":"light","x":1},"siteCommit":true}"#,
        )
        .unwrap();
        assert_eq!(
            v,
            vec![
                (
                    Key::Theme,
                    serde_json::json!({"presetId":"moss","scheme":"light"})
                ),
                (Key::SiteCommit, Value::Bool(true)),
            ]
        );
        let v = answer(
            r#"{"version":1,"theme":{"presetId":"moss","scheme":"dim"},"siteCommit":"yes"}"#,
        )
        .unwrap();
        assert!(v.is_empty());
        assert!(answer(r#"{"version":1,"theme":null,"siteCommit":null}"#)
            .unwrap()
            .is_empty());
        assert!(answer(r#"{"version":2,"theme":null,"siteCommit":null}"#).is_err());
        assert!(serde_json::from_str::<Answer>(
            r#"{"version":1,"theme":null,"siteCommit":null,"more":1}"#
        )
        .is_err());
    }

    #[test]
    fn the_switch_carried_is_the_switch_an_apply_reads() {
        let dir = std::env::temp_dir().join(format!("carry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let mut store = Store::open(&dir.join("core.sqlite")).unwrap();
        let values = answer(r#"{"version":1,"theme":null,"siteCommit":true}"#).unwrap();
        assert!(store.carry(&values).unwrap());
        assert_eq!(
            store.preference(Key::SiteCommit).unwrap(),
            Some(Value::Bool(true))
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
