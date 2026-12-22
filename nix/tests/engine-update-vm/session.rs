//! VM only. Exercise real controller-store APIs against synthetic sessions.
//! The control session must survive too: an empty replacement is not recovery.
use daedalus_store::{people::Timing, Store};
use sha2::{Digest, Sha256};
use std::path::Path;

/// call.py's browser cookie; the store holds its digest.
const OWNER: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

fn main() -> anyhow::Result<()> {
    let mut db = Store::open(Path::new("/var/lib/engine-vm/core.sqlite"))?;
    let timing = Timing {
        max: 86400,
        idle: 3600,
        touch: 10,
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs() as i64;
    let control: [u8; 32] = Sha256::digest(OWNER).into();
    let case: u8 = std::env::args()
        .nth(2)
        .unwrap_or_default()
        .parse()
        .unwrap_or(0);
    let test = [case; 32];
    match std::env::args().nth(1).as_deref() {
        Some("seed") => {
            db.people_enable()?;
            assert!(db.setup_code_mint(&[4; 32], now, 60)?);
            db.setup_first_owner(
                &[4; 32],
                "fixture",
                "$argon2id$disabled",
                &control,
                now,
                timing,
            )?;
        }
        Some("open") => {
            let owner = db.session_check(&control, now, timing)?.unwrap().person;
            assert!(db.session_open(owner.id, &test, now, timing)?);
            assert!(db.session_check(&test, now, timing)?.is_some());
        }
        Some("revoke") => assert!(db.session_revoke(&test, now, "fixture")?),
        Some("check") => {
            assert!(db.session_check(&control, now, timing)?.is_some());
            for n in 1..=case {
                assert!(db.session_check(&[n; 32], now, timing)?.is_none());
            }
        }
        Some("owner") => {
            let owner = db.updates_owner()?.map(|o| format!("{:?}", o.executor));
            println!("{}", owner.unwrap_or_default().to_lowercase());
        }
        // No controller session of ours: a run in flight reads uncertain.
        Some("runs") => {
            let runs: Vec<String> = db
                .update_runs("", 0, 100)?
                .iter()
                .map(|r| {
                    let state = format!("{:?}", r.state).to_lowercase();
                    format!(r#"{{"id":{},"state":"{state}","operation":"{}"}}"#, r.id, r.operation)
                })
                .collect();
            println!("[{}]", runs.join(","));
        }
        _ => anyhow::bail!("expected seed, open, revoke, check, owner or runs"),
    }
    Ok(())
}
