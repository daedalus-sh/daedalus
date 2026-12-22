//! `nodes.box_providers` (`fetchBoxProvidersFn`, app/src/server/nodes.ts):
//! whether this box runs the `tv` module, whose subgen is its own provider,
//! and the policy stored for it under the settings key `providers.box`.
//!
//! The policy is the store's one settings row
//! (`daedalus_store::history::SETTINGS`); none is an empty policy, a store
//! that cannot be read a failure. `present` comes from the
//! modules export, read as `makeCtx` reads it. Node declares no input.
use super::super::feeds::snapshot;
use super::super::machines::with_reader;
use super::super::operations::{ignored, OpError, Reply};
use super::super::reports::{parse, stringify, J};
use super::Env;
use daedalus_store::history::read::{Field, Reader};
use daedalus_store::history::Table;
use serde_json::{value::RawValue, Map, Number, Value};

/// `BOX_PROVIDERS_KEY` (lib/providers/policy.ts).
const KEY: &str = "providers.box";
/// `MODULES_EXPORT` (core/ctx.ts).
const MODULES: &str = "modules.json";

pub(super) async fn box_providers(env: &Env, value: Value) -> Reply {
    ignored(value);
    let stored = with_reader(stored).await?;
    let present = match &env.export {
        Some(dir) => tv_enabled(&dir.join(MODULES)).await,
        None => false,
    };
    answer(present, stored.as_ref())
}

/// `boxProviders`' two reads (host/providers/fleet.ts), for the gateway
/// sync: whether the `tv` module runs, and the stored policy when
/// `isBoxProviderPolicy` accepts it. A store that cannot be read fails.
pub(in crate::service::web) async fn box_policy(
    export: Option<&std::path::Path>,
) -> Result<(bool, Option<Value>), OpError> {
    let stored = with_reader(stored).await?;
    let present = match export {
        Some(dir) => tv_enabled(&dir.join(MODULES)).await,
        None => false,
    };
    Ok((
        present,
        stored.filter(is_box_provider_policy).map(|v| value_of(&v)),
    ))
}

/// `{ present, policy }`: the stored policy as Node holds it, or `{}` when
/// there is none or `isBoxProviderPolicy` refuses it.
fn answer(present: bool, stored: Option<&J>) -> Reply {
    let policy = match stored.filter(|v| is_box_provider_policy(v)) {
        Some(v) => stringify(Some(v)),
        None => "{}".into(),
    };
    RawValue::from_string(format!("{{\"present\":{present},\"policy\":{policy}}}"))
        .map_err(|_| OpError::Failed)
}

/// `readSetting`'s row: the value of the row keyed `providers.box`, in the
/// order its image holds it.
fn stored(reader: &mut Reader) -> Result<Option<J>, OpError> {
    let read = reader.read(|view| {
        let mut found = None;
        view.rows(Table::Settings, &[Field::Json("$")], |v| {
            let image = v[0].as_deref().ok_or_else(|| anyhow::anyhow!("settings"))?;
            let row = parse(image).ok_or_else(|| anyhow::anyhow!("settings"))?;
            let J::Obj(fields) = row else {
                anyhow::bail!("settings")
            };
            let field = |name: &str| {
                let name: Vec<u16> = name.encode_utf16().collect();
                fields.iter().find(|(k, _)| *k == name).map(|(_, v)| v)
            };
            let key: Vec<u16> = KEY.encode_utf16().collect();
            if matches!(field("key"), Some(J::Str(k)) if *k == key) {
                found = field("value").cloned();
            }
            Ok(())
        })?;
        Ok(found)
    });
    match read {
        Ok(Some(found)) => Ok(found),
        _ => Err(OpError::Failed),
    }
}

/// `ctx.modules.enabled('tv')`: the export decoded as `recordOf(bool)`, an
/// unreadable or invalid one read as no module at all.
async fn tv_enabled(path: &std::path::Path) -> bool {
    let modules = snapshot(path, None, |data| {
        let o = data?.as_object()?;
        o.values().all(Value::is_boolean).then(|| o.clone())
    })
    .await;
    modules.is_some_and(|m| m.get("tv") == Some(&Value::Bool(true)))
}

/// `isBoxProviderPolicy` (lib/providers/policy.ts).
fn is_box_provider_policy(v: &J) -> bool {
    let J::Obj(fields) = v else { return false };
    let get = |fields: &[(Vec<u16>, J)], name: &str| {
        let name: Vec<u16> = name.encode_utf16().collect();
        fields
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.clone())
    };
    let subgen = match get(fields, "subgen") {
        None => return true,
        Some(s) => s,
    };
    // `typeof s === 'object'`: an array is one too, and has neither key.
    let s = match subgen {
        J::Obj(s) => s,
        J::Arr(_) => return true,
        _ => return false,
    };
    if get(&s, "offer").is_some_and(|o| !matches!(o, J::Bool(_))) {
        return false;
    }
    match get(&s, "models") {
        None => true,
        Some(models) => crate::controller::decisions::model_policies(&value_of(&models)).is_ok(),
    }
}

/// A value for the checks `decisions` shares with the write; the order of
/// keys is no part of what they check.
pub(super) fn value_of(v: &J) -> Value {
    match v {
        J::Null => Value::Null,
        J::Bool(b) => Value::Bool(*b),
        J::Num(n) => Number::from_f64(*n).map_or(Value::Null, Value::Number),
        J::Str(s) => Value::String(String::from_utf16_lossy(s)),
        J::Arr(items) => Value::Array(items.iter().map(value_of).collect()),
        J::Obj(fields) => Value::Object(
            fields
                .iter()
                .map(|(k, v)| (String::from_utf16_lossy(k), value_of(v)))
                .collect::<Map<_, _>>(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(text: &str) -> String {
        let stored = parse(text).expect("json");
        answer(true, Some(&stored)).unwrap().get().to_owned()
    }

    #[test]
    fn the_policy_keeps_its_stored_order() {
        // jsonb's order (shorter keys first), not a sorted one.
        let text = r#"{"subgen":{"offer":true,"models":{"whisper":{"alias":"stt"}}}}"#;
        assert_eq!(
            policy(text),
            format!(r#"{{"present":true,"policy":{text}}}"#)
        );
        assert_eq!(
            answer(false, None).unwrap().get(),
            r#"{"present":false,"policy":{}}"#
        );
    }

    #[test]
    fn a_fresh_host_has_no_policy_and_a_saved_one_is_read() {
        use crate::controller::decisions::exec::mirror;
        use crate::service::machines_owner::tail::write_setting;
        let dir = std::env::temp_dir().join(format!("box-policy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("core.sqlite");
        let mut store = daedalus_store::Store::open(&file).unwrap();
        mirror::converge(&mut store).unwrap();
        store.own_settings(None).unwrap();
        let mut reader = Reader::open(&file).unwrap();
        assert!(stored(&mut reader).unwrap().is_none());
        let owner = store.machines_owner().unwrap().unwrap();
        let value = serde_json::json!({"subgen": {"offer": true, "models": {}}});
        write_setting(&mut store, owner.fence(), KEY, &value).unwrap();
        let read = stored(&mut reader).unwrap();
        assert_eq!(
            answer(true, read.as_ref()).unwrap().get(),
            r#"{"present":true,"policy":{"subgen":{"offer":true,"models":{}}}}"#
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_policy_node_refuses_is_none() {
        for bad in [
            "[]",
            "null",
            r#"{"subgen":null}"#,
            r#"{"subgen":1}"#,
            r#"{"subgen":{"offer":"yes"}}"#,
            r#"{"subgen":{"offer":null}}"#,
            r#"{"subgen":{"models":[]}}"#,
            r#"{"subgen":{"models":{"whisper":{"alias":"Not An Alias"}}}}"#,
            r#"{"subgen":{"models":{"whisper":{"mode":"dance"}}}}"#,
            r#"{"subgen":{"models":{"":{}}}}"#,
        ] {
            assert_eq!(policy(bad), r#"{"present":true,"policy":{}}"#, "{bad}");
        }
        for good in [
            "{}",
            r#"{"other":1}"#,
            r#"{"subgen":[]}"#,
            r#"{"subgen":{}}"#,
            r#"{"subgen":{"offer":false,"models":{}}}"#,
            r#"{"subgen":{"models":{"whisper":{"alias":" STT "}}}}"#,
        ] {
            assert_eq!(
                policy(good),
                format!(r#"{{"present":true,"policy":{good}}}"#),
                "{good}"
            );
        }
    }

    #[tokio::test]
    async fn tv_is_present_only_when_the_export_says_on() {
        let dir = std::env::temp_dir().join(format!("box-providers-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(MODULES);
        for (text, on) in [
            (r#"{"tv":true,"pihole":false}"#, true),
            (r#"{"tv":false}"#, false),
            (r#"{"pihole":true}"#, false),
            // `recordOf(bool)` refuses the whole record: the fallback.
            (r#"{"tv":true,"pihole":"on"}"#, false),
            (
                r#"{"daedalusExport":1,"schemaVersion":1,"data":{"tv":true}}"#,
                true,
            ),
            ("[]", false),
        ] {
            std::fs::write(&path, text).unwrap();
            assert_eq!(tv_enabled(&path).await, on, "{text}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(!tv_enabled(&path).await);
    }
}
