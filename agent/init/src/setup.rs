//! The command on a fresh NixOS. Each step looks at what is already there, so
//! a run that stopped is run again: the answers and the recovery key wait in
//! `STATE`, whose presence is what tells "half set up" from "has a site".
use crate::Flags;
use daedalus_init::{nixos, Answers, Files};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    io::{self, IsTerminal, Read, Write},
    net::Ipv4Addr,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

const STATE: &str = "/var/lib/daedalus-init";
/// How long the first start may take: it downloads what it runs.
const FIRST_START: Duration = Duration::from_secs(20 * 60);

type Done<T = ()> = Result<T, String>;

#[derive(Deserialize, Serialize)]
struct Begun {
    answers: Answers,
    uid: u32,
    /// The account is made by the setup, so it has no password yet.
    new_account: bool,
    engine: String,
}

pub fn run(flags: &Flags) -> Done {
    fresh_nixos()?;
    let answers = Path::new(STATE).join("answers.json");
    let begun: Begun = if answers.exists() {
        let begun: Begun = serde_json::from_str(&read(&answers)?)
            .map_err(|e| format!("{}: {e}", answers.display()))?;
        let a = &begun.answers;
        println!(
            "Carrying on with {} at {}, owned by {}.",
            a.name, a.address, a.owner
        );
        begun
    } else {
        nothing_there()?;
        let begun = ask(flags)?;
        let text = serde_json::to_string(&begun).map_err(|e| e.to_string())?;
        write_new(&answers, text.as_bytes(), 0o600)?;
        begun
    };
    step("Making this machine's keys");
    let recovery = Path::new(STATE).join("recovery.txt");
    let machine = nixos::Machine {
        uid: begun.uid,
        engine: begun.engine.clone(),
        machine_key: key(Path::new(nixos::KEY))?,
        recovery_key: key(&recovery)?,
    };
    step("Writing the configuration in /etc/nixos");
    write(&nixos::files(&begun.answers, &machine)?)?;
    secrets(&machine)?;
    commit(&begun.engine)?;
    step("Building the system. This takes a while the first time");
    let system = build(&begun.answers.name)?;
    if !activate(&system, &begun.answers.name)? {
        println!(
            "\nThe new system starts with the next restart. Restart now (reboot),\n\
             then run this same command again to finish."
        );
        return Ok(());
    }
    // The owner's from here on: the app writes in it as them.
    let owner = format!("{}:users", begun.answers.owner);
    run_quiet(Command::new("chown").args(["-R", &owner, nixos::FOLDER]))?;
    step("Starting Daedalus");
    wait_for_the_page(begun.answers.address)?;
    hand_over(&begun, &recovery)
}

fn step(what: &str) {
    println!("\n{what}...");
}

fn read(path: &Path) -> Done<String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes a file that is not there, whole or not at all.
fn write_new(path: &Path, bytes: &[u8], mode: u32) -> Done {
    if path.exists() {
        return Ok(());
    }
    let why = |e: io::Error| format!("{}: {e}", path.display());
    let folder = path.parent().unwrap_or(Path::new("/"));
    fs::DirBuilder::new()
        .recursive(true)
        .mode(if mode == 0o600 { 0o700 } else { 0o755 })
        .create(folder)
        .map_err(why)?;
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".new");
    let new = folder.join(name);
    let _ = fs::remove_file(&new);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&new)
        .map_err(why)?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(why)?;
    fs::rename(&new, path).map_err(why)
}

/// Runs a command that prints its own progress.
fn run_shown(command: &mut Command) -> Done {
    let name = command.get_program().to_string_lossy().into_owned();
    let status = command.status().map_err(|e| format!("{name}: {e}"))?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| "That did not work: what went wrong is above. Nothing is lost. Run this same command again to carry on.".into())
}

/// Runs a command that has something to say only when it fails.
fn run_quiet(command: &mut Command) -> Done<String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let out = command
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{name}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{name} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    String::from_utf8(out.stdout).map_err(|_| format!("{name} answered something unreadable."))
}

fn fresh_nixos() -> Done {
    if !Path::new("/etc/NIXOS").exists() {
        return Err("This sets up a NixOS machine, and this is not one.".into());
    }
    let id = run_quiet(Command::new("id").arg("-u"))?;
    if id.trim() != "0" {
        return Err("Run this with sudo.".into());
    }
    for name in ["configuration.nix", "hardware-configuration.nix"] {
        if !Path::new(nixos::FOLDER).join(name).exists() {
            return Err(format!(
                "/etc/nixos/{name} is missing. Run nixos-generate-config, then this again."
            ));
        }
    }
    Ok(())
}

/// A machine with a configuration of its own, or a key, is not a fresh one.
fn nothing_there() -> Done {
    let folder = Path::new(nixos::FOLDER);
    let ours = [
        "flake.nix",
        "flake.lock",
        ".sops.yaml",
        ".git",
        "site",
        "custom",
        "modules",
    ];
    let found: Vec<String> = ours
        .iter()
        .map(|name| folder.join(name))
        .chain([PathBuf::from(nixos::KEY)])
        .filter(|path| path.exists())
        .map(|path| format!("  {}", path.display()))
        .collect();
    if found.is_empty() {
        return Ok(());
    }
    Err(format!(
        "This machine is already set up. I found:\n{}\nNothing was changed.",
        found.join("\n")
    ))
}

/// One question, until the answer is good. An answer given as an option is
/// not asked for, and a wrong one stops the run.
fn question<T>(flags: &Flags, flag: &str, text: &str, good: impl Fn(&str) -> Done<T>) -> Done<T> {
    if let Some(value) = flags.get(flag) {
        return good(value).map_err(|why| format!("--{flag} {value}: {why}"));
    }
    if !io::stdin().is_terminal() {
        return Err(format!("--{flag} is missing."));
    }
    loop {
        print!("{text}: ");
        io::stdout().flush().map_err(|e| e.to_string())?;
        let mut line = String::new();
        if io::stdin()
            .read_line(&mut line)
            .map_err(|e| e.to_string())?
            == 0
        {
            return Err("Nothing was changed.".into());
        }
        match good(line.trim()) {
            Ok(value) => return Ok(value),
            Err(why) => println!("  {why}"),
        }
    }
}

fn ask(flags: &Flags) -> Done<Begun> {
    let held = addresses()?;
    println!("Three questions, and Daedalus sets this machine up.\n");
    let name = question(flags, "name", "A name for this machine", |s| {
        daedalus_init::name(s).map(|()| s.to_string())
    })?;
    let (address, interface) = question(flags, "address", "Its address on your network", |s| {
        let address: Ipv4Addr = s
            .parse()
            .map_err(|_| "Type an address like 192.0.2.10.".to_string())?;
        daedalus_init::address(address)?;
        let interface = held.iter().find(|(a, _)| *a == address).map(|(_, i)| i);
        interface.map(|i| (address, i.clone())).ok_or_else(|| {
            let has: Vec<_> = held.iter().map(|(a, _)| a.to_string()).collect();
            format!(
                "This machine does not have {address}. It has: {}.",
                has.join(", ")
            )
        })
    })?;
    let accounts = read(Path::new("/etc/passwd"))?;
    let (owner, uid, new_account) = question(flags, "owner", "Your name on this machine", |s| {
        daedalus_init::owner(s)?;
        account(&accounts, s).map(|(uid, new)| (s.to_string(), uid, new))
    })?;
    let timezone = timezone();
    println!("\nThe time zone stays {timezone}.");
    Ok(Begun {
        answers: Answers {
            name,
            address,
            interface: Some(interface),
            owner,
            timezone,
        },
        uid,
        new_account,
        engine: flags
            .get("engine")
            .cloned()
            .unwrap_or_else(|| nixos::ENGINE.into()),
    })
}

/// The addresses other machines can reach, and the interface of each.
fn addresses() -> Done<Vec<(Ipv4Addr, String)>> {
    let text = run_quiet(Command::new("ip").args(["-json", "-4", "address"]))?;
    let links: Vec<Value> = serde_json::from_str(&text).map_err(|e| format!("ip: {e}"))?;
    let mut held = Vec::new();
    for link in &links {
        for row in link["addr_info"].as_array().into_iter().flatten() {
            let address = row["local"].as_str().and_then(|s| s.parse().ok());
            if let (Some(address), Some(name)) = (address, link["ifname"].as_str()) {
                if daedalus_init::address(address).is_ok() {
                    held.push((address, name.to_string()));
                }
            }
        }
    }
    Ok(held)
}

/// The owner's account number, and whether the account is still to be made.
fn account(passwd: &str, owner: &str) -> Done<(u32, bool)> {
    let rows: Vec<Vec<&str>> = passwd.lines().map(|l| l.split(':').collect()).collect();
    let uid = |row: &Vec<&str>| row.get(2).and_then(|n| n.parse::<u32>().ok());
    if let Some(row) = rows.iter().find(|row| row[0] == owner) {
        let uid = uid(row).filter(|uid| (1000..30000).contains(uid));
        let home = format!("/home/{owner}");
        return match uid {
            Some(uid) if row.get(5) == Some(&home.as_str()) => Ok((uid, false)),
            _ => Err(format!(
                "{owner} is an account of the system. Use another name."
            )),
        };
    }
    let taken: Vec<u32> = rows.iter().filter_map(uid).collect();
    (1000..30000)
        .find(|n| !taken.contains(n))
        .map(|n| (n, true))
        .ok_or_else(|| "This machine has no room for another account.".into())
}

/// The time zone the machine was installed with.
fn timezone() -> String {
    fs::read_link("/etc/localtime")
        .ok()
        .and_then(|to| {
            let to = to.to_string_lossy().into_owned();
            to.split_once("zoneinfo/").map(|(_, zone)| zone.to_string())
        })
        .unwrap_or_else(|| "UTC".into())
}

/// Makes a key where there is none, and answers its public half.
fn key(path: &Path) -> Done<String> {
    if !path.exists() {
        let made = run_quiet(Command::new("age-keygen").arg("-pq"))?;
        write_new(path, made.as_bytes(), 0o600)?;
    }
    run_quiet(Command::new("age-keygen").arg("-y").arg(path)).map(|s| s.trim().to_string())
}

fn write(files: &Files) -> Done {
    for (path, text) in files {
        write_new(&Path::new(nixos::FOLDER).join(path), text.as_bytes(), 0o644)?;
    }
    Ok(())
}

/// A password nobody types: 32 characters, which is also the exact length the
/// proxy's sign-in cookie takes.
fn password() -> Done<String> {
    let mut bytes = [0u8; 16];
    fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| format!("/dev/urandom: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn secrets(machine: &nixos::Machine) -> Done {
    let to = format!("{},{}", machine.machine_key, machine.recovery_key);
    for (name, holds) in nixos::SECRETS {
        let path = Path::new(nixos::FOLDER)
            .join("site/vault/modules")
            .join(name);
        if path.exists() {
            continue;
        }
        let mut plain = String::new();
        for variable in holds {
            plain.push_str(&format!("{variable}={}\n", password()?));
        }
        // Through a pipe: the plain text is never on the disk.
        let mut sops = Command::new("sops")
            .args([
                "encrypt",
                "--input-type",
                "dotenv",
                "--output-type",
                "dotenv",
            ])
            .args(["--age", &to, "/dev/stdin"])
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("sops: {e}"))?;
        if let Some(mut stdin) = sops.stdin.take() {
            stdin
                .write_all(plain.as_bytes())
                .map_err(|e| format!("sops: {e}"))?;
        }
        let out = sops.wait_with_output().map_err(|e| format!("sops: {e}"))?;
        if !out.status.success() {
            return Err(format!("site/vault/modules/{name} could not be locked."));
        }
        write_new(&path, &out.stdout, 0o644)?;
    }
    Ok(())
}

fn git() -> Command {
    let mut git = Command::new("git");
    // The folder becomes the owner's at the end, and this may run again.
    git.args(["-C", nixos::FOLDER, "-c", "safe.directory=/etc/nixos"])
        .args([
            "-c",
            "user.name=Daedalus",
            "-c",
            "user.email=daedalus@localhost",
        ]);
    git
}

fn nix(program: &str) -> Command {
    let mut nix = Command::new(program);
    nix.env(
        "NIX_CONFIG",
        "extra-experimental-features = nix-command flakes\nwarn-dirty = false",
    );
    nix
}

/// The newest published release's tag. A new server starts on it, and its
/// updates go from release to release (nix `fleet.daedalus.follow`).
fn newest() -> Done<String> {
    let ask = format!(
        "(builtins.fromJSON (builtins.readFile (builtins.fetchurl \"https://api.github.com/repos/{}/releases/latest\"))).tag_name",
        daedalus_names::REPO
    );
    let said = run_quiet(nix("nix").args(["eval", "--impure", "--raw", "--expr", &ask]))?;
    let tag = said.trim();
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '.';
    if tag.is_empty() || !tag.chars().all(plain) {
        return Err("The newest release of Daedalus could not be found.".into());
    }
    Ok(tag.to_owned())
}

/// Nix reads the folder through git: what is not added is not there.
fn commit(engine: &str) -> Done {
    if !Path::new(nixos::FOLDER).join(".git").exists() {
        run_quiet(git().args(["init", "--quiet", "--initial-branch=main"]))?;
    }
    run_quiet(git().args(["add", "--all"]))?;
    let mut lock = nix("nix");
    lock.args(["flake", "lock", nixos::FOLDER]);
    if engine == nixos::ENGINE && !Path::new(nixos::FOLDER).join("flake.lock").exists() {
        let release = format!("{engine}/{}", newest()?);
        lock.args(["--override-input", "daedalus", &release]);
    }
    run_quiet(&mut lock)?;
    run_quiet(git().args(["add", "--all"]))?;
    if run_quiet(git().args(["status", "--porcelain"]))?.is_empty() {
        return Ok(());
    }
    run_quiet(git().args(["commit", "--quiet", "--message", "Set up by Daedalus"])).map(drop)
}

fn build(name: &str) -> Done<PathBuf> {
    run_shown(
        nix("nixos-rebuild")
            .args(["build", "--flake", &format!("{}#{name}", nixos::FOLDER)])
            .current_dir(STATE),
    )?;
    fs::canonicalize(Path::new(STATE).join("result")).map_err(|e| format!("The build: {e}"))
}

fn is_running(system: &Path) -> bool {
    fs::canonicalize("/run/current-system").is_ok_and(|now| now == system)
}

/// Whether the new system runs now. What cannot change under a running system
/// (its kernel, say) waits for a restart; the system itself says which.
fn activate(system: &Path, name: &str) -> Done<bool> {
    if is_running(system) {
        return Ok(true);
    }
    let guard = Command::new(system.join("sw/bin/fleet-switch-guard"))
        .arg(system)
        .stdout(Stdio::null())
        .status()
        .map_err(|e| format!("fleet-switch-guard: {e}"))?;
    let now = match guard.code() {
        Some(0) => true,
        Some(3) => false,
        _ => return Err("Could not tell whether a restart is needed.".into()),
    };
    step(if now {
        "Switching to it"
    } else {
        "Putting it in place"
    });
    let done = run_shown(nix("nixos-rebuild").args([
        if now { "switch" } else { "boot" },
        "--flake",
        &format!("{}#{name}", nixos::FOLDER),
    ]));
    // A switch also fails for one service that did not start. The new system
    // runs all the same, and the next step waits for what matters.
    if now && is_running(system) {
        return Ok(true);
    }
    done.map(|()| now)
}

fn wait_for_the_page(address: Ipv4Addr) -> Done {
    let since = Instant::now();
    let host = format!("{}.{}", daedalus_init::PAGE, daedalus_init::HOME);
    let page = format!("https://{host}/access/setup");
    let here = format!("{host}:443:{address}");
    loop {
        // Its certificate is the machine's own until it has a domain.
        let up = Command::new("curl")
            .args(["--silent", "--fail", "--insecure", "--max-time", "5"])
            .args(["--output", "/dev/null", "--resolve", &here, &page])
            .status()
            .is_ok_and(|s| s.success());
        if up {
            return Ok(());
        }
        if since.elapsed() > FIRST_START {
            return Err("Daedalus has not started yet. See why with\n  systemctl status daedalus-controller podman-traefik\nthen run this same command again.".into());
        }
        sleep(Duration::from_secs(2));
    }
}

/// What only a person can keep: the recovery key, once, then the way in.
fn hand_over(begun: &Begun, recovery: &Path) -> Done {
    let text = read(recovery)?;
    let key = text
        .lines()
        .find(|line| line.starts_with("AGE-SECRET-KEY-"))
        .ok_or("The recovery key could not be read.")?;
    println!(
        "\nYour recovery key. It opens this machine's secrets if the machine is lost.\n\
         Keep it somewhere else, like a password manager. It is not shown again.\n\n{key}\n"
    );
    if io::stdin().is_terminal() {
        print!("Press Enter once you have kept it. ");
        io::stdout().flush().map_err(|e| e.to_string())?;
        let mut line = String::new();
        if io::stdin()
            .read_line(&mut line)
            .map_err(|e| e.to_string())?
            == 0
        {
            return Err("Run this same command again to see the key again.".into());
        }
    }
    let code = Command::new("/run/current-system/sw/bin/daedalus-access-setup")
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("daedalus-access-setup: {e}"))?;
    let said = String::from_utf8_lossy(&code.stderr).into_owned();
    if !code.status.success() {
        return Err(format!(
            "The owner's code could not be made: {}",
            said.trim()
        ));
    }
    fs::remove_dir_all(STATE).map_err(|e| format!("{STATE}: {e}"))?;
    let page = said
        .split_whitespace()
        .find(|word| word.starts_with("https://"))
        .unwrap_or_default();
    let host = page
        .trim_start_matches("https://")
        .split('/')
        .next()
        .unwrap_or_default();
    let a = &begun.answers;
    println!(
        "\nDaedalus is running. Open\n\n  {page}\n\nand enter this code within ten minutes:\n\n  {}\n",
        String::from_utf8_lossy(&code.stdout).trim()
    );
    println!(
        "The machine has no domain yet, so the computer you open it on must be told\n\
         where it is. Add this line to its hosts file, and accept the browser's\n\
         warning about the certificate:\n\n  {} {host}\n\n\
         For another code: sudo daedalus-access-setup",
        a.address
    );
    if begun.new_account {
        println!("To sign in to the machine as {0}: sudo passwd {0}", a.owner);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::account;

    #[test]
    fn the_owner_is_a_person() {
        let passwd = "root:x:0:0::/root:/bin/sh\nalice:x:1000:100::/home/alice:/bin/sh\n\
                      nginx:x:60:60::/var/empty:/bin/sh\nbob:x:1001:100::/srv/bob:/bin/sh\n";
        assert_eq!(account(passwd, "alice"), Ok((1000, false)));
        assert_eq!(account(passwd, "carol"), Ok((1002, true)));
        assert!(account(passwd, "nginx").is_err());
        assert!(account(passwd, "bob").is_err());
    }
}
