//! `daedalus-init`: sets a fresh NixOS up with Daedalus. `daedalus-init files`
//! writes the same configuration into a folder and does nothing else.
use daedalus_init::{nixos, Answers};
use std::{collections::BTreeMap, path::Path, process::ExitCode};

#[cfg(target_os = "linux")]
mod setup;

const HELP: &str = concat!(
    "\
Sets this machine up with Daedalus. Run it on a fresh NixOS, with sudo.

  --name NAME          what to call this machine
  --address ADDRESS    the address other machines at home reach it at
  --owner NAME         your name on this machine
  --engine FLAKE       where to get Daedalus (default: github:",
    daedalus_names::repo!(),
    ")

It asks for what you leave out. If it stops half way, run it again: it carries
on where it was.

  daedalus-init files FOLDER --name … --address … --owner … --interface …
    --timezone … --uid … --machine-key … --recovery-key …

only writes the configuration into FOLDER.
"
);

type Flags = BTreeMap<String, String>;

fn flags(args: &[String], known: &[&str]) -> Result<Flags, String> {
    let mut flags = Flags::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let name = arg
            .strip_prefix("--")
            .filter(|n| known.contains(n))
            .ok_or_else(|| format!("I do not know {arg:?}. See daedalus-init --help."))?;
        let value = args
            .next()
            .ok_or_else(|| format!("--{name} needs a value."))?;
        flags.insert(name.into(), value.clone());
    }
    Ok(flags)
}

fn files(folder: &str, args: &[String]) -> Result<(), String> {
    let known = [
        "name",
        "address",
        "owner",
        "engine",
        "interface",
        "timezone",
        "uid",
        "machine-key",
        "recovery-key",
    ];
    let mut flags = flags(args, &known)?;
    let mut take = |name: &str| {
        flags
            .remove(name)
            .ok_or_else(|| format!("--{name} is missing."))
    };
    let answers = Answers {
        name: take("name")?,
        address: take("address")?
            .parse()
            .map_err(|_| "--address is not an address.")?,
        interface: Some(take("interface")?),
        owner: take("owner")?,
        timezone: take("timezone")?,
    };
    let machine = nixos::Machine {
        uid: take("uid")?.parse().map_err(|_| "--uid is not a number.")?,
        machine_key: take("machine-key")?,
        recovery_key: take("recovery-key")?,
        engine: take("engine").unwrap_or_else(|_| nixos::ENGINE.into()),
    };
    for (path, text) in nixos::files(&answers, &machine)? {
        let at = Path::new(folder).join(path);
        std::fs::create_dir_all(at.parent().unwrap_or(Path::new(folder)))
            .and_then(|()| std::fs::write(&at, text))
            .map_err(|e| format!("{}: {e}", at.display()))?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn set_up(args: &[String]) -> Result<(), String> {
    setup::run(&flags(args, &["name", "address", "owner", "engine"])?)
}

#[cfg(not(target_os = "linux"))]
fn set_up(args: &[String]) -> Result<(), String> {
    flags(args, &["name", "address", "owner", "engine"])?;
    Err("This sets up a NixOS machine. Here, use the Daedalus app.".into())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        Some("--help" | "-h") => {
            print!("{HELP}");
            Ok(())
        }
        Some("files") if args.len() > 1 => files(&args[1], &args[2..]),
        _ => set_up(&args),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("\n{why}");
            ExitCode::FAILURE
        }
    }
}
