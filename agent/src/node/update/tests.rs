//! The feed, the manifest, the swap and probation, on files and pure state.
//! The file strategy's tests are Windows' and Linux's (a Mac replaces its
//! app bundle whole: slot.rs, os/macos/bundle.rs).

#[cfg(not(target_os = "macos"))]
use std::path::Path;

use ed25519_dalek::{Signer, SigningKey};

use super::*;

#[test]
fn the_compiled_in_keys_parse() {
    assert!(!verifying_keys()
        .expect("every listed key is an ed25519 key")
        .is_empty());
}

/// A manifest signed as CI signs it: the context, then the bytes.
fn signed(key: &SigningKey, manifest: &[u8]) -> Vec<u8> {
    let mut m = MANIFEST_CONTEXT.to_vec();
    m.extend_from_slice(manifest);
    key.sign(&m).to_bytes().to_vec()
}

#[test]
fn a_manifest_holds_only_under_a_listed_key_and_its_own_context() {
    let key = SigningKey::from_bytes(&[7; 32]);
    let other = SigningKey::from_bytes(&[8; 32]);
    let keys = [other.verifying_key(), key.verifying_key()];
    let body = br#"{"product":"daedalus-agent"}"#;
    // Any listed key: the spare as much as the current one.
    verify_manifest(body, &signed(&key, body), &keys).unwrap();
    // Not listed.
    assert!(verify_manifest(body, &signed(&key, body), &keys[..1]).is_err());
    // Tampered, or a signature over the bytes alone (the per-asset scheme).
    assert!(verify_manifest(b"{}", &signed(&key, body), &keys).is_err());
    let bare = key.sign(body).to_bytes();
    assert!(verify_manifest(body, &bare, &keys).is_err());
    assert!(verify_manifest(body, &[0u8; 10], &keys).is_err());
}

#[cfg(not(target_os = "macos"))]
#[test]
fn an_old_binary_in_use_is_moved_aside_and_retired_later() {
    let old = Path::new("C:/x/daedalus-agent.exe.old");
    let taken = [
        "C:/x/daedalus-agent.exe.old.1",
        "C:/x/daedalus-agent.exe.old.2",
    ];
    let aside = free_aside(old, |p| taken.iter().any(|t| Path::new(t) == p));
    assert!(aside.ends_with("daedalus-agent.exe.old.3"));
    for yes in [
        "daedalus-agent.exe.old",
        "daedalus-agent.exe.old.1",
        "daedalus-agent.exe.old.12",
    ] {
        assert!(is_retired("daedalus-agent.exe", yes), "{yes}");
    }
    for no in [
        "daedalus-agent.exe",
        "daedalus-agent.exe.new",
        "daedalus-agent.exe.old.",
        "daedalus-agent.exe.old.x",
        "daedalus-agent.exe.older",
        "daedalus-agent-tray.exe.old",
    ] {
        assert!(!is_retired("daedalus-agent.exe", no), "{no}");
    }
}

#[cfg(not(target_os = "macos"))]
#[test]
fn suffixed_names() {
    let p = suffixed(Path::new("C:/x/daedalus-agent.exe"), "old");
    assert!(p.ends_with("daedalus-agent.exe.old"));
}

/// A manifest signed as CI signs it — `openssl pkeyutl -sign -rawin` over
/// the context and the bytes, with a throwaway key made for this test —
/// holds here: the two ends agree on the message.
#[test]
fn a_manifest_signed_by_openssl_holds() {
    let key = ed25519_dalek::VerifyingKey::from_bytes(
        &hex::decode("b91d1361995d23ad28acac8a269de16aafa6caf1ecbdc259b422b395c9fa0ea5")
            .unwrap()
            .try_into()
            .unwrap(),
    )
    .unwrap();
    let sig = hex::decode(
        "4da6bb22139ae410e336c889f5bceb1853ae69676cc3cbc6300fa57b91f1aabb\
         bbfbe4d3c2fcf0609132ec08b8f8c3fd6042dfb81e6eda139fa5ba77aceca20c",
    )
    .unwrap();
    verify_manifest(br#"{"product":"daedalus-agent"}"#, &sig, &[key]).unwrap();
}

#[test]
fn every_asset_has_a_target_and_a_local_name() {
    for (target, remote, local) in ASSETS.iter().chain(OPTIONAL_ASSETS) {
        assert!(!target.is_empty() && !remote.is_empty() && !local.is_empty());
        assert!(remote.contains(target), "{remote} is named for {target}");
        assert!(!local.contains('/') && !local.contains('\\'));
    }
}

/// The manifest CI writes for a release of `version`, carrying this
/// target's assets (`optional` too, when asked), each of `bytes`.
fn manifest(version: &str, optional: bool, bytes: &[u8]) -> Manifest {
    use sha2::Digest;
    let sha = hex::encode(sha2::Sha256::digest(bytes));
    let entries = ASSETS
        .iter()
        .chain(if optional { OPTIONAL_ASSETS } else { &[] })
        .map(|(target, name, local)| ManifestAsset {
            target: target.to_string(),
            role: role_of(local).into(),
            name: name.to_string(),
            sha256: sha.clone(),
            size: bytes.len() as u64,
        })
        .collect();
    Manifest {
        product: PRODUCT.into(),
        version: version.into(),
        tag: format!("agent-v{version}"),
        assets: entries,
    }
}

/// The release GitHub lists for `m`: its tag and every file it names.
fn listed(m: &Manifest) -> ApiRelease {
    ApiRelease {
        tag_name: m.tag.clone(),
        draft: false,
        prerelease: false,
        assets: m
            .assets
            .iter()
            .map(|a| a.name.clone())
            .chain([MANIFEST.into(), MANIFEST_SIG.into()])
            .map(|n| ApiAsset {
                browser_download_url: format!("https://x/{n}"),
                name: n,
            })
            .collect(),
    }
}

#[test]
fn the_manifest_decides_the_version_the_target_and_the_files() {
    let running = semver::Version::parse("0.20.0").unwrap();
    let pick = |m: &Manifest, r: &ApiRelease, installed: bool| {
        assets_of(m, r, &running, &Want::Newest, None, |_| installed)
    };
    let m = manifest("0.21.0", true, b"bin");
    // Everything there, the optional ones installed: all of them, sized
    // and hashed as the manifest says.
    let (v, got) = pick(&m, &listed(&m), true).unwrap();
    assert_eq!(v.to_string(), "0.21.0");
    assert_eq!(got.len(), ASSETS.len() + OPTIONAL_ASSETS.len());
    assert!(got
        .iter()
        .all(|a| a.size == 3 && a.url.starts_with("https://x/")));
    // Not installed here: only the required ones.
    assert_eq!(pick(&m, &listed(&m), false).unwrap().1.len(), ASSETS.len());
    // Listed under another tag than it says (an old release re-published
    // as a new one), or a version that is not its tag's.
    let r = ApiRelease {
        tag_name: "agent-v99.0.0".into(),
        ..listed(&m)
    };
    assert!(pick(&m, &r, false).is_err());
    let wrong = Manifest {
        version: "0.22.0".into(),
        ..m.clone()
    };
    assert!(pick(&wrong, &listed(&wrong), false).is_err());
    let built = Manifest {
        version: "0.21.0+g1234567".into(),
        tag: "agent-v0.21.0+g1234567".into(),
        ..m.clone()
    };
    assert!(pick(&built, &listed(&built), false).is_err());
    // Not newer, or rolled back from.
    let old = manifest("0.20.0", false, b"bin");
    assert!(pick(&old, &listed(&old), false).is_err());
    let refused = semver::Version::parse("0.21.0").unwrap();
    assert!(assets_of(
        &m,
        &listed(&m),
        &running,
        &Want::Newest,
        Some(&refused),
        |_| false
    )
    .is_err());
    // Another product's manifest.
    let theirs = Manifest {
        product: "santree".into(),
        ..m.clone()
    };
    assert!(pick(&theirs, &listed(&theirs), false).is_err());
    // Another target's binary under this one's name: not this target's.
    let mut swapped = m.clone();
    for a in &mut swapped.assets {
        a.target = "x86_64-unknown-freebsd".into();
    }
    assert!(pick(&swapped, &listed(&swapped), false).is_err());
    // A file the manifest names that the release does not carry.
    let mut short = listed(&m);
    short.assets.retain(|a| a.name != ASSETS[0].1);
    assert!(pick(&m, &short, false).is_err());
    // A hash that is not one.
    let mut bad = m.clone();
    bad.assets[0].sha256 = "zz".into();
    assert!(pick(&bad, &listed(&bad), false).is_err());
    // Unknown fields are refused: the manifest is a contract.
    assert!(serde_json::from_str::<Manifest>(
        r#"{"product":"daedalus-agent","version":"1.0.0","tag":"agent-v1.0.0","assets":[],"x":1}"#
    )
    .is_err());
}

/// The macOS app bundle's entry, as 0.24's manifest carries it.
fn bundle_entry() -> ManifestAsset {
    ManifestAsset {
        target: "universal-apple-darwin".into(),
        role: ROLE_BUNDLE.into(),
        name: "daedalus-agent-universal-apple-darwin.app.zip".into(),
        sha256: "ab".repeat(32),
        size: 1234,
    }
}

/// A 0.24-shaped manifest: the Mac's bundle and its DMG, no bare macOS
/// binaries — and this target's own entries only when `bare`.
fn bundled(version: &str, bare: bool) -> Manifest {
    let mut m = manifest(version, true, b"bin");
    if !bare {
        m.assets.clear();
    }
    m.assets.push(bundle_entry());
    m.assets.push(ManifestAsset {
        target: "universal-apple-darwin".into(),
        role: "installer".into(),
        name: "daedalus-agent-macos.dmg".into(),
        sha256: "cd".repeat(32),
        size: 99,
    });
    m
}

#[test]
fn a_manifest_with_a_bundle_or_an_unknown_role_parses() {
    let m: Manifest = serde_json::from_str(&format!(
        r#"{{"product":"daedalus-agent","version":"0.24.0","tag":"agent-v0.24.0","assets":[
            {{"target":"universal-apple-darwin","role":"bundle","name":"daedalus-agent-universal-apple-darwin.app.zip","sha256":"{a}","size":1234}},
            {{"target":"universal-apple-darwin","role":"installer","name":"daedalus-agent-macos.dmg","sha256":"{b}","size":99}},
            {{"target":"x86_64-pc-windows-msvc","role":"service","name":"daedalus-agent-x86_64-pc-windows-msvc.exe","sha256":"{a}","size":5}}]}}"#,
        a = "ab".repeat(32),
        b = "cd".repeat(32),
    ))
    .unwrap();
    assert_eq!(m.assets.len(), 3);
    assert_eq!(m.assets[0], bundle_entry());
    assert_eq!(m.assets[1].role, "installer");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn windows_and_linux_never_see_a_bundle() {
    let running = semver::Version::parse("0.23.0").unwrap();
    let offer = |m: &Manifest| assets_of(m, &listed(m), &running, &Want::Newest, None, |_| true);
    // A Mac-only release is skipped.
    assert!(offer(&bundled("0.24.0", false)).is_err());
    // A release with this target's binaries is installed whatever else it
    // carries: the Mac's bundle and DMG beside them are ignored.
    let with = bundled("0.24.0", true);
    let without = manifest("0.24.0", true, b"bin");
    assert_eq!(offer(&with).unwrap(), offer(&without).unwrap());
}

#[test]
fn a_download_is_kept_only_at_the_manifests_size_and_hash() {
    use sha2::Digest;
    let dir = std::env::temp_dir().join(format!("daedalus-download-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("daedalus-agent.new");
    let body = b"the new binary".to_vec();
    let sha: [u8; 32] = sha2::Sha256::digest(&body).into();
    store_verified(&body[..], &path, body.len() as u64, &sha).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), body);
    // Longer than stated: refused before it is all read, and removed.
    assert!(store_verified(&body[..], &path, 4, &sha).is_err());
    assert!(!path.exists());
    // Shorter, or other bytes: refused, removed.
    assert!(store_verified(&body[..], &path, 100, &sha).is_err());
    assert!(store_verified(&b"the old binary"[..], &path, 14, &sha).is_err());
    assert!(!path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_bad_copy_is_retired_like_an_old_one() {
    for yes in ["daedalus-agent.exe.bad", "daedalus-agent.exe.bad.2"] {
        assert!(is_retired("daedalus-agent.exe", yes), "{yes}");
    }
    for no in ["daedalus-agent.exe.badx", "daedalus-agent.exe.bad."] {
        assert!(!is_retired("daedalus-agent.exe", no), "{no}");
    }
}

fn on_probation(version: &str, starts: u32) -> crate::core::state::State {
    crate::core::state::State {
        probation: Some(crate::core::state::Probation {
            version: version.into(),
            from: "0.18.0".into(),
            starts,
            installed_at: "t0".into(),
        }),
        ..Default::default()
    }
}

#[test]
fn a_new_version_counts_its_starts_and_is_rolled_back_past_the_limit() {
    // Nothing on probation: an ordinary start.
    let mut s = crate::core::state::State::default();
    assert_eq!(judge_start(&mut s, "0.19.0", "t"), Start::Normal);
    // Installed: each start counts, up to MAX_STARTS.
    let mut s = crate::core::state::State::default();
    begin_probation(&mut s, "0.19.0", "t0");
    assert_eq!(s.probation.as_ref().unwrap().from, crate::VERSION);
    for n in 1..=MAX_STARTS {
        assert_eq!(judge_start(&mut s, "0.19.0", "t"), Start::Probation(n));
        assert_eq!(s.probation.as_ref().unwrap().starts, n);
    }
    // One more: rolled back, remembered, the probation gone.
    let mut s = on_probation("0.19.0", MAX_STARTS);
    s.probation.as_mut().unwrap().from = "0.18.0".into();
    let r = crate::core::state::RolledBack {
        version: "0.19.0".into(),
        to: "0.18.0".into(),
        starts: MAX_STARTS,
        at: "t9".into(),
    };
    assert_eq!(
        judge_start(&mut s, "0.19.0", "t9"),
        Start::RollBack(r.clone())
    );
    assert_eq!(s.probation, None);
    assert_eq!(s.rolled_back, Some(r));
    // Another version runs than the one on probation (put back by
    // hand): nothing is counted, and the probation is over.
    let mut s = on_probation("0.19.0", 1);
    assert_eq!(judge_start(&mut s, "0.18.0", "t"), Start::Normal);
    assert_eq!(s.probation, None);
    // A newer install forgets the version rolled back from.
    let mut s = crate::core::state::State {
        rolled_back: Some(crate::core::state::RolledBack {
            version: "0.19.0".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    begin_probation(&mut s, "0.20.0", "t");
    assert_eq!(s.rolled_back, None);
    assert_eq!(s.probation.unwrap().version, "0.20.0");
}

#[test]
fn only_newer_tags_of_ours_are_candidates_newest_first() {
    let tagged = |tag: &str| ApiRelease {
        tag_name: tag.into(),
        draft: false,
        prerelease: false,
        assets: Vec::new(),
    };
    let running = semver::Version::parse("0.18.0").unwrap();
    let tags = |c: Vec<(semver::Version, ApiRelease)>| -> Vec<String> {
        c.into_iter().map(|(v, _)| v.to_string()).collect()
    };
    let draft = ApiRelease {
        draft: true,
        ..tagged("agent-v0.20.0")
    };
    let pre = ApiRelease {
        prerelease: true,
        ..tagged("agent-v0.21.0")
    };
    let all = || {
        vec![
            tagged("agent-v0.19.0"),
            tagged("agent-v0.18.0"),
            tagged("agent-v0.19.1"),
            tagged("v0.30.0"),
            tagged("agent-vnope"),
        ]
    };
    assert_eq!(
        tags(candidates(
            all().into_iter().chain([draft, pre]).collect(),
            &running,
            None
        )),
        ["0.19.1", "0.19.0"]
    );
    let refused = semver::Version::parse("0.19.1").unwrap();
    assert_eq!(
        tags(candidates(all(), &running, Some(&refused))),
        ["0.19.0"]
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_roll_back_puts_the_old_binaries_back_and_keeps_the_bad_ones_aside() {
    let dir = std::env::temp_dir().join(format!("daedalus-rollback-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let service = ASSETS[0].2;
    // Nothing to go back to: refused, nothing moved.
    std::fs::write(dir.join(service), "new").unwrap();
    assert!(roll_back_in(&dir).is_err());
    assert_eq!(std::fs::read_to_string(dir.join(service)).unwrap(), "new");
    for (_, _, local) in ASSETS {
        std::fs::write(dir.join(local), "new").unwrap();
        std::fs::write(dir.join(format!("{local}.old")), "old").unwrap();
    }
    // A `.bad` from an earlier rollback is replaced.
    std::fs::write(dir.join(format!("{service}.bad")), "older bad").unwrap();
    roll_back_in(&dir).unwrap();
    for (_, _, local) in ASSETS {
        assert_eq!(std::fs::read_to_string(dir.join(local)).unwrap(), "old");
        assert_eq!(
            std::fs::read_to_string(dir.join(format!("{local}.bad"))).unwrap(),
            "new"
        );
        assert!(!dir.join(format!("{local}.old")).exists());
    }
    retire_in(&dir);
    for (_, _, local) in ASSETS {
        assert!(dir.join(local).exists());
        assert!(!dir.join(format!("{local}.bad")).exists());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The other process of the test below: a swap or a roll back in the folder it
/// is told, until the cut.
#[cfg(not(target_os = "macos"))]
#[test]
#[ignore = "started by the test below"]
fn replaces_until_cut() {
    let dir = std::path::PathBuf::from(std::env::var("UPDATE_CUT_DIR").unwrap());
    let at = std::env::var("UPDATE_CUT_AT").unwrap().parse().unwrap();
    crate::util::CUT_AT.store(at, std::sync::atomic::Ordering::Relaxed);
    if std::env::var("UPDATE_CUT_WHAT").unwrap() == "back" {
        roll_back_in(&dir).unwrap();
    } else {
        swap_in(&staged_in(&dir)).unwrap();
    }
    println!("@whole");
}

/// Every file of a release in `dir`, the new ones waiting beside them.
#[cfg(not(target_os = "macos"))]
fn staged_in(dir: &Path) -> Staged {
    let both = |(_, _, local): &(&str, &str, &str)| {
        let target = dir.join(local);
        let new = suffixed(&target, "new");
        (target, new)
    };
    Staged {
        files: ASSETS.iter().chain(OPTIONAL_ASSETS).map(both).collect(),
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_power_cut_at_any_step_of_an_update_leaves_a_service_to_start() {
    let dir = std::env::temp_dir().join(format!("daedalus-swap-cut-{}", std::process::id()));
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default();
    let service = ASSETS[0].2;
    let all: Vec<&str> = ASSETS
        .iter()
        .chain(OPTIONAL_ASSETS)
        .map(|(_, _, local)| *local)
        .collect();
    let run = |what: &str, at: usize| {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "--nocapture"])
            .arg("node::update::tests::replaces_until_cut")
            .env("UPDATE_CUT_DIR", &dir)
            .env("UPDATE_CUT_WHAT", what)
            .env("UPDATE_CUT_AT", at.to_string())
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).contains("@whole")
    };
    for (what, before, after) in [("in", "old", "new"), ("back", "new", "old")] {
        let mut cuts = 0;
        for at in 1.. {
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            for name in &all {
                std::fs::write(dir.join(name), before).unwrap();
                let waits = if what == "in" { "new" } else { "old" };
                std::fs::write(dir.join(format!("{name}.{waits}")), after).unwrap();
            }
            if run(what, at) {
                break;
            }
            cuts += 1;
            // Always one to start; the new one only when everything is.
            let runs = read(service);
            assert!(
                runs == before || runs == after,
                "{what}, cut {at}: {runs:?}"
            );
            if runs == after {
                assert!(all.iter().all(|n| read(n) == after), "{what}, cut {at}");
            }
            // And whoever starts there can finish it.
            if runs == before {
                if what == "in" {
                    for name in &all {
                        std::fs::write(dir.join(format!("{name}.new")), after).unwrap();
                    }
                }
                assert!(run(what, 0), "{what}, after cut {at}");
            }
            assert!(all.iter().all(|n| read(n) == after), "{what}, cut {at}");
        }
        assert_eq!(cuts, 2 * all.len(), "{what}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn a_probation_run_proves_itself_by_its_page_and_a_report_when_someone_is_there() {
    let s = Duration::from_secs;
    let asked = std::cell::Cell::new(false);
    let present = || {
        asked.set(true);
        true
    };
    // Not yet up long enough: wait, and nobody is asked.
    assert_eq!(judge_proof(Some(s(60)), s(60), present, true), Proof::Wait);
    assert!(!asked.get());
    // Up, and the tray reported.
    assert!(matches!(
        judge_proof(Some(s(120)), s(125), || true, true),
        Proof::Proven(r) if r.contains("reported")
    ));
    // Up, nobody logged on: uptime alone.
    assert!(matches!(
        judge_proof(Some(s(120)), s(125), || false, false),
        Proof::Proven(r) if r.contains("nobody")
    ));
    // Up, someone there, no report: wait, then the run failed.
    assert_eq!(
        judge_proof(Some(s(200)), s(200), || true, false),
        Proof::Wait
    );
    assert!(matches!(
        judge_proof(Some(s(300)), REPORT_WINDOW, || true, false),
        Proof::Failed(w) if w.contains("no tray")
    ));
    // A page that never came up fails at the window too.
    assert!(matches!(
        judge_proof(None, REPORT_WINDOW, || false, false),
        Proof::Failed(w) if w.contains("never")
    ));
}

/// A Mac's update is the app bundle: one asset, the `.app.zip`, whatever
/// else the release carries (the disk image, other targets' binaries); a
/// release of the old form — bare binaries for this target — is not one.
#[cfg(target_os = "macos")]
#[test]
fn a_mac_updates_to_the_bundle_and_ignores_the_disk_image() {
    let running = semver::Version::parse("0.23.1").unwrap();
    let offer = |m: &Manifest| assets_of(m, &listed(m), &running, &Want::Newest, None, |_| true);
    let b = bundled("0.24.0", false);
    let (v, got) = offer(&b).unwrap();
    assert_eq!(v.to_string(), "0.24.0");
    assert_eq!(got.len(), 1);
    assert!(got[0]
        .url
        .ends_with("daedalus-agent-universal-apple-darwin.app.zip"));
    assert_eq!(got[0].size, 1234);
    let old = Manifest {
        assets: [
            ("service", "daedalus-agent-universal-apple-darwin"),
            ("tray", "daedalus-agent-tray-universal-apple-darwin"),
        ]
        .map(|(role, name)| ManifestAsset {
            target: "universal-apple-darwin".into(),
            role: role.into(),
            name: name.into(),
            sha256: "ab".repeat(32),
            size: 5,
        })
        .into(),
        ..b.clone()
    };
    assert!(offer(&old).is_err());
}

/// A state store in a scratch file, and the state as that file holds it.
fn scratch_store(name: &str) -> (crate::core::state::StateStore, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("daedalus-install-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("state.json");
    (
        crate::core::state::StateStore::at(path.clone(), crate::core::state::State::default()),
        path,
    )
}

fn on_disk(path: &std::path::Path) -> crate::core::state::State {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

/// The one install the service and `update --apply` share: the probation
/// on disk before anything is swapped, and undone — on disk too — when the
/// swap fails or the binary in place says another version, which is then
/// recorded as rolled back.
#[test]
fn an_install_records_its_probation_first_and_undoes_it_on_disk() {
    let v = semver::Version::new(9, 9, 9);
    let ok = |swapped: bool| -> anyhow::Result<()> {
        if swapped {
            Ok(())
        } else {
            anyhow::bail!("the swap failed")
        }
    };

    // It holds: on probation, from this version.
    let (store, path) = scratch_store("ok");
    let rolled = std::cell::Cell::new(false);
    install_staged(
        &v,
        &store,
        "t",
        Binaries {
            swap_in: || {
                // The probation is on disk before anything is replaced.
                assert_eq!(on_disk(&path).probation.unwrap().version, "9.9.9");
                ok(true)
            },
            installed_version: || Ok(v.clone()),
            roll_back: || {
                rolled.set(true);
                Ok(())
            },
        },
    )
    .unwrap();
    let s = on_disk(&path);
    assert_eq!(s.probation.unwrap().from, crate::VERSION);
    assert_eq!(s.updated_from.as_deref(), Some(crate::VERSION));
    assert!(s.rolled_back.is_none() && !rolled.get());

    // The swap fails: no probation left on disk, nothing rolled back.
    let (store, path) = scratch_store("swap");
    let e = install_staged(
        &v,
        &store,
        "t",
        Binaries {
            swap_in: || ok(false),
            installed_version: || Ok(v.clone()),
            roll_back: || panic!("nothing was swapped"),
        },
    )
    .unwrap_err();
    assert!(e.to_string().contains("the swap failed"), "{e}");
    let s = on_disk(&path);
    assert!(s.probation.is_none() && s.rolled_back.is_none());

    // Another version in place: rolled back, the probation cleared, and
    // the version refused from then on.
    let (store, path) = scratch_store("mismatch");
    let rolled = std::cell::Cell::new(false);
    let e = install_staged(
        &v,
        &store,
        "t",
        Binaries {
            swap_in: || ok(true),
            installed_version: || Ok(semver::Version::new(1, 0, 0)),
            roll_back: || {
                rolled.set(true);
                Ok(())
            },
        },
    )
    .unwrap_err();
    assert!(rolled.get());
    assert!(e.to_string().contains("says 1.0.0, not 9.9.9"), "{e}");
    let s = on_disk(&path);
    assert!(s.probation.is_none());
    assert_eq!(s.rolled_back.unwrap().version, "9.9.9");

    // The probation cannot be recorded: nothing is swapped.
    let (store, path) = scratch_store("unrecorded");
    std::fs::create_dir_all(&path).unwrap();
    let e = install_staged(
        &v,
        &store,
        "t",
        Binaries {
            swap_in: || panic!("nothing may be replaced"),
            installed_version: || Ok(v.clone()),
            roll_back: || panic!("nothing was swapped"),
        },
    )
    .unwrap_err();
    assert!(e.to_string().contains("nothing was replaced"), "{e}");
}

/// The card's proof for the box's apply (wave 6.3.8): absent, equal, newer,
/// older — and what an apply may not name.
#[test]
fn an_apply_installs_only_a_newer_release_and_never_downgrades() {
    let v = |s: &str| semver::Version::parse(s).unwrap();
    let running = v("0.40.0");
    // Absent: nothing installed; the newest is only kept ready.
    assert_eq!(asked_of(None, &running), Ok(None));
    // This agent's version: held there, newer releases included.
    assert_eq!(asked_of(Some("0.40.0"), &running), Ok(None));
    // Newer: exactly it.
    assert_eq!(asked_of(Some("0.40.1"), &running), Ok(Some(v("0.40.1"))));
    assert_eq!(asked_of(Some(" 0.41.0 "), &running), Ok(Some(v("0.41.0"))));
    // Older: the machine was updated on its own; never a downgrade.
    assert_eq!(asked_of(Some("0.39.4"), &running), Ok(None));
    // Below the first release that reads the key: it would swing back.
    let below = asked_of(Some("0.38.2"), &v("0.38.0")).unwrap_err();
    assert!(below.contains("0.39.0"), "{below}");
    // Not a release's version.
    for bad in [
        "agent-v0.40.0",
        "v0.40.0",
        "0.40",
        "latest",
        "",
        "0.40.1-rc.1",
        "0.40.1+g1",
    ] {
        assert!(asked_of(Some(bad), &running).is_err(), "{bad}");
    }
    // The floor is never above the release that carries it.
    assert!(PIN_FLOOR <= running_version());
}

/// What is kept ready: the newest, once; dropped when nothing is newer, when
/// the machine only reports, or while a version is on probation.
#[test]
fn the_newest_is_kept_once_and_dropped_when_it_may_not_be() {
    let v = |s: &str| semver::Version::parse(s).unwrap();
    let (a, b) = (v("0.40.1"), v("0.41.0"));
    assert_eq!(keeping(None, None, true), Keeping::Stay);
    assert_eq!(keeping(None, Some(&a), true), Keeping::Keep);
    assert_eq!(keeping(Some(&a), Some(&a), true), Keeping::Stay);
    assert_eq!(keeping(Some(&a), Some(&b), true), Keeping::Keep);
    assert_eq!(keeping(Some(&a), None, true), Keeping::Drop);
    // `updates = "report"`, or a version on probation: nothing fetched,
    // and nothing held.
    assert_eq!(keeping(None, Some(&a), false), Keeping::Stay);
    assert_eq!(keeping(Some(&a), Some(&a), false), Keeping::Drop);
    assert_eq!(keeping(Some(&a), Some(&b), false), Keeping::Drop);
}

/// The status line says what is ready and what the box makes of it.
#[test]
fn the_status_line_says_what_is_ready_and_what_the_box_applies() {
    let v = |s: &str| semver::Version::parse(s).unwrap();
    let ready = v("0.41.0");
    let mut names = State::default();
    assert_eq!(update_line(&Ok(None), None, &names), "up to date");
    assert_eq!(
        update_line(&Ok(None), Some(&ready), &names),
        "0.41.0 ready to install"
    );
    assert_eq!(
        update_line(&Ok(Some(v("0.41.0"))), Some(&ready), &names),
        "installing 0.41.0"
    );
    let refused = update_line(&Err("0.39.4 is older".into()), None, &names);
    assert!(
        refused.starts_with("the version your home asks for is refused: 0.39.4 is older"),
        "{refused}"
    );
    // A release that says what people call it is called that.
    names.name_release("0.41.0", Some("0.6"));
    assert_eq!(
        update_line(&Ok(None), Some(&ready), &names),
        "0.6 ready to install"
    );
}

#[test]
fn an_apply_installs_exactly_its_release_and_never_an_older_one() {
    let running = semver::Version::parse("0.40.0").unwrap();
    let pinned = |s: &str| Want::Pinned(semver::Version::parse(s).unwrap());
    let offer = |m: &Manifest, want: &Want| {
        assets_of(m, &listed(m), &running, want, None, |_| false).map(|(v, _)| v.to_string())
    };
    let newer = manifest("0.41.0", false, b"bin");
    let newest = manifest("0.42.0", false, b"bin");
    let older = manifest("0.39.0", false, b"bin");
    let same = manifest("0.40.0", false, b"bin");
    // The newest kept ready: the newest newer, never an older one.
    assert_eq!(offer(&newest, &Want::Newest).unwrap(), "0.42.0");
    assert!(offer(&older, &Want::Newest).is_err());
    // Applied: exactly it; one past it is refused.
    assert_eq!(offer(&newer, &pinned("0.41.0")).unwrap(), "0.41.0");
    assert!(offer(&newest, &pinned("0.41.0")).is_err());
    // Older: refused even when the box names it.
    let down = offer(&older, &pinned("0.39.0")).unwrap_err();
    assert!(format!("{down:#}").contains("never downgrades"), "{down:#}");
    assert!(offer(&newer, &pinned("0.39.0")).is_err());
    // Equal: nothing, whatever is newer.
    assert!(offer(&same, &pinned("0.40.0")).is_err());
    assert!(offer(&newest, &pinned("0.40.0")).is_err());
    // Rolled back from: refused, applied or not.
    let refused = semver::Version::parse("0.41.0").unwrap();
    assert!(assets_of(
        &newer,
        &listed(&newer),
        &running,
        &pinned("0.41.0"),
        Some(&refused),
        |_| false
    )
    .is_err());
}

#[test]
fn a_pinned_release_is_taken_only_signed_and_published() {
    let key = SigningKey::from_bytes(&[7; 32]);
    let stranger = SigningKey::from_bytes(&[9; 32]);
    let keys = [key.verifying_key()];
    let running = semver::Version::parse("0.40.0").unwrap();
    let want = Want::Pinned(semver::Version::parse("0.41.0").unwrap());
    let m = manifest("0.41.0", false, b"bin");
    let body = serde_json::to_vec(&serde_json::json!({
        "product": m.product,
        "version": m.version,
        "tag": m.tag,
        "assets": m.assets.iter().map(|a| serde_json::json!({
            "target": a.target, "role": a.role, "name": a.name,
            "sha256": a.sha256, "size": a.size,
        })).collect::<Vec<_>>(),
    }))
    .unwrap();
    let take = |r: &ApiRelease, sig: &[u8]| {
        verified(r, &body, sig, &keys, &running, &want, None, |_| false).map(|(v, _)| v)
    };
    // Signed with a listed key: taken.
    assert_eq!(
        take(&listed(&m), &signed(&key, &body)).unwrap().to_string(),
        "0.41.0"
    );
    // Unsigned, signed by a key not compiled in, or over other bytes.
    assert!(take(&listed(&m), &[0u8; 64]).is_err());
    assert!(take(&listed(&m), &signed(&stranger, &body)).is_err());
    assert!(take(&listed(&m), &signed(&key, b"{}")).is_err());
    // A draft or a prerelease under the pinned tag: not published.
    let draft = ApiRelease {
        draft: true,
        ..listed(&m)
    };
    assert!(take(&draft, &signed(&key, &body)).is_err());
    let pre = ApiRelease {
        prerelease: true,
        ..listed(&m)
    };
    assert!(take(&pre, &signed(&key, &body)).is_err());
}

/// Once a day; sooner only when the last look could not do what it was to do.
#[test]
fn the_feed_is_asked_once_a_day() {
    let hours = |l| next_look(l).as_secs_f64() / 3600.0;
    assert_eq!(hours(Looked::Done), 24.0);
    assert_eq!(hours(Looked::Failed), 1.0);
    assert!(hours(Looked::Waits) < 1.0);
}

/// `about.json` is read only as the manifest signed for it, about the build it
/// comes with, and a manifest that lists it is still the manifest it was.
#[test]
fn a_release_says_what_people_call_it() {
    use sha2::Digest;
    let running = semver::Version::parse("0.46.0").unwrap();
    let build = semver::Version::parse("0.47.0").unwrap();
    let about = |text: &str| {
        let mut m = manifest("0.47.0", false, b"bin");
        m.assets.push(ManifestAsset {
            target: "any".into(),
            role: ROLE_ABOUT.into(),
            name: "about.json".into(),
            sha256: hex::encode(sha2::Sha256::digest(text)),
            size: text.len() as u64,
        });
        let (v, files) = assets_of(&m, &listed(&m), &running, &Want::Newest, None, |_| false)
            .expect("still a release to install");
        assert_eq!(v, build);
        assert!(files.iter().all(|a| a.local_name != "about.json"));
        let body = serde_json::to_vec(&serde_json::json!({
            "product": m.product, "version": m.version, "tag": m.tag,
            "assets": m.assets.iter().map(|a| serde_json::json!({
                "target": a.target, "role": a.role, "name": a.name,
                "sha256": a.sha256, "size": a.size,
            })).collect::<Vec<_>>(),
        }))
        .unwrap();
        about_of(&body, &listed(&m)).expect("listed")
    };
    let good = r#"{"release":"0.6","build":"0.47.0","later":"unknown"}"#;
    assert_eq!(
        name_in(good.as_bytes(), &about(good), &build).unwrap(),
        "0.6"
    );
    // Other bytes than the ones signed for.
    let other = good.replace("0.6", "9.9");
    assert!(name_in(other.as_bytes(), &about(good), &build).is_err());
    // Another build's, and names that are not numbers.
    for bad in [
        r#"{"release":"0.6","build":"0.48.0"}"#,
        r#"{"release":"six","build":"0.47.0"}"#,
        r#"{"release":"6","build":"0.47.0"}"#,
        r#"{"release":"0.6.","build":"0.47.0"}"#,
        "{}",
    ] {
        assert!(
            name_in(bad.as_bytes(), &about(bad), &build).is_err(),
            "{bad}"
        );
    }
    // A release from before names lists none.
    let old = manifest("0.46.0", false, b"bin");
    assert!(old.assets.iter().all(|a| a.role != ROLE_ABOUT));
}

/// The names kept are those of the builds the state still speaks of.
#[test]
fn a_build_is_called_by_its_release_while_it_is_spoken_of() {
    let mut s = State {
        updated_from: Some("0.45.0".into()),
        ..State::default()
    };
    s.name_release("0.45.0", Some("0.4"));
    s.name_release("9.1.0", Some("9.1"));
    assert_eq!(s.called("0.45.0"), "0.4");
    assert_eq!(s.called("9.1.0+abc"), "9.1");
    // Unnamed: the build number.
    assert_eq!(s.called("9.2.0"), "9.2.0");
    s.name_release("9.2.0", None);
    assert_eq!(s.called("9.1.0"), "9.1.0", "no longer spoken of");
    assert_eq!(s.called("0.45.0"), "0.4");
}
