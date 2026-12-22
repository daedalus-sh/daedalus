//! `daedalus-agent access repair <step>`: the way back when the enrollment
//! witness and the controller's store disagree, and the controller therefore
//! will not start. Run on the host by `daedalus-access-repair`
//! (nix/stacks/daedalus/host/access-repair.sh) with the controller stopped,
//! never from a web or RPC method. Each step can be repeated after a crash.
//!
//! - `check`: succeeds when nothing is wrong; otherwise says what is.
//! - `list`: every person, machine and phone the store lets in, by name.
//! - `record`: a new host record on stdout, for root to install, when the
//!   disk that held the last one is gone. It carries on the site and the
//!   recovery generation the store was bound to; its epoch is new.
//! - `seal`: binds the store to the host's record, ends every session,
//!   unspent invitation and one-time code, and writes one fresh stamp on
//!   both sides (daedalus-store, witness/repair.rs).
//!
//! What was revoked after an older store was written is nowhere on record,
//! so `list` shows what stands and since when; the operator revokes again.
use super::authority::{self, Authority};
use anyhow::{bail, ensure, Context, Result};
use daedalus_store::{
    ownership::{witness::repair::Standing, Executor},
    Store,
};
use std::{env, fmt::Write, fs::File, os::unix::fs::MetadataExt, path::PathBuf};

pub fn run(step: &str) -> Result<()> {
    let file = env::var_os("DAEDALUS_CONTROLLER_STORE")
        .map(PathBuf::from)
        .context("DAEDALUS_CONTROLLER_STORE names the controller's store")?;
    let meta = file
        .symlink_metadata()
        .with_context(|| format!("no store at {}: restore it first", file.display()))?;
    ensure!(
        meta.is_file() && meta.uid() == std::fs::metadata("/proc/self")?.uid(),
        "the store is not this user's own file"
    );
    let (root, witness, generation) =
        authority::binding()?.context("this host's enrollment is not the controller's")?;
    let mut store = Store::open(&file)?;
    if step == "list" {
        print!("{}", listing(&store.standing_rights()?));
        return Ok(());
    }
    let identity = authority::identity().context("the controller's own key")?;
    if step == "record" {
        let (epoch, site) = store.enrollment_origin()?;
        // `enrollment-v1-<recovery generation>-<checksum>` (authority.rs).
        let last: i64 = epoch
            .strip_prefix("enrollment-v1-")
            .and_then(|e| e.split_once('-'))
            .and_then(|(n, _)| n.parse().ok())
            .context("the store is bound to no host record")?;
        print!("{}", authority::new_record(&identity, last + 1, site)?);
        return Ok(());
    }
    if step == "seal" {
        // The controller holds this lock for as long as it runs.
        File::open(&root)?
            .try_lock()
            .context("the controller still runs: stop it first")?;
    }
    let host = Authority::load(&root, &identity).context("the host's enrollment record")?;
    let fence = host.fence(Executor::Rust, generation);
    match step {
        "check" => store.with_current_sessions(&witness, fence, |_| Ok(())),
        "seal" => store.repair_enrollment_witness(
            &witness,
            fence,
            &host.site,
            &identity.public_key().to_bytes(),
            now()?,
        ),
        _ => bail!("usage: daedalus-agent access repair check|list|record|seal"),
    }
}

fn now() -> Result<i64> {
    Ok(std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs() as i64)
}

/// The names a restored store lets in, for a terminal. A machine names
/// itself, so nothing it wrote may move the cursor.
fn listing(s: &Standing) -> String {
    let date = |at: i64| {
        chrono::DateTime::from_timestamp(at, 0).map_or_else(
            || "?".into(),
            |d| d.format("%Y-%m-%d %H:%M UTC").to_string(),
        )
    };
    let plain = |s: &str| s.replace(|c: char| c.is_control(), "?");
    let mut out = match s.as_of {
        Some(at) => format!(
            "The last change to people or access this database knows of: {}.\n\
             Anything removed or reduced after that is listed below as it was before,\n\
             and works again until you remove it again.\n",
            date(at)
        ),
        None => String::new(),
    };
    out.push_str("\nPeople\n");
    for p in &s.people {
        let off = if p.disabled { ", disabled" } else { "" };
        let _ = writeln!(out, "  {} ({}{off})", plain(&p.username), p.role.name());
    }
    for (title, phones) in [("Machines", false), ("Phones", true)] {
        let _ = writeln!(out, "\n{title}");
        let empty = out.len();
        for (name, os, state) in &s.machines {
            if matches!(os.as_str(), "ios" | "ipados") == phones {
                let _ = writeln!(out, "  {} ({}, {})", plain(name), plain(os), plain(state));
            }
        }
        for (person, phone, since) in &s.enrollments {
            if *phone == phones {
                let kind = if phones { "a phone" } else { "a machine" };
                let _ = writeln!(
                    out,
                    "  {kind} of {}, enrolled {}",
                    plain(person),
                    date(*since)
                );
            }
        }
        if out.len() == empty {
            out.push_str("  none\n");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_store::people::{Person, Role};

    #[test]
    fn the_listing_names_everyone_and_when_it_is_from() {
        let person = |id, username: &str, role, disabled| Person {
            id,
            username: username.into(),
            role,
            disabled,
        };
        let shown = listing(&Standing {
            as_of: Some(0),
            people: vec![
                person(1, "ana", Role::Owner, false),
                person(2, "ben", Role::Member, true),
            ],
            machines: vec![
                ("pc\x1b[2J".into(), "windows".into(), "approved".into()),
                ("pocket".into(), "ios".into(), "revoked".into()),
            ],
            enrollments: vec![("ana".into(), true, 60)],
        });
        let bare = listing(&Standing {
            as_of: None,
            people: vec![],
            machines: vec![],
            enrollments: vec![],
        });
        assert!(bare.ends_with("\nMachines\n  none\n\nPhones\n  none\n"));
        assert!(shown.starts_with("The last change"));
        assert!(shown.contains("1970-01-01 00:00 UTC"));
        assert!(shown.ends_with(
            "\nPeople\n  ana (owner)\n  ben (member, disabled)\n\
             \nMachines\n  pc?[2J (windows, approved)\n\
             \nPhones\n  pocket (ios, revoked)\n  a phone of ana, enrolled 1970-01-01 00:01 UTC\n"
        ));
    }
}
