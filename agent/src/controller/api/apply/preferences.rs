//! The two preferences the controller owns (wave 6.5.6), read from its
//! store: the commit switch an Apply obeys and the theme the sign-in page
//! draws with. The app's own rows were carried over once; nothing asks the
//! app for them any more (wave 6.10.1).
use super::*;
use daedalus_store::preferences::Key;

/// lib/theme.ts `isThemeChoice` and the preset ids `saveTheme` accepts.
pub(crate) fn theme_choice(v: &Value) -> bool {
    v["presetId"].is_string()
        && v["scheme"]
            .as_str()
            .is_some_and(|s| ["light", "dark", "system"].contains(&s))
}

fn read(key: Key) -> Result<Option<Value>, ApiError> {
    open_store()?
        .preference(key)
        .map_err(|_| unavailable("the controller's preferences cannot be read"))
}

/// Whether an Apply commits what it writes under site/: the store's switch,
/// false when it was never set.
pub(crate) fn commit_switch() -> Result<bool, ApiError> {
    Ok(read(Key::SiteCommit)?
        .and_then(|v| v.as_bool())
        .unwrap_or(false))
}

/// `preferences.theme`: the theme the store holds, for the sign-in page; a
/// stored value that is no theme choice is none. Never written from here.
pub(crate) fn theme_preference() -> Result<wire::ThemePreference, ApiError> {
    Ok(wire::ThemePreference {
        theme: read(Key::Theme)?
            .filter(theme_choice)
            .and_then(|t| choice(&t)),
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
}
