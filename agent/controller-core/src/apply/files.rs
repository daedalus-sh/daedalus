//! Compare the legacy Apply "files" object with trusted renderer output.
//! The request never supplies a destination. Per-app operator secrets use
//! the separate merge verb and are never whole-file replacements here.
use crate::vault;
use serde::de::{self, MapAccess, Visitor};
use serde::Deserializer;
use std::collections::{BTreeMap, BTreeSet};

pub enum ChangeSet<'a> {
    Registry {
        apps: &'a [u8],
        /// None with the controller as the writer of nodes.json: an Apply
        /// never carries it then.
        nodes: Option<&'a [u8]>,
    },
    Rotation {
        input: &'a vault::Input<'a>,
        ciphertext: &'a [u8],
        recipients: &'a BTreeSet<String>,
    },
}

pub struct Rendered<'a> {
    pub change: ChangeSet<'a>,
    pub site: Option<&'a [u8]>,
    /// network.json, when the draft changes it (apply/network.rs).
    pub network: Option<&'a [u8]>,
    /// modules.json, with the controller as the writer of the module keys
    /// (apply/modules.rs, wave 6.5.5).
    pub modules: Option<&'a [u8]>,
    pub readme: &'a [u8],
    pub stamp: &'a [u8],
}

impl Rendered<'_> {
    /// Compare only. The caller must produce validated inputs, freeze the
    /// provenance timestamp and reuse the original randomized ciphertext.
    pub fn matches(&self, bytes: &[u8]) -> bool {
        if bytes.len() > 16 * 1024 * 1024 {
            return false;
        }
        let Some(expected) = self.expected() else {
            return false;
        };
        let mut decoder = serde_json::Deserializer::from_slice(bytes);
        decoder.deserialize_map(Exact(expected)).is_ok() && decoder.end().is_ok()
    }
    fn expected(&self) -> Option<BTreeMap<&'static str, &[u8]>> {
        let mut expected =
            BTreeMap::from([("README.md", self.readme), ("daedalus.json", self.stamp)]);
        if let Some(site) = self.site {
            expected.insert("site.json", site);
        }
        if let Some(network) = self.network {
            expected.insert("network.json", network);
        }
        if let Some(modules) = self.modules {
            expected.insert("modules.json", modules);
        }
        match &self.change {
            ChangeSet::Registry { apps, nodes } => {
                expected.insert("apps.json", *apps);
                if let Some(nodes) = nodes {
                    expected.insert("nodes.json", *nodes);
                }
            }
            ChangeSet::Rotation {
                input,
                ciphertext,
                recipients,
            } => {
                if !input.accepts(ciphertext, recipients) {
                    return None;
                }
                expected.insert(input.path(), *ciphertext);
            }
        }
        if expected.values().any(|v| v.is_empty() || v.contains(&0)) {
            return None;
        }
        Some(expected)
    }
}

/// Trusted adapter inputs for a single approval. Generation identifies
/// the base, not the post-activation observation. Policy and consequences
/// are the exact versioned plan bytes shown to the operator.
pub struct Approval<'a> {
    pub actor: &'a str,
    pub target: &'a str,
    pub backend_version: &'a str,
    pub epoch: &'a str,
    pub revision: &'a str,
    pub generation: &'a str,
    pub policy: &'a [u8],
    pub consequences: &'a [u8],
}

impl Approval<'_> {
    /// Bind Plan::digest to the rendered files, independently of wire
    /// object order or escaping. No secret plaintext enters the hash.
    pub fn digest(&self, files: &Rendered<'_>) -> Option<[u8; 32]> {
        use sha2::{Digest, Sha256};
        let identity = [
            self.actor,
            self.target,
            self.backend_version,
            self.epoch,
            self.revision,
            self.generation,
        ];
        if identity
            .iter()
            .any(|s| s.trim().is_empty() || s.contains('\0'))
            || self.policy.is_empty()
            || self.consequences.is_empty()
        {
            return None;
        }
        let mut hash = Sha256::new().chain_update(b"daedalus/site.apply/inputs/v1\0");
        let mut field = |bytes: &[u8]| {
            hash.update((bytes.len() as u64).to_be_bytes());
            hash.update(bytes);
        };
        for value in identity {
            field(value.as_bytes());
        }
        field(self.policy);
        field(self.consequences);
        for (path, body) in files.expected()? {
            field(path.as_bytes());
            field(body);
        }
        Some(hash.finalize().into())
    }
}

// Decode entries once, without a JSON Value that would merge duplicate keys.
struct Exact<'a>(BTreeMap<&'static str, &'a [u8]>);
impl<'de> Visitor<'de> for Exact<'_> {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("approved Apply files")
    }
    fn visit_map<A: MapAccess<'de>>(mut self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map.next_key::<String>()? {
            let expected = self
                .0
                .remove(key.as_str())
                .ok_or_else(|| de::Error::custom("unexpected file"))?;
            if map.next_value::<String>()?.as_bytes() != expected {
                return Err(de::Error::custom("changed file"));
            }
        }
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(de::Error::custom("missing file"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn all_and_only_rendered_bytes() {
        let ordinary = Rendered {
            change: ChangeSet::Registry {
                apps: b"a",
                nodes: Some(b"n"),
            },
            site: None,
            network: None,
            modules: None,
            readme: b"r\n",
            stamp: b"s",
        };
        let wire = r#"{"nodes.json":"n","apps.json":"a","daedalus.json":"s","README.md":"r\n"}"#;
        let approval = Approval {
            actor: "operator",
            target: "box",
            backend_version: "1",
            epoch: "a",
            revision: "base",
            generation: "original",
            policy: b"policy",
            consequences: b"effects",
        };
        let digest = approval.digest(&ordinary).unwrap();
        for altered in [
            Approval {
                actor: "other",
                ..approval
            },
            Approval {
                target: "other",
                ..approval
            },
            Approval {
                backend_version: "2",
                ..approval
            },
            Approval {
                epoch: "b",
                ..approval
            },
            Approval {
                revision: "new",
                ..approval
            },
            Approval {
                generation: "new",
                ..approval
            },
            Approval {
                policy: b"new",
                ..approval
            },
            Approval {
                consequences: b"new",
                ..approval
            },
        ] {
            assert_ne!(digest, altered.digest(&ordinary).unwrap());
        }
        assert!(Approval {
            actor: "",
            ..approval
        }
        .digest(&ordinary)
        .is_none());
        assert!(ordinary.matches(wire.as_bytes()));
        assert!(!ordinary.matches(&vec![b' '; 16 * 1024 * 1024 + 1]));
        for bad in [
            wire.replace("r\\n", "r"),
            wire.replace("\"n\"", "null"),
            wire.replace("nodes.json", "../nodes.json"),
            wire.replace("nodes.json", "vault/apps/demo-env.sops"),
            wire.replace("\"nodes.json\":\"n\",", ""),
            wire.replace('{', r#"{"nodes.json":"n","#),
            wire.replace('{', r#"{"nodes\u002ejson":"n","#),
            wire.replace('{', r#"{"site.json":null,"#),
            wire.replace('{', r#"{"vault/github-app.sops":"a","#),
            format!("{wire}{{}}"),
        ] {
            assert!(!ordinary.matches(bad.as_bytes()));
        }
        assert_ne!(
            digest,
            approval
                .digest(&Rendered {
                    site: Some(b"site"),
                    ..ordinary
                })
                .unwrap()
        );
    }
    #[test]
    fn rotations_are_single_and_bound_to_the_recipient_policy() {
        let input = vault::Input::Cloudflare("fixture-plaintext");
        let recipients = BTreeSet::from(["demo".to_owned()]);
        let ciphertext = json!({"data":"ENC[AES256_GCM,value]","sops":{"mac":"ENC[AES256_GCM,mac]",
            "age":[{"recipient":"demo","enc":"-----BEGIN AGE ENCRYPTED FILE-----"}]}})
        .to_string();
        let rotation = Rendered {
            change: ChangeSet::Rotation {
                input: &input,
                ciphertext: ciphertext.as_bytes(),
                recipients: &recipients,
            },
            site: Some(b"current"),
            network: None,
            modules: None,
            readme: b"r",
            stamp: b"s",
        };
        let mut files = json!({"README.md":"r","daedalus.json":"s","site.json":"current", (input.path()):ciphertext});
        let matches = |v: &serde_json::Value| rotation.matches(v.to_string().as_bytes());
        assert!(matches(&files));
        let empty = BTreeSet::new();
        let no_policy = Rendered {
            change: ChangeSet::Rotation {
                input: &input,
                ciphertext: ciphertext.as_bytes(),
                recipients: &empty,
            },
            ..rotation
        };
        assert!(!no_policy.matches(files.to_string().as_bytes()));
        files["apps.json"] = json!("a");
        assert!(!matches(&files));
        files.as_object_mut().unwrap().remove("apps.json");
        files[input.path()] = json!("fixture-plaintext");
        assert!(!matches(&files));
    }
}
