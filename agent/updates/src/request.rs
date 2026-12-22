//! What a run is built from: the request, and the facts its unit read before
//! starting (host/image-run.sh, host/maintenance-run.sh), as one JSON line.
use crate::policy::{Pins, Site};
use crate::{claude, engine, image, version};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What the run was asked, and what it read first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Header {
    Image {
        id: String,
        request: image::Request,
        pins: Pins,
        site: Site,
    },
    Version {
        id: String,
        request: version::Request,
        pins: BTreeMap<String, version::Pin>,
        site: Site,
    },
    Engine {
        id: String,
        request: engine::Request,
        site: Site,
        url: String,
    },
    ClaudeCode {
        id: String,
        request: claude::Request,
        site: Site,
    },
}

impl Header {
    pub fn id(&self) -> &str {
        match self {
            Header::Image { id, .. }
            | Header::Version { id, .. }
            | Header::Engine { id, .. }
            | Header::ClaudeCode { id, .. } => id,
        }
    }
}
