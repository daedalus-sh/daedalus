//! Comparison fixtures are opt-in, typed and closed. The recorder has
//! no input parameter for headers, cookies, tokens or arbitrary payloads.
use serde::{Deserialize, Serialize};

#[derive(Default)]
pub struct Recorder {
    enabled: bool,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Scheme {
    Light,
    Dark,
    System,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    Terracotta,
    Graphite,
    Cobalt,
    Moss,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Theme {
    pub scheme: Scheme,
    pub preset_id: Preset,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Exchange {
    version: u8,
    operation: String,
    value: Theme,
}

impl Recorder {
    pub fn for_comparison() -> Self {
        Self { enabled: true }
    }
    pub fn record_theme(&self, value: Theme) -> Option<Vec<u8>> {
        self.enabled.then(|| {
            serde_json::to_vec(&Exchange {
                version: 1,
                operation: "settings.theme".into(),
                value,
            })
            .expect("closed theme schema")
        })
    }
    pub fn replay_theme(record: &[u8]) -> Option<Theme> {
        if record.len() > 256 {
            return None;
        }
        let exchange: Exchange = serde_json::from_slice(record).ok()?;
        (exchange.version == 1 && exchange.operation == "settings.theme").then_some(exchange.value)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closed_recording() {
        let theme = Theme {
            scheme: Scheme::System,
            preset_id: Preset::Cobalt,
        };
        assert!(Recorder::default().record_theme(theme).is_none());
        let bytes = Recorder::for_comparison().record_theme(theme).unwrap();
        assert_eq!(Recorder::replay_theme(&bytes), Some(theme));
        for field in ["headers", "token", "secret"] {
            let mut record: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            record[field] = serde_json::json!("forbidden");
            assert!(Recorder::replay_theme(&serde_json::to_vec(&record).unwrap()).is_none());
        }
        assert!(serde_json::from_str::<Theme>(r#"{"scheme":"dark","presetId":"token"}"#).is_err());
    }
}
