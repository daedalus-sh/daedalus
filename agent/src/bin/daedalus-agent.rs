//! The service executable and its verbs; `print_help` below is the list.
//! `run` is what the Service Control Manager (launchd on macOS, systemd on
//! Linux) calls; `serve` is the same work in the foreground, for a
//! terminal; `session` is the headless Claude session, what the Linux user
//! unit runs. What differs by OS — the service, install, uninstall, Ctrl-C
//! — is `os`'s.

use daedalus_agent::util::Shutdown;

use anyhow::{bail, Context, Result};
use daedalus_agent::core::{config, role};
use daedalus_agent::ipc::local::LocalRequest;
use daedalus_agent::node::update;
use daedalus_agent::service::agent_main;
use daedalus_agent::{os, VERSION};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let verb = args.first().map(String::as_str).unwrap_or("help");
    let rest = &args[args.len().min(1)..];

    let outcome = match verb {
        "install" => install(rest),
        "uninstall" => uninstall(rest),
        "join" => join(rest),
        "code" => code(rest),
        "home" => home(rest),
        "pair" => pair(rest),
        "tunnel" => tunnel(rest),
        "run" => run_as_service(),
        "serve" => serve_foreground(),
        "status" => status_cmd(),
        // Read-only: site/nodes.json against the nodes table on stdin.
        #[cfg(feature = "controller")]
        "check-nodes" => check_nodes(rest),
        // The host's half of the first-owner ceremony (wave 6.4.2).
        #[cfg(feature = "controller")]
        "access" => access_cmd(rest),
        // The repositories the Actions tabs watch, for the host's Actions
        // grant minter (host/feeds-actions-grant.sh), never a person.
        #[cfg(feature = "controller")]
        "actions-watched" => daedalus_agent::controller::actions_watched::run(rest),
        #[cfg(feature = "controller")]
        "actions-files" => daedalus_agent::controller::actions_watched::files_run(rest),
        // The image machine running an image update (wave 6.7.4): root's
        // unit, through host/image-run.sh, never a person.
        #[cfg(feature = "controller")]
        "image-update" => match on_nixos(daedalus_agent::controller::image_update::run, rest) {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(e) => Err(e),
        },
        #[cfg(feature = "controller")]
        "engine-migrate" => on_nixos(
            daedalus_agent::controller::image_update::maintenance::site_migration::run,
            rest,
        ),
        #[cfg(feature = "controller")]
        "maintenance-update" => on_nixos(
            daedalus_agent::controller::image_update::maintenance::run,
            rest,
        ),
        #[cfg(feature = "controller")]
        "planned-restart" => on_nixos(daedalus_agent::controller::image_update::restart::run, rest),
        // The Apply's NixOS adapter (wave 6.5.6): root's unit, through
        // host/apply-run.sh, never a person.
        #[cfg(feature = "controller")]
        "apply-run" => on_nixos(daedalus_agent::controller::apply_run::run, rest),
        "update" => update_cmd(rest),
        "engine-release" => engine_release_cmd(),
        "session" => daedalus_agent::session::run(),
        // One connection of the box's root helper (root/): systemd starts
        // it per connection to its socket, never a person.
        "root-helper" => root_helper(rest),
        // A root verb's unit stating how its run ended (root/outcome.rs):
        // host/lib.sh `outcome` runs it, never a person.
        "outcome" => outcome(rest),
        "allow" => allow_cmd(rest),
        "tools" => tools_cmd(rest),
        "containers" => containers_cmd(rest),
        // The agent in the small Linux of a Mac: its unit starts it.
        #[cfg(target_os = "linux")]
        "inside" => os::inside::run(rest),
        "claude" => claude_cmd(rest),
        // A resumed Claude session's terminal on Windows (os/windows/holder.rs):
        // started by the tray as a detached job, never by hand.
        "claude-holder" => match os::claude_holder(rest) {
            Ok(code) => std::process::exit(code),
            Err(e) => Err(e),
        },
        "version" | "--version" | "-V" => {
            println!("{} {VERSION}", daedalus_names::SERVICE);
            Ok(())
        }
        "help" | "--help" | "-h" => {
            print_help();
            Ok(())
        }
        other => {
            print_help();
            Err(anyhow::anyhow!("unknown verb {other:?}"))
        }
    };

    if let Err(e) = outcome {
        eprintln!("daedalus-agent: {e:#}");
        std::process::exit(2);
    }
}

fn print_help() {
    println!(
        "daedalus-agent {VERSION}\n\n\
         usage: daedalus-agent <verb>\n\n  \
         install [--key FINGERPRINT] [--at HOST:PORT]\n                       register and start the service and the tray (administrator);\n                       with --key it is paired at once, without it it runs unpaired\n                       (macOS: from inside Daedalus Agent.app, which it puts in place;\n                       [--installer-uid UID] is the app's own, [--replace-operator]\n                       lets another user become the one it serves)\n  \
         join CODE            join the home that shows this code (administrator): it says whose\n                       home it is, and asks before it trusts it\n  \
         code                 show your home's code, for another computer or a phone to join by\n  \
         home [start]         the page of the home this computer keeps itself; start: it keeps one from now on\n  \
         pair --key FINGERPRINT [--at HOST:PORT]\n                       trust the home with that key (administrator), written\n                       to config.toml; the running service connects to it at once;\n                       --at where it is (else DNS). pair --check: exit 0 if paired\n                       it prints six digits: an owner compares and approves them\n  \
         tunnel               (macOS, Linux) once approved: a tunnel of its own to your home,\n                       to reach it away from home\n  \
         uninstall [keep-data | everything] [--sure]\n                       take Daedalus off this computer (administrator): first it says what\n                       goes, how big it is and what stays, and asks. It needs no running\n                       service, and goes on where an interrupted one stopped\n  \
         run                  service entry point; used by the Service Control Manager\n  \
         serve                run in the foreground, in this terminal\n  \
         status               print the running agent's status page\n  \
         update [--apply]     check the release feed now; --apply installs the release your home asks for, else the newest\n  \
         session              the Claude session without a tray; what the Linux user unit runs\n  \
         allow [on NAME | off NAME]\n                       what your home may use this computer for: nothing until it is\n                       switched on here; without words, the list (Windows: as an administrator)\n  \
         tools                the tools of your home's list, as they stand here\n  \
         tools pick NAME FILE | forget NAME\n                       which file a tool is on this computer, when it was not found\n  \
         containers on|off|status\n                       (Linux, macOS) whether this computer runs apps for your home, and which run\n  \
         containers check FILE | apply FILE | undo\n                       (Linux, macOS; root) a computer's plan: could it run, run it, go back\n  \
         containers update APP\n                       (Linux, macOS) move an app to its newer tested version, or back if it does not start\n  \
         containers place APP FOLDER [PATH]\n                       (Linux, macOS; root) where a folder of an app is kept, and on which disk;\n                       without PATH, with Daedalus again. Nothing is moved\n  \
         containers network APP on|off\n                       (Linux, macOS) whether anyone on your home network can open an app\n  \
         containers remove APP [keep-data | everything]\n                       (Linux, macOS) an app leaves this computer; without a word, what would go\n  \
         containers remove-all --sure\n                       (Linux, macOS; root) as off, and all the apps kept is gone too\n  \
         claude restart       ask the session to restart `claude remote-control`\n  \
         claude-holder …      (Windows) a resumed session's terminal; the tray starts it\n  \
         root-helper --table FILE\n                       (home computer) one connection to the root helper; systemd starts it\n  \
         outcome done|refused WORDS\n                       (home computer) a root verb's unit says how its run ended (host/lib.sh)\n  \
         check-nodes FILE     (home computer) site/nodes.json against the nodes table on stdin, read-only\n  \
         access setup         (home computer) a one-time code for the first owner's browser sign-in\n  \
         access console       (home computer) a one-time code that restores an owner (recovery)\n  \
         access grants        (home computer) review or change signed grants in an SSH terminal\n  \
         access invite        (home computer) invite a computer or phone in an SSH terminal\n  \
         version              print the version"
    );
}

/// A step of a NixOS host's own units: refused by name anywhere else.
#[cfg(feature = "controller")]
fn on_nixos<T>(run: fn(&[String]) -> Result<T>, args: &[String]) -> Result<T> {
    daedalus_agent::controller::nixos_runner::here()?;
    run(args)
}

#[cfg(feature = "controller")]
fn root_helper(args: &[String]) -> Result<()> {
    daedalus_agent::controller::root::helper::main(args)
}

#[cfg(not(feature = "controller"))]
fn root_helper(_args: &[String]) -> Result<()> {
    bail!("`root-helper` runs on the home computer, under systemd (a node's build has none)")
}

#[cfg(feature = "controller")]
fn outcome(args: &[String]) -> Result<()> {
    daedalus_agent::controller::root::outcome::main(args)
}

/// `access setup`: the first owner's one-time code, printed once to whoever
/// can open the controller's store (the host's operator), valid ten
/// minutes. Refused once the site has an owner, and while browser sign-in
/// is off: the switch, not this verb, creates the people tables.
#[cfg(feature = "controller")]
fn access_cmd(args: &[String]) -> Result<()> {
    if let [cmd, action] = args {
        // The MCP tokens' revocation witness, written again.
        if cmd == "mcp" && action == "reseal" {
            return daedalus_agent::controller::mcp_reseal::run();
        }
        // A new site's first start, one step of host/first-start.sh.
        if cmd == "first-start" {
            return daedalus_agent::controller::first_start::run(action);
        }
        // The witness's repair, one step of host/access-repair.sh.
        if cmd == "repair" {
            return daedalus_agent::controller::access_repair::run(action);
        }
    }
    if matches!(args, [v] if v == "grants") {
        return daedalus_agent::controller::enrollment::issuance::manage::run_ssh();
    }
    // The console code that restores an owner (wave 6.4.4); `print` when a
    // browser asked for it.
    if args.first().is_some_and(|v| v == "console") {
        match &args[1..] {
            [] => return daedalus_agent::controller::console_code::run(false),
            [v] if v == "print" => return daedalus_agent::controller::console_code::run(true),
            _ => bail!("usage: daedalus-agent access console [print]"),
        }
    }
    if matches!(args, [v] if v == "invite") {
        return daedalus_agent::controller::enrollment::issuance::run_ssh();
    }
    if !matches!(args, [v] if v == "setup") {
        bail!("usage: daedalus-agent access setup");
    }
    let file = std::env::var_os("DAEDALUS_CONTROLLER_STORE")
        .context("DAEDALUS_CONTROLLER_STORE names the controller's store")?;
    let people = daedalus_agent::controller::authority::open_people(file.as_ref())?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs() as i64;
    let Some(code) = people.mint_setup_code(now)? else {
        bail!("this site already has an owner: sign in instead");
    };
    println!("{code}");
    eprintln!(
        "first-owner code: enter it at /access/setup within {} minutes; it works once",
        daedalus_people::SETUP_TTL / 60
    );
    Ok(())
}

/// `check-nodes FILE`: the committed site/nodes.json against the app's
/// `nodes` table, machine by machine (controller-core `nodes_file`). The
/// table arrives on stdin as a JSON array of `{id, state, os, hostname,
/// policy}`, as `psql` writes it with `json_agg`; FILE may be absent (no
/// file). Reads only. Exit 0 when the file is exactly what the table
/// renders, 1 when it is not, 2 when either cannot be read.
#[cfg(feature = "controller")]
fn check_nodes(args: &[String]) -> Result<()> {
    use daedalus_controller_core::nodes_file::{compare_table, Machine};
    use std::io::Read;
    let [path] = args else {
        bail!("usage: daedalus-agent check-nodes SITE/nodes.json < table.json");
    };
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input)?;
    let table: serde_json::Value =
        serde_json::from_str(input.trim()).context("the table on stdin is not JSON")?;
    let file = match std::fs::read(path) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e).with_context(|| format!("reading {path}")),
    };
    let report = compare_table(&table, file.as_deref())
        .map_err(|e| anyhow::anyhow!("cannot compare: {e:?}"))?;
    for m in &report.machines {
        match m {
            Machine::Same { id, name } => println!("same     {id} {name}"),
            Machine::Missing { id, name } => {
                println!("missing  {id} {name} (in the table, not the file)")
            }
            Machine::Extra { id, name } => {
                println!("extra    {id} {name} (in the file, not the table)")
            }
            Machine::Differs { id, name, fields } => {
                println!("differs  {id} {name}: {}", fields.join("; "))
            }
        }
    }
    for c in &report.conflicts {
        let claims: Vec<_> = c
            .claims
            .iter()
            .map(|c| format!("{} {} {}", c.node, c.kind, c.model))
            .collect();
        println!("alias    {} claimed by {}", c.alias, claims.join(", "));
    }
    println!(
        "bytes    {}",
        if report.bytes_equal {
            "equal"
        } else {
            "differ"
        }
    );
    if report.equal() {
        println!("EQUAL {} machines", report.machines.len());
        Ok(())
    } else {
        println!("DIFFERENT");
        std::process::exit(1)
    }
}

#[cfg(not(feature = "controller"))]
fn outcome(_args: &[String]) -> Result<()> {
    bail!("`outcome` runs in a root verb's unit on the home computer (a node's build has none)")
}

fn run_as_service() -> Result<()> {
    os::svc::run_service()
}

fn serve_foreground() -> Result<()> {
    let stop = Shutdown::new();
    {
        let stop = stop.clone();
        os::on_interrupt(move || stop.stop());
    }
    agent_main(stop, true)
}

/// The role config.toml gives this machine; a file that does not parse is
/// no reason to refuse a (re)install, so it reads as a node's.
fn role() -> role::Role {
    config::load_for_user()
        .map(|c| c.role())
        .unwrap_or(role::Role::plain())
}

fn install(args: &[String]) -> Result<()> {
    config::refuse_env_override("install")?;
    role().allow_install("install")?;
    install_os(args)
}

fn install_os(args: &[String]) -> Result<()> {
    #[cfg(target_os = "macos")]
    let (opts, args) = mac_options(args)?;
    #[cfg(target_os = "macos")]
    let args = args.as_slice();
    // Without --key the machine installs unpaired: it runs and dials nobody
    // until `pair` names the controller (pair.rs).
    let (pairing, controller) = daedalus_agent::node::pair::parse_args(args)?;
    // Paired with another box: what the last one gave goes before the
    // service starts again.
    if pairing.as_ref().is_some_and(|p| {
        daedalus_agent::node::pair::moves_pin(&daedalus_agent::core::paths::config_path(), &p.pin)
    }) {
        daedalus_agent::node::pair::forget_last_box();
    }
    let mut cfg = config::Config::default();
    cfg.settings_key = pairing.map(|p| p.pin);
    cfg.settings_address = controller;
    #[cfg(not(target_os = "macos"))]
    os::svc::install(&cfg)?;
    #[cfg(target_os = "macos")]
    os::mac::install_with(&cfg, &opts)?;
    if let Some(pin) = &cfg.settings_key {
        say_standing(pin);
    } else if !daedalus_agent::node::pair::paired_at(&daedalus_agent::core::paths::config_path())? {
        println!("\n{}", daedalus_agent::node::pair::unpaired_hint());
    }
    say_allowed();
    Ok(())
}

/// What a computer that has just joined is told: nothing is allowed until its
/// owner says so (core/allow.rs).
fn say_allowed() {
    let path = daedalus_agent::core::paths::config_path();
    let none = config::load_at(&path).is_ok_and(|c| c.allow.is_some_and(|l| l.is_empty()));
    if none {
        println!(
            "\nThe server may use this computer for nothing yet. Switch on what it may in the \
             Daedalus app under Settings, or with `daedalus-agent allow`."
        );
    }
}

/// macOS's own words of `install`, taken out of `args`: `--installer-uid UID`
/// is what the app's first open passes (the user who opened it);
/// `--replace-operator` lets the recorded user change. The bundle this
/// binary is in is what gets installed (os/macos/launchd.rs).
#[cfg(target_os = "macos")]
fn mac_options(args: &[String]) -> Result<(os::mac::Options, Vec<String>)> {
    let mut opts = os::mac::Options::default();
    let mut rest = Vec::new();
    let mut words = args.iter();
    while let Some(w) = words.next() {
        match w.as_str() {
            "--installer-uid" => {
                let uid = words
                    .next()
                    .and_then(|v| v.parse().ok())
                    .context("--installer-uid needs a number")?;
                opts.installer_uid = Some(uid);
            }
            "--replace-operator" => opts.replace_operator = true,
            _ => rest.push(w.clone()),
        }
    }
    Ok((opts, rest))
}

/// `pair --key KEY [--at HOST:PORT]`: name the controller this
/// machine trusts (pair.rs), as an administrator, and have the running
/// service follow it. `pair --check` exits 0 when paired, 1 when not, for
/// the install scripts.
fn pair(args: &[String]) -> Result<()> {
    config::refuse_env_override("pair")?;
    role().allow_install("pair")?;
    let path = daedalus_agent::core::paths::config_path();
    if args.len() == 1 && args[0] == "--check" {
        if daedalus_agent::node::pair::paired_at(&path)? {
            println!("paired");
            return Ok(());
        }
        println!("not paired");
        std::process::exit(1);
    }
    let (pairing, _) = daedalus_agent::node::pair::parse_args(args)?;
    let Some(p) = pairing else {
        bail!(
            "--key is required: your home's key from Computers › Add and manage, as in\n  {}",
            daedalus_agent::node::pair::command_line("<key>", None)
        );
    };
    trust(&p, &path)
}

/// Write `p` down, as an administrator, and let the running service follow.
fn trust(p: &daedalus_agent::node::pair::Pairing, path: &std::path::Path) -> Result<()> {
    let moved = daedalus_agent::node::pair::moves_pin(path, &p.pin);
    p.write_at(path).with_context(|| {
        format!(
            "config.toml is the service's: run this as {}",
            if cfg!(windows) {
                "an administrator"
            } else {
                "root (sudo)"
            }
        )
    })?;
    if moved {
        daedalus_agent::node::pair::forget_last_box();
    }
    println!("paired: this computer trusts your home's key {}", p.pin);
    match daedalus_agent::ipc::local::call::<String>(&LocalRequest::LinkReload) {
        Ok(_) => say_standing(&p.pin),
        Err(e) => println!("the service did not answer ({e}); it reads config.toml when it starts"),
    }
    Ok(())
}

/// `join CODE` (meeting/join.rs): the service meets the home, the person says
/// it is theirs, and the key is written down as `pair` writes one. Whoever is
/// no administrator hears so first: a code works once.
fn join(args: &[String]) -> Result<()> {
    use daedalus_agent::ipc::local::call;
    use daedalus_agent::meeting::join::{is_code, AnswerParams, CodeParams, Stage, View};
    config::refuse_env_override("join")?;
    role().allow_install("join")?;
    let code = args.join(" ");
    if !is_code(&code) {
        bail!(
            "usage: daedalus-agent join CODE\nThe code is in Daedalus, Computers › Add and \
             manage, or `daedalus-agent code` on another of your computers"
        );
    }
    let path = daedalus_agent::core::paths::config_path();
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .with_context(|| match cfg!(windows) {
            true => "run `join` in an administrator PowerShell",
            false => "run `join` with sudo",
        })?;
    call::<()>(&LocalRequest::JoinBegin(CodeParams { code }))?;
    let until = |done: fn(Stage) -> bool| -> Result<View> {
        loop {
            let view = call::<Option<View>>(&LocalRequest::JoinView)?;
            let view = view.context("another program stopped it")?;
            if view.stage == Stage::Ended {
                bail!("not joined: {}", view.why.unwrap_or_default());
            }
            if done(view.stage) {
                return Ok(view);
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    };
    println!("looking for your home…");
    let home = until(|s| s == Stage::Met)?;
    let home = home.home.context("it did not say who it is")?;
    println!("\nThis is {}.", home.name);
    if daedalus_agent::node::pair::paired_at(&path)?
        && daedalus_agent::node::pair::moves_pin(&path, &home.key)
    {
        println!("This computer is in another home now, and leaves it if you join this one.");
    }
    print!("Is it yours? Type yes to join it: ");
    std::io::Write::flush(&mut std::io::stdout())?;
    let mut said = String::new();
    std::io::stdin().read_line(&mut said)?;
    let mine = matches!(said.trim().to_lowercase().as_str(), "y" | "yes");
    call::<()>(&LocalRequest::JoinAnswer(AnswerParams { mine }))?;
    if !mine {
        println!("Nothing changed.");
        return Ok(());
    }
    println!("Now say in Daedalus, Computers › Add and manage, that this computer is yours.");
    until(|s| s == Stage::Joined)?;
    let pairing = daedalus_agent::node::pair::Pairing::new(&home.key, Some(&home.at))?;
    trust(&pairing, &path)?;
    let _ = call::<()>(&LocalRequest::JoinEnd);
    Ok(())
}

/// `code`: the home's code, from any computer of the home.
fn code(args: &[String]) -> Result<()> {
    use daedalus_agent::meeting::{ShowParams, Shown};
    if !args.is_empty() {
        bail!("usage: daedalus-agent code");
    }
    let shown: Shown = daedalus_agent::ipc::local::call_within(
        &LocalRequest::Code(ShowParams { show: true }),
        daedalus_agent::ipc::local::DEADLINE,
    )?;
    if !shown.on {
        bail!(
            "codes cannot be used right now. Computers › Add and manage, in Daedalus, says how to \
             join without one"
        );
    }
    let Some(code) = shown.code else {
        bail!("no code: {}", shown.why.unwrap_or_default());
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let left = (shown.until.unwrap_or_default() - now.as_secs() as i64).max(0) / 60;
    println!(
        "\n  {code}\n\nOn the other computer, type it in the Daedalus app, or run\n  \
         sudo daedalus-agent join {code}\n(Windows: without sudo, in an administrator \
         PowerShell)\n\nIt works once, for {left} more minutes. Then open Daedalus, Computers › \
         Add and manage, and say whose computer it is."
    );
    Ok(())
}

/// `home`: the page of the home this computer keeps; `home start`: it keeps
/// one from now on. The window's "Start here", for a computer without one.
fn home(args: &[String]) -> Result<()> {
    use daedalus_agent::core::home::HomeDoor;
    use daedalus_agent::ipc::local::call;
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => {}
        ["start"] => {
            role().allow_install("home start")?;
            call::<()>(&LocalRequest::HomeStart)?;
        }
        _ => bail!("usage: daedalus-agent home [start]"),
    }
    // It starts over as a home first, which takes some seconds.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let door = loop {
        match call::<HomeDoor>(&LocalRequest::HomeDoor) {
            Ok(door) => break door,
            Err(e) if args.is_empty() || std::time::Instant::now() > until => return Err(e.into()),
            Err(_) => {
                let window: serde_json::Value =
                    call(&LocalRequest::Dashboard(Default::default())).unwrap_or_default();
                if let Some(why) = window["home"]["problem"].as_str() {
                    bail!("{why}");
                }
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        }
    };
    println!(
        "Open this in a browser on this computer, as the person who installed Daedalus:\n\n  {}\n",
        door.url
    );
    Ok(())
}

/// `tunnel`: ask the box, over the approved link, for this machine's own way
/// to it from anywhere (enroll.rs). The operator's, no administrator.
fn tunnel(args: &[String]) -> Result<()> {
    if !args.is_empty() {
        bail!("usage: daedalus-agent tunnel");
    }
    #[cfg(windows)]
    bail!("no tunnel on Windows yet: this computer reaches Daedalus at home only");
    #[cfg(unix)]
    {
        let said: String = daedalus_agent::ipc::local::call_within(
            &LocalRequest::LinkTunnel,
            daedalus_agent::ipc::local::DEADLINE,
        )?;
        println!("{said}");
        Ok(())
    }
}

/// After `install --key` or `pair`: wait a moment for the link under `pin`
/// and say where it stands, with the six digits an owner compares.
fn say_standing(pin: &str) {
    use daedalus_agent::core::status::StatusDocument;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while std::time::Instant::now() < until {
        let said = daedalus_agent::ipc::local::call::<StatusDocument>(&LocalRequest::Status)
            .ok()
            .and_then(|doc| daedalus_agent::node::pair::standing(&doc.controller?, pin));
        if let Some(said) = said {
            println!("\n{said}");
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    println!(
        "\nyour home has not answered yet. For now a computer reaches it on the home network only.\n\
         `daedalus-agent status` shows how it stands"
    );
}

/// `uninstall [keep-data|everything] [--sure]` (remove/).
fn uninstall(args: &[String]) -> Result<()> {
    use daedalus_agent::remove::{self, Choice};
    const USAGE: &str = "usage: daedalus-agent uninstall [keep-data | everything] [--sure]";
    config::refuse_env_override("uninstall")?;
    if remove::of_the_system() {
        bail!("this computer's configuration installs Daedalus, so it is removed there and not by this command");
    }
    // A file that cannot be read is what this command is for, too.
    if config::load_for_user().is_ok() {
        role().allow_install("uninstall")?;
    }
    let mut words: Vec<&str> = args.iter().map(String::as_str).collect();
    let sure = words.last() == Some(&"--sure");
    if sure {
        words.pop();
    }
    let said = match words[..] {
        [] => None,
        [word] => Some(Choice::parse(word).context(USAGE)?),
        _ => bail!(USAGE),
    };
    let before = remove::preview(None);
    let choice = match (said, before.began) {
        (Some(c), _) if sure => c,
        // It was said twice then.
        (None, Some(c)) => c,
        (Some(c), Some(b)) if b == c => c,
        _ if sure => bail!(USAGE),
        (said, _) => {
            print!("{}", remove::words(&before));
            match remove::ask(said)? {
                Some(c) => c,
                None => {
                    println!("Nothing was removed.");
                    return Ok(());
                }
            }
        }
    };
    let out = remove::run(choice)?;
    remove::say(&remove::ended(choice, &before, &out)?);
    Ok(())
}

fn status_cmd() -> Result<()> {
    config::load_for_user()?;
    let doc: daedalus_agent::core::status::StatusDocument =
        daedalus_agent::ipc::local::call(&LocalRequest::Status)?;
    println!("{}", serde_json::to_string_pretty(&doc)?);
    let Some(link) = doc.controller else {
        return Ok(());
    };
    if link.state == Some(daedalus_agent::link::LinkState::Unpaired) {
        eprintln!("\n{}", daedalus_agent::node::pair::unpaired_hint());
    } else if link.state == Some(daedalus_agent::link::LinkState::Pending) {
        let pin = link.controller_fingerprint.as_deref().unwrap_or_default();
        if let Some(said) = daedalus_agent::node::pair::standing(&link, pin) {
            eprintln!("\n{said}");
        }
    }
    Ok(())
}

/// `engine-release`: the newest release newer than this build as one JSON line,
/// `{"tag","build","release"}`, or `null`. What a server that follows releases
/// is moved to (nix/stacks/daedalus/host/{engine-run,engine-release}.sh).
fn engine_release_cmd() -> Result<()> {
    let newest = update::newest_source()?.map(|r| {
        serde_json::json!({
            "tag": r.tag, "build": r.version.to_string(), "release": r.name,
        })
    });
    println!("{}", serde_json::json!(newest));
    Ok(())
}

fn update_cmd(args: &[String]) -> Result<()> {
    let apply = match args {
        [] => false,
        [a] if a == "--apply" => true,
        _ => bail!("usage: daedalus-agent update [--apply]"),
    };
    if apply && !role().self_update {
        bail!("`update --apply` refuses in controller mode: nix moves this agent");
    }
    // The running service keeps the state `--apply` writes (the probation
    // the new binary counts its starts against) and would save over it: its
    // instance lock says whether it runs, and held here it cannot start
    // half way through the install.
    let _instance = if apply {
        match daedalus_agent::service::take_instance_lock(true) {
            Ok(Some(lock)) => Some(lock),
            Ok(None) => bail!(
                "the service is running: stop it first, or let it install the release itself (`updates = \"self\"`)"
            ),
            Err(e) => {
                return Err(e).context("the service's lock could not be opened (run as an administrator)")
            }
        }
    } else {
        None
    };
    let store = daedalus_agent::core::state::StateStore::load();
    let refused = store.get().rolled_back.map(|r| r.version);
    // What the server asks for, as the service last kept the policy
    // (node/update/). A machine that never kept one has no box to ask, and
    // takes the newest on its own hand.
    let kept = daedalus_agent::core::paths::last_policy();
    let running = semver::Version::parse(VERSION).map(|v| semver::Version {
        build: semver::BuildMetadata::EMPTY,
        ..v
    })?;
    let asked = kept.and_then(|p| p.agent_pin);
    let want = match update::asked_of(asked.as_deref(), &running) {
        Ok(Some(v)) => update::Want::Pinned(v),
        _ => update::Want::Newest,
    };

    // What people call it, then its build.
    let called = |rel: &update::Release| match &rel.name {
        Some(name) => format!("{name}, build {}", rel.version),
        None => rel.version.to_string(),
    };
    match update::check(refused.as_deref(), &want)? {
        None => match &want {
            update::Want::Newest => println!("no newer release than {VERSION}"),
            update::Want::Pinned(v) => println!("at {v}, the release your home asks for"),
        },
        Some(rel) => {
            match &want {
                update::Want::Newest => println!("newer release: {} ({})", called(&rel), rel.tag),
                update::Want::Pinned(_) => {
                    println!(
                        "the release your home asks for: {} ({})",
                        called(&rel),
                        rel.tag
                    )
                }
            }
            if apply {
                update::install(&rel, &store, &daedalus_agent::core::state::now_rfc3339())?;
                println!(
                    "installed {}; start the service to run it (on probation: the previous binaries stay until it proves itself)",
                    called(&rel)
                );
            }
        }
    }
    Ok(())
}

/// `allow`: what the server may have of this machine, switched by its owner
/// (node/permit.rs). On Windows the file is written here, by an administrator.
/// `tools`: how they stand here; `pick` and `forget` say which file a tool
/// is, for the person who asks and at the computer alone.
fn tools_cmd(args: &[String]) -> Result<()> {
    use daedalus_agent::core::status::StatusDocument;
    use daedalus_agent::ipc::local::call;
    use daedalus_agent::tools::{pick, root};
    config::load_for_user()?;
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (tool, file) = match words[..] {
        [] | ["status"] => {
            let Some(report) = call::<StatusDocument>(&LocalRequest::Status)?.tools else {
                bail!("no session looked at them yet; sign in, and ask again in a moment");
            };
            for t in report.tools {
                let ours = t.ours.map(|o| format!("{} (kept by Daedalus)", o.version));
                let copies = t.copies.iter().map(|c| {
                    let version = c.version.as_deref().unwrap_or("says no version");
                    format!("{version} ({}) {}", c.how, c.path)
                });
                let all: Vec<_> = ours.into_iter().chain(copies).collect();
                println!("{:<14} {:<14} {}", t.id, t.name, all.join("; "));
                for why in t.problem.iter().chain(&t.doing) {
                    println!("{:<14} {why}", "");
                }
            }
            return Ok(());
        }
        ["pick", tool, file] => (tool, Some(std::path::absolute(file)?)),
        ["forget", tool] => (tool, None),
        _ => bail!("usage: daedalus-agent tools [pick NAME FILE | forget NAME]"),
    };
    pick(&root(), tool, file.as_deref()).map_err(anyhow::Error::msg)?;
    println!("written down; it is looked at in a moment");
    Ok(())
}

fn allow_cmd(args: &[String]) -> Result<()> {
    use daedalus_agent::core::allow::{Entry, View};
    use daedalus_agent::core::status::StatusDocument;
    use daedalus_agent::ipc::local::{call, AllowParams};
    config::load_for_user()?;
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (entry, on) = match words[..] {
        [] | ["status"] => {
            let View { switches, .. } = call::<StatusDocument>(&LocalRequest::Status)?.allow;
            for s in switches {
                let on = if s.on { "on" } else { "off" };
                println!("{on:<4} {:<16} {}", s.entry, s.label);
                for why in s.checks.iter().filter_map(|c| c.wrong.as_ref()) {
                    println!("     {why}");
                }
            }
            return Ok(());
        }
        [on @ ("on" | "off"), name] => {
            let names = || Entry::all().map(Entry::name).collect::<Vec<_>>().join(", ");
            let entry = Entry::parse(name)
                .with_context(|| format!("no {name:?} to switch; there is: {}", names()))?;
            (entry, on == "on")
        }
        _ => bail!("usage: daedalus-agent allow [on NAME | off NAME]"),
    };
    if cfg!(windows) && on {
        if !role().link {
            bail!("this computer keeps the home itself");
        }
        let path = daedalus_agent::core::paths::config_path();
        daedalus_agent::node::permit::may(&path, entry)?;
        daedalus_agent::node::permit::set_at(&path, entry, on)
            .context("switching it (as an administrator?)")?;
        call::<String>(&LocalRequest::LinkReload)?;
    } else {
        call::<serde_json::Value>(&LocalRequest::AllowSet(AllowParams { entry, on }))?;
    }
    println!("{}: {}", if on { "on" } else { "off" }, entry.label());
    Ok(())
}

/// `containers …`: this machine's switch for apps, and a plan given at the
/// machine (node/containers/). The service does the work; this waits for it.
fn containers_cmd(args: &[String]) -> Result<()> {
    use daedalus_agent::core::status::StatusDocument;
    use daedalus_agent::ipc::local::{call, AppParams, NetworkParams, PlanParams, SwitchParams};
    use daedalus_agent::node::containers::{ContainersReport, PlaceAsk, RemoveAsk};
    config::load_for_user()?;
    let look = || -> Result<ContainersReport> {
        let doc: StatusDocument = call(&LocalRequest::Status)?;
        doc.containers
            .context("this agent runs no apps here (not on Windows, and not on the home computer)")
    };
    let wait = |done: &dyn Fn(&ContainersReport) -> bool| -> Result<ContainersReport> {
        loop {
            let r = look()?;
            if done(&r) {
                return Ok(r);
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    };
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let id: u32 = match words[..] {
        ["on" | "off"] => {
            let on = words[0] == "on";
            call::<serde_json::Value>(&LocalRequest::ContainersSwitch(SwitchParams { on }))?;
            let r = wait(&|r| r.on == on && r.doing.is_none())?;
            if let Some(why) = r.problem {
                bail!("{why}");
            }
            println!(
                "{}",
                if on {
                    "on: this computer can run apps for your home"
                } else {
                    "off: the apps are gone from this computer, their folders are kept"
                }
            );
            return Ok(());
        }
        ["network", app, on @ ("on" | "off")] => {
            let (app, on) = (app.to_string(), on == "on");
            call::<serde_json::Value>(&LocalRequest::FrontNetwork(NetworkParams { app, on }))?;
            println!(
                "{}",
                match on {
                    true => "on: anyone on your home network can open it now, without signing in",
                    false => "off: only your computers and phones open it",
                }
            );
            return Ok(());
        }
        ["remove-all"] => bail!(
            "this removes every app and all they kept, for good. If that is meant: containers remove-all --sure"
        ),
        ["remove", app] | ["remove", app, "keep-data" | "everything"] => {
            call(&LocalRequest::ContainersApp(RemoveAsk {
                app: app.into(),
                data: words.get(2).map(|w| *w == "everything"),
            }))?
        }
        ["remove-all", "--sure"] => {
            call::<serde_json::Value>(&LocalRequest::ContainersRemove)?;
            let r = wait(&|r| !r.on && r.doing.is_none())?;
            if let Some(why) = r.problem {
                bail!("{why}");
            }
            println!("removed: the apps and all they kept are gone from this computer");
            return Ok(());
        }
        ["status"] => {
            println!("{}", serde_json::to_string_pretty(&look()?)?);
            return Ok(());
        }
        ["check" | "apply", file] => {
            let text = std::fs::read_to_string(file).with_context(|| file.to_string())?;
            let plan = serde_json::from_str(&text).with_context(|| file.to_string())?;
            let apply = words[0] == "apply";
            call(&LocalRequest::ContainersPlan(Box::new(PlanParams {
                plan,
                apply,
            })))?
        }
        ["undo"] => call(&LocalRequest::ContainersUndo)?,
        ["update", app] => call(&LocalRequest::ContainersUpdate(AppParams { app: app.into() }))?,
        ["place", app, folder] | ["place", app, folder, _] => {
            call(&LocalRequest::ContainersPlace(PlaceAsk {
                app: app.into(),
                folder: folder.into(),
                at: words.get(3).map(|at| at.to_string()),
            }))?
        }
        _ => bail!(
            "usage: daedalus-agent containers on|off|status|check FILE|apply FILE|undo|update APP|remove APP [keep-data|everything]|remove-all --sure|place APP FOLDER [PATH]|network APP on|off"
        ),
    };
    let last = |r: &ContainersReport| r.last.clone().filter(|l| l.id == id);
    let r = wait(&|r| !r.on || (last(r).is_some() && r.doing.is_none()))?;
    match last(&r) {
        Some(l) if l.ok => {
            println!("{}", l.said);
            if let ["remove", app] = words[..] {
                println!("\nNothing was removed. To do it, keeping its data or not:\n  daedalus-agent containers remove {app} keep-data\n  daedalus-agent containers remove {app} everything");
            }
        }
        Some(l) => bail!("{}", l.said),
        None => bail!("it was switched off"),
    }
    Ok(())
}

fn claude_cmd(args: &[String]) -> Result<()> {
    config::load_for_user()?;
    match args.first().map(String::as_str) {
        Some("restart") => {
            let said: String = daedalus_agent::ipc::local::call(&LocalRequest::ClaudeRestart)?;
            println!("{said}");
            Ok(())
        }
        _ => bail!("usage: daedalus-agent claude restart"),
    }
}
