//! The reboot unit has no request payload. Hold the same lock as the
//! updaters until systemd has accepted the job. Never retry a lost reply.
use super::*;
use crate::controller::root::outcome;
use std::path::Path;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Step {
    ApplyActive,
    Rebuilding,
    Silence,
    Sync,
    Reboot,
}

fn restart(lock: &Path, mut step: impl FnMut(Step) -> Result<bool>) -> Result<Option<String>> {
    if step(Step::ApplyActive)? {
        return Ok(Some("an apply is running — rebooting mid-rebuild would leave a half-applied generation. Wait for it to finish.".into()));
    }
    if step(Step::Rebuilding)? {
        return Ok(Some("a nixos-rebuild is running on the home computer — rebooting mid-switch would leave a half-applied generation. Wait for it to finish.".into()));
    }
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => return Ok(Some(format!("another rebuild holds {} (flake-autoupgrade, or a manual nixos-rebuild) — try again when it finishes", lock.display()))),
        Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
    }
    for action in [Step::Silence, Step::Sync, Step::Reboot] {
        if !step(action)? {
            bail!("planned restart failed at {action:?}");
        }
    }
    Ok(None)
}

pub fn run(args: &[String]) -> Result<()> {
    let [script, lock] = args else {
        bail!("expected the power unit script and rebuild lock")
    };
    let refusal = restart(Path::new(lock), |step| {
        let (program, args, inactive): (&str, &[&str], &[i32]) = match step {
            Step::ApplyActive => (
                "systemctl",
                &["is-active", "--quiet", "daedalus-apply@*.service"],
                &[3, 4],
            ),
            Step::Rebuilding => ("pgrep", &["-f", "nixos-rebuild"], &[1]),
            Step::Silence => (script, &["--quiet-restart"], &[]),
            Step::Sync => ("sync", &[], &[]),
            // Waiting would wait for our own SIGTERM.
            Step::Reboot => ("systemctl", &["--no-block", "reboot"], &[]),
        };
        eprintln!("planned restart: {step:?}");
        match Command::new(program)
            .args(args)
            .stdout(Stdio::null())
            .status()?
            .code()
        {
            Some(0) => Ok(true),
            Some(c) if inactive.contains(&c) => Ok(false),
            _ => bail!("planned restart failed at {step:?}"),
        }
    })?;
    if let Some(reason) = refusal {
        outcome::main(&["refused".into(), reason])
    } else {
        outcome::main(&["done".into(), "rebooting".into()])
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn refuse_busy_or_unobservable_and_hold_through_enqueue() {
        let lock = std::env::temp_dir().join(format!("restart-lock-{}", std::process::id()));
        let file = File::create_new(&lock).unwrap();
        for busy in [Step::ApplyActive, Step::Rebuilding] {
            let mut seen = Vec::new();
            assert!(restart(&lock, |s| {
                seen.push(s);
                Ok(s == busy)
            })
            .unwrap()
            .is_some());
            assert_eq!(seen.last(), Some(&busy));
        }
        assert!(restart(&lock, |_| bail!("no bus")).is_err());
        file.try_lock().unwrap();
        assert!(restart(&lock, |s| {
            assert!(matches!(s, Step::ApplyActive | Step::Rebuilding));
            Ok(false)
        })
        .unwrap()
        .is_some());
        file.unlock().unwrap();
        let mut seen = Vec::new();
        assert_eq!(
            restart(&lock, |s| {
                seen.push(s);
                if matches!(s, Step::ApplyActive | Step::Rebuilding) {
                    return Ok(false);
                }
                assert!(matches!(
                    file.try_lock(),
                    Err(std::fs::TryLockError::WouldBlock)
                ));
                Ok(true)
            })
            .unwrap(),
            None
        );
        assert_eq!(
            seen,
            [
                Step::ApplyActive,
                Step::Rebuilding,
                Step::Silence,
                Step::Sync,
                Step::Reboot
            ]
        );
        file.try_lock().unwrap();
        std::fs::remove_file(lock).unwrap();
    }
}
