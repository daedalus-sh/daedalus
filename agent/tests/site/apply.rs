//! A bounded contract for three changes. No operation touches a live target.
use super::{Inventory, HOST, PC};
use anyhow::{ensure, Result};

#[derive(Clone, Debug, PartialEq)]
struct Target<'a> {
    id: &'a str,
    generation: u64,
    policy: u64,
    allowed: bool,
    guarantees: &'a [&'a str],
}

#[derive(Debug, PartialEq)]
enum Effect {
    Commit,
    Deliver(u64),
    ProbeConsumer,
    Evaluate,
    Build,
    ActivateGuarded,
    VerifyService,
}

#[derive(Debug)]
struct Plan<'a> {
    base: &'a str,
    target: Target<'a>,
    effects: Vec<Effect>,
    candidate: String,
}

enum Change<'a> {
    Rename(&'a str),
    Assign {
        alias: &'a str,
        expected: u64,
    },
    Service {
        owner: &'a str,
        needs: &'a [&'a str],
    },
}

fn preview<'a>(
    base: &'a str,
    mut site: Inventory,
    target: Target<'a>,
    change: Change,
) -> Result<Plan<'a>> {
    use Effect::*;
    // The owner can edit a site label even if the Node refuses work.
    if !matches!(change, Change::Rename(_)) {
        ensure!(target.allowed, "target refused");
    }
    let node = site
        .nodes
        .get_mut(target.id)
        .ok_or_else(|| anyhow::anyhow!("unknown target"))?;
    let effects = match change {
        Change::Rename(name) => {
            ensure!(!name.trim().is_empty(), "missing name");
            node.name = name.into();
            vec![Commit]
        }
        Change::Assign { alias, expected } => {
            let binding = site
                .bindings
                .get_mut(alias)
                .ok_or_else(|| anyhow::anyhow!("unknown alias"))?;
            ensure!(binding.revision == expected, "stale assignment");
            ensure!(target.guarantees.contains(&"model"), "missing model");
            binding.machine = target.id.into();
            binding.revision = expected
                .checked_add(1)
                .ok_or_else(|| anyhow::anyhow!("revision overflow"))?;
            vec![Commit, Deliver(binding.revision), ProbeConsumer]
        }
        Change::Service { owner, needs } => {
            ensure!(target.id == owner, "wrong service owner");
            for need in needs.iter().chain([&"nixos"]) {
                ensure!(
                    target.guarantees.contains(need),
                    "{} lacks {need}",
                    target.id
                );
            }
            vec![Evaluate, Build, Commit, ActivateGuarded, VerifyService]
        }
    };
    Ok(Plan {
        base,
        target,
        effects,
        candidate: site.json(),
    })
}

#[derive(Default)]
struct Fake {
    calls: Vec<Effect>,
    interrupt_after: Option<usize>,
}

impl Fake {
    fn execute(&mut self, plan: Plan<'_>, head: &str, current: &Target<'_>) -> Result<()> {
        ensure!(
            plan.base == head && (plan.effects == [Effect::Commit] || &plan.target == current),
            "stale preview"
        );
        for effect in plan.effects {
            self.calls.push(effect);
            ensure!(
                self.interrupt_after != Some(self.calls.len()),
                "interrupted"
            );
        }
        Ok(())
    }
}

fn host() -> Inventory {
    Inventory::read(Some(HOST), &["server", "pc-a"]).unwrap()
}
fn pc() -> Target<'static> {
    Target {
        id: "pc-a",
        generation: 1,
        policy: 3,
        allowed: true,
        guarantees: &["model"],
    }
}

#[test]
fn metadata_needs_only_git() {
    let refused = Target {
        allowed: false,
        ..pc()
    };
    let plan = preview("base", host(), refused, Change::Rename("Office")).unwrap();
    assert_eq!(plan.effects, [Effect::Commit]);
    let after = Inventory::read(Some(&plan.candidate), &["server", "pc-a"]).unwrap();
    assert_eq!(after.nodes["pc-a"].name, "Office");
    assert_eq!(after.bindings, host().bindings);
    Fake::default().execute(plan, "base", &pc()).unwrap();
}

#[test]
fn system_effects_are_local_and_require_every_guarantee() {
    use Effect::*;
    let full = Target {
        id: "server",
        guarantees: &["nixos", "sign-in", "storage", "isolation"],
        ..pc()
    };
    let change = || Change::Service {
        owner: "server",
        needs: &["sign-in", "storage", "isolation"],
    };
    let mut fake = Fake::default();
    assert!(preview("base", host(), pc(), change()).is_err());
    for missing in full.guarantees {
        let supported: Vec<_> = full
            .guarantees
            .iter()
            .copied()
            .filter(|g| g != missing)
            .collect();
        let limited = Target {
            guarantees: &supported,
            ..full.clone()
        };
        let error = preview("base", host(), limited, change()).unwrap_err();
        assert_eq!(error.to_string(), format!("server lacks {missing}"));
    }
    assert!(fake.calls.is_empty());
    fake.execute(
        preview("base", host(), full.clone(), change()).unwrap(),
        "base",
        &full,
    )
    .unwrap();
    assert_eq!(
        fake.calls,
        [Evaluate, Build, Commit, ActivateGuarded, VerifyService]
    );
}

fn assign(expected: u64) -> Change<'static> {
    Change::Assign {
        alias: "personal-chat",
        expected,
    }
}

#[test]
fn changes_after_preview_invalidate_all_effects() {
    let mut fake = Fake::default();
    for (head, target) in [
        ("new", pc()),
        (
            "base",
            Target {
                generation: 2,
                ..pc()
            },
        ),
        ("base", Target { policy: 4, ..pc() }),
        (
            "base",
            Target {
                allowed: false,
                ..pc()
            },
        ),
        (
            "base",
            Target {
                id: "other",
                ..pc()
            },
        ),
        (
            "base",
            Target {
                guarantees: &[],
                ..pc()
            },
        ),
    ] {
        let plan = preview("base", host(), pc(), assign(7)).unwrap();
        assert!(fake.execute(plan, head, &target).is_err());
    }
    assert!(fake.calls.is_empty());
}

#[test]
fn undo_reuses_the_selection_but_never_its_old_revision() {
    let other = Target {
        id: "server",
        ..pc()
    };
    let moved = preview("base", host(), other, assign(7)).unwrap();
    let current = || Inventory::read(Some(&moved.candidate), &["server", "pc-a"]).unwrap();
    assert_eq!(current().bindings["personal-chat"].machine, "server");
    assert!(preview("next", current(), pc(), assign(7)).is_err());
    assert!(preview(
        "next",
        current(),
        Target {
            allowed: false,
            ..pc()
        },
        assign(8)
    )
    .is_err());
    let restored = preview("next", current(), pc(), assign(8)).unwrap();
    let result = Inventory::read(Some(&restored.candidate), &["server", "pc-a"]).unwrap();
    assert_eq!(result.bindings["personal-chat"].machine, "pc-a");
    assert_eq!(result.bindings["personal-chat"].revision, 9);
}

// The fake's volatile call log disappears at restart. The Git commit and
// endpoint observations are the durable inputs. Recovery has no dispatcher.
#[derive(Debug, PartialEq)]
enum Status {
    Pending,
    Unverified,
    Active,
    Conflict,
}

fn reconcile(
    committed: &Inventory,
    alias: &str,
    ack: Option<(&str, u64)>,
    consumer: Option<(&str, u64)>,
) -> Status {
    let binding = &committed.bindings[alias];
    let desired = (binding.machine.as_str(), binding.revision);
    match ack {
        None => Status::Pending,
        Some(actual) if actual != desired => Status::Conflict,
        Some(_) if consumer != Some(desired) => Status::Unverified,
        Some(_) => Status::Active,
    }
}

struct Repo(std::path::PathBuf);
impl Repo {
    fn init() -> Self {
        let path = std::env::temp_dir().join(format!(
            "site-{}-{}",
            std::process::id(),
            rand_core::RngCore::next_u64(&mut rand_core::OsRng)
        ));
        std::fs::create_dir(&path).unwrap();
        let repo = Self(path);
        repo.git(&["init", "-q"]);
        repo
    }
    fn git(&self, args: &[&str]) -> String {
        let mut command = std::process::Command::new("git");
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("GIT_") {
                command.env_remove(key);
            }
        }
        let output = command
            .current_dir(&self.0)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.0.join("empty-config"))
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "core.autocrlf=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }
    fn commit(&self, run: &str, json: &str) {
        std::fs::write(self.0.join("nodes.json"), json).unwrap();
        self.git(&["add", "nodes.json"]);
        self.git(&["commit", "-qm", run]);
    }
    fn recover(&self, run: &str) -> Result<Inventory> {
        // Match whole subjects, so run-4 and run-42 never alias.
        let log = self.git(&["log", "--format=%H %s"]);
        let mut matches = log.lines().filter_map(|line| {
            let (id, subject) = line.split_once(' ')?;
            (subject == run).then_some(id)
        });
        let id = matches
            .next()
            .ok_or_else(|| anyhow::anyhow!("missing operation"))?;
        ensure!(matches.next().is_none(), "ambiguous operation");
        ensure!(
            self.git(&["rev-parse", "HEAD"]).trim() == id,
            "superseded operation"
        );
        Inventory::read(
            Some(&self.git(&["show", &format!("{id}:nodes.json")])),
            &["pc-a"],
        )
    }
}
impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn restart_after_commit_or_dispatch_observes_without_replaying() {
    use Status::*;
    let repo = Repo::init();
    repo.commit("init", PC);
    let base = repo.git(&["rev-parse", "HEAD"]);
    let plan = preview(
        &base,
        Inventory::read(Some(PC), &["pc-a"]).unwrap(),
        pc(),
        assign(7),
    )
    .unwrap();
    assert_eq!(
        plan.effects,
        [Effect::Commit, Effect::Deliver(8), Effect::ProbeConsumer]
    );
    repo.commit("run-42", &plan.candidate);
    let mut fake = Fake {
        interrupt_after: Some(2),
        ..Fake::default()
    };
    let lost = fake.execute(plan, &base, &pc()).unwrap_err();
    assert_eq!(lost.to_string(), "interrupted");
    assert_eq!(fake.calls, [Effect::Commit, Effect::Deliver(8)]);
    assert!(repo.recover("run-4").is_err());
    assert!(repo.recover("init").is_err());
    let recovered = repo.recover("run-42").unwrap();
    let current = Some(("pc-a", 8));
    let stale = Some(("pc-a", 7));
    let alias = "personal-chat";
    assert_eq!(reconcile(&recovered, alias, None, None), Pending);
    assert_eq!(reconcile(&recovered, alias, stale, current), Conflict);
    // A healthy management link cannot establish inference readiness.
    assert_eq!(reconcile(&recovered, alias, current, None), Unverified);
    assert_eq!(reconcile(&recovered, alias, current, stale), Unverified);
    assert_eq!(reconcile(&recovered, alias, current, current), Active);
    assert_eq!(fake.calls, [Effect::Commit, Effect::Deliver(8)]);
    assert_eq!(repo.git(&["rev-list", "--count", "HEAD"]).trim(), "2");
    repo.commit("run-42", PC);
    assert!(repo.recover("run-42").is_err());
}
