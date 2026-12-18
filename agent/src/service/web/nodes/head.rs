//! `machines.box_head` (`fetchBoxHeadFn`, server/machines.ts): `loadBoxHead`
//! (lib/dashboard/box-head.ts), the strip above the box's own System tabs.
//! Two files, as Node reads them: the site export (`siteIdentity`, its
//! hostname and NixOS release) and the host snapshot the
//! `daedalus-system-snapshot` timer writes (`hostFacts`, its kernel and
//! board), each decoded whole, so a snapshot that breaks Node's decoder
//! anywhere reads as `NO_FACTS` here too.
//!
//! Node keeps its snapshot read for a minute (`swrValue`); the controller
//! reads the file on every request, so for up to a minute after the timer
//! writes, the two may name different kernels.
use super::super::feeds::{decode_site, snapshot};
use super::super::reports::{decode, Fallback, S};
use super::*;
use std::path::Path;

// ── the host snapshot (lib/dashboard/host-facts.ts `hostFactsShape`) ─────────

const NS: S = S::Optional(&S::Nullable(&S::Str), Fallback::Null);
const NN: S = S::Optional(&S::Nullable(&S::Num), Fallback::Null);
const NB: S = S::Optional(&S::Nullable(&S::Bool), Fallback::Null);
const SELF_TEST: S = S::Obj(&[
    ("type", NS),
    ("status", NS),
    ("passed", S::Optional(&S::Bool, Fallback::False)),
    ("hours", NN),
]);
const DISK: S = S::Obj(&[
    ("device", S::Str),
    ("model", NS),
    ("family", NS),
    ("serial", NS),
    ("firmware", NS),
    ("sizeBytes", NN),
    ("rotationRate", NN),
    ("passed", NB),
    ("temperature", NN),
    ("powerOnHours", NN),
    ("powerCycles", NN),
    ("reallocated", NN),
    ("pending", NN),
    ("uncorrectable", NN),
    ("crcErrors", NN),
    ("percentageUsed", NN),
    ("spareAvailable", NN),
    ("mediaErrors", NN),
    ("unsafeShutdowns", NN),
    ("criticalWarning", NN),
    (
        "selfTests",
        S::Optional(&S::Arr(&SELF_TEST), Fallback::EmptyList),
    ),
]);
const SCRUB: S = S::Obj(&[
    ("state", NS),
    ("startedAt", NN),
    ("endedAt", NN),
    ("examined", NN),
    ("errors", NN),
]);
const VDEV: S = S::Obj(&[("name", S::Str), ("state", NS)]);
const POOL: S = S::Obj(&[
    ("name", S::Str),
    ("sizeBytes", S::Num),
    ("allocBytes", S::Num),
    ("freeBytes", S::Num),
    ("fragPct", NN),
    ("capacityPct", S::Num),
    ("health", S::Str),
    ("state", NS),
    ("vdevs", S::Optional(&S::Arr(&VDEV), Fallback::EmptyList)),
    ("scrub", S::Optional(&S::Nullable(&SCRUB), Fallback::Null)),
]);
const DATASET: S = S::Obj(&[
    ("name", S::Str),
    ("usedBytes", S::Num),
    ("snapshotBytes", S::Num),
    ("referencedBytes", S::Num),
    ("availableBytes", S::Num),
    ("mountpoint", NS),
    ("snapshots", S::Num),
]);
const PAIR: S = S::Obj(&[
    ("source", S::Str),
    ("target", S::Str),
    ("sourceLatest", NS),
    ("sourceAt", NN),
    ("targetLatest", NS),
    ("targetAt", NN),
    ("targetSnapshots", S::Num),
    ("lagSeconds", NN),
]);
const GENERATION: S = S::Obj(&[
    ("id", S::Num),
    ("date", S::Str),
    ("current", S::Optional(&S::Bool, Fallback::False)),
]);
const MODULE: S = S::Obj(&[
    ("locator", NS),
    ("sizeGb", NN),
    ("type", NS),
    ("speedMts", NN),
    ("manufacturer", NS),
    ("partNumber", NS),
    ("rank", NN),
]);
const HARDWARE: S = S::Obj(&[
    (
        "board",
        S::Obj(&[
            ("vendor", NS),
            ("model", NS),
            ("version", NS),
            (
                "bios",
                S::Obj(&[("vendor", NS), ("version", NS), ("date", NS)]),
            ),
        ]),
    ),
    ("chassis", S::Obj(&[("vendor", NS)])),
    (
        "cpu",
        S::Obj(&[
            ("model", NS),
            ("socket", NS),
            ("cores", NN),
            ("threads", NN),
            ("maxMhz", NN),
        ]),
    ),
    (
        "memory",
        S::Obj(&[
            ("slots", NN),
            ("maxCapacityGb", NN),
            ("populated", NN),
            ("totalGb", NN),
            (
                "modules",
                S::Optional(&S::Arr(&MODULE), Fallback::EmptyList),
            ),
        ]),
    ),
]);
const FAILED_UNIT: S = S::Obj(&[
    ("unit", S::Str),
    ("description", NS),
    ("activeState", NS),
    ("subState", NS),
]);
const JOB: S = S::Obj(&[
    ("timer", S::Str),
    ("service", NS),
    ("nextAt", NN),
    ("lastAt", NN),
    ("result", NS),
    ("exitStatus", NN),
]);
/// `hostFactsShape`. A snapshot without `hardware` decodes it as null here,
/// which reads as Node's `NO_HARDWARE`: no vendor, no model.
const HOST_FACTS: S = S::Obj(&[
    ("disks", S::Optional(&S::Arr(&DISK), Fallback::EmptyList)),
    ("pools", S::Optional(&S::Arr(&POOL), Fallback::EmptyList)),
    (
        "datasets",
        S::Optional(&S::Arr(&DATASET), Fallback::EmptyList),
    ),
    (
        "replication",
        S::Optional(&S::Arr(&PAIR), Fallback::EmptyList),
    ),
    (
        "generations",
        S::Optional(&S::Arr(&GENERATION), Fallback::EmptyList),
    ),
    ("kernel", NS),
    ("hardware", S::Optional(&HARDWARE, Fallback::Null)),
    (
        "failedUnits",
        S::Optional(&S::Arr(&FAILED_UNIT), Fallback::EmptyList),
    ),
    ("jobs", S::Optional(&S::Arr(&JOB), Fallback::EmptyList)),
]);

/// The snapshot's payload, decoded; `None` is Node's `NO_FACTS`.
pub(in crate::service::web) fn facts_of(v: Option<&Value>) -> Option<J> {
    let j = parse(&serde_json::to_string(v?).ok()?)?;
    decode(&HOST_FACTS, Some(&j), "").ok()
}

// ── the site export (host/contract/domains/site.ts) ─────────────────────────

/// What the head reads of `siteIdentity`; the default is `NO_SITE`'s.
#[derive(Default)]
struct Site {
    hostname: String,
    release: String,
    code_name: String,
    kernel: String,
}
fn site_of(v: Option<&Value>) -> Option<Site> {
    decode_site(v)?;
    let o = v?.as_object()?;
    let nixos = o.get("nixos")?.as_object()?;
    let text = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or_default().to_owned();
    Some(Site {
        hostname: text(o.get("hostname")),
        release: text(nixos.get("release")),
        code_name: text(nixos.get("codeName")),
        kernel: text(nixos.get("kernel")),
    })
}

// ── the head ────────────────────────────────────────────────────────────────

/// `ARCH[process.arch] ?? process.arch`: Node's name for the machine this
/// runs on, with its two common ones spelled as the kernel spells them.
pub(super) fn arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86" => "ia32",
        "powerpc64" => "ppc64",
        "powerpc" => "ppc",
        "loongarch64" => "loong64",
        other => other,
    }
}

/// Whether `s` holds `word` at `at`, ASCII letters in either case: a regex's
/// `i` flag without `u`, which never folds a character past ASCII onto one
/// inside it.
fn ascii_at(s: &[u16], at: usize, word: &str) -> bool {
    s.get(at..at + word.len()).is_some_and(|part| {
        part.iter()
            .zip(word.bytes())
            .all(|(&c, w)| c < 128 && (c as u8).eq_ignore_ascii_case(&w))
    })
}

/// `vendor.replace(/Micro-Star International Co\., Ltd\.?/i, 'MSI')
/// .replace(/, (Inc|LLC|Ltd)\.?$/i, '')`.
fn brand(vendor: &[u16]) -> Vec<u16> {
    const LEGAL: &str = "micro-star international co., ltd";
    let mut s = vendor.to_vec();
    if let Some(at) = (0..s.len()).find(|&i| ascii_at(&s, i, LEGAL)) {
        let mut end = at + LEGAL.len();
        if s.get(end) == Some(&u16::from(b'.')) {
            end += 1;
        }
        s.splice(at..end, "MSI".encode_utf16());
    }
    let body = match s.last() {
        Some(&c) if c == u16::from(b'.') => s.len() - 1,
        _ => s.len(),
    };
    if body >= 5
        && ["inc", "llc", "ltd"]
            .iter()
            .any(|w| ascii_at(&s, body - 5, ", ") && ascii_at(&s, body - 3, w))
    {
        s.truncate(body - 5);
    }
    s
}

/// `loadBoxHead` over what the two reads gave, `None` for a file Node falls
/// back on; `arch` is `ARCH[process.arch] ?? process.arch`.
fn head(site: Option<Site>, facts: Option<&J>, arch: &str) -> J {
    let site = site.unwrap_or_default();
    let os = if site.release.is_empty() {
        "NixOS".to_owned()
    } else if site.code_name.is_empty() {
        format!("NixOS {}", site.release)
    } else {
        format!("NixOS {} ({})", site.release, site.code_name)
    };
    let kernel = match prop(facts, "kernel") {
        Some(J::Str(k)) => J::Str(k.clone()),
        _ if site.kernel.is_empty() => J::Null,
        _ => jstr(&site.kernel),
    };
    let board = prop(prop(facts, "hardware"), "board");
    let mut parts: Vec<Vec<u16>> = vec![];
    if let Some(J::Str(vendor)) = prop(board, "vendor") {
        parts.push(brand(vendor));
    }
    if let Some(J::Str(model)) = prop(board, "model") {
        parts.push(model.clone());
    }
    let joined = parts.join(&u16::from(b' '));
    J::Obj(vec![
        (s16("hostname"), jstr(&site.hostname)),
        (s16("os"), jstr(&os)),
        (s16("kernel"), kernel),
        (s16("arch"), jstr(arch)),
        (
            s16("model"),
            if joined.is_empty() {
                J::Null
            } else {
                J::Str(joined)
            },
        ),
    ])
}

/// The reply, from the export directory and the snapshot's path; either
/// unset is a file that is not there. `fetchBoxHeadFn` has no validator:
/// whatever input came is handed to a handler that never reads it.
pub(super) async fn box_head(export: Option<&Path>, facts: Option<&Path>, _: Value) -> Reply {
    let site = match export {
        Some(dir) => snapshot(&dir.join("site.json"), Some(&[1.0]), site_of).await,
        None => None,
    };
    let facts = match facts {
        Some(path) => snapshot(path, None, facts_of).await,
        None => None,
    };
    reply(&head(site, facts.as_ref(), arch()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_head_answers_as_node() {
        let f: Value = serde_json::from_str(include_str!("../fixtures/head.json")).unwrap();
        let dir = std::env::temp_dir().join(format!("head-{}", std::process::id()));
        for case in f["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("export")).unwrap();
            if let Some(text) = case["site"].as_str() {
                std::fs::write(dir.join("export/site.json"), text).unwrap();
            }
            if let Some(text) = case["facts"].as_str() {
                std::fs::write(dir.join("system.json"), text).unwrap();
            }
            let site = snapshot(&dir.join("export/site.json"), Some(&[1.0]), site_of).await;
            let facts = snapshot(&dir.join("system.json"), None, facts_of).await;
            // Recorded where `process.arch` is x64.
            let rust = stringify(Some(&head(site, facts.as_ref(), "x86_64")));
            assert_eq!(rust, case["reply"].as_str().unwrap(), "{name}");
        }
        // The entry, on this machine: the same reply but for `arch`.
        let reply = box_head(
            Some(&dir.join("export")),
            Some(&dir.join("system.json")),
            Value::Null,
        )
        .await
        .unwrap();
        assert!(reply.get().contains(&format!("\"arch\":\"{}\"", arch())));
        // No validator: any input is answered, and nothing set is NO_SITE
        // beside NO_FACTS.
        let none = box_head(None, None, serde_json::json!({"x": 1}))
            .await
            .unwrap();
        assert_eq!(
            none.get(),
            format!(
                r#"{{"hostname":"","os":"NixOS","kernel":null,"arch":"{}","model":null}}"#,
                arch()
            )
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_vendor_loses_its_legal_suffix() {
        for (vendor, want) in [
            ("Micro-Star International Co., Ltd.", "MSI"),
            ("Micro-Star International Co., Ltd", "MSI"),
            ("Dell Inc.", "Dell Inc."),
            ("Maker, INC", "Maker"),
            ("Maker, Ltd..", "Maker, Ltd.."),
            (", Ltd.", ""),
            ("Ltd.", "Ltd."),
        ] {
            let got = brand(&vendor.encode_utf16().collect::<Vec<_>>());
            assert_eq!(String::from_utf16(&got).unwrap(), want, "{vendor}");
        }
    }
}
