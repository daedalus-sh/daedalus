//! What a NixOS machine needs beside `site/`: the flake that builds it, the
//! owner's folders and who can open its secrets.
use crate::{Answers, Files};
use serde_json::{json, Value};

/// Where the engine is published.
pub const ENGINE: &str = concat!("github:", daedalus_names::repo!());

/// Where the configuration lives.
pub const FOLDER: &str = "/etc/nixos";

/// Where the machine keeps the key that opens its secrets.
pub const KEY: &str = "/var/lib/sops-nix/key.txt";

/// What the control plane does not start without on NixOS
/// (nix/stacks/daedalus/daedalus.nix asserts it).
pub const MODULES: [&str; 6] = [
    "app-db",
    "apps",
    "daedalus",
    "pocket-id",
    "registry",
    "traefik",
];

/// The passwords those modules keep between themselves: made on the machine,
/// asked of nobody. The file under `site/vault/modules/`, and what it holds.
pub const SECRETS: [(&str, &[&str]); 3] = [
    ("pocket-id/env.sops", &["ENCRYPTION_KEY", "STATIC_API_KEY"]),
    ("registry/env.sops", &["REGISTRY_PROM_PASSWORD"]),
    ("traefik/env.sops", &["POCKET_OIDC_COOKIE_SECRET"]),
];

/// The images of those modules, and of the apps a new home offers first: what
/// `site/images.lock.json` begins with.
fn images() -> Option<String> {
    let first: Value = serde_json::from_str(include_str!("images.json")).ok()?;
    let starters = include_str!("../../src/controller/home/starters.json");
    let starters: Value = serde_json::from_str(starters).ok()?;
    let mut images = first["images"].as_object()?.clone();
    for app in starters["apps"].as_array()? {
        // A server has an app of its own for it.
        if app.get("onServer").is_some() {
            continue;
        }
        images.insert(app["id"].as_str()?.into(), app["image"].clone());
    }
    String::from_utf8(crate::managed(json!({ "images": images }))?).ok()
}

/// What the machine itself settles.
pub struct Machine {
    /// The owner's account number.
    pub uid: u32,
    /// The engine, as a flake input.
    pub engine: String,
    /// The public halves of the machine's key and of the recovery key.
    pub machine_key: String,
    pub recovery_key: String,
}

impl Machine {
    fn check(&self) -> Result<(), String> {
        // Each lands inside quotes in a file Nix or SOPS reads.
        let plain = |s: &str| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_graphic() && !b"\"'\\$`{}".contains(&b))
        };
        if !plain(&self.engine) {
            return Err("That is not an address Nix can fetch Daedalus from.".into());
        }
        for key in [&self.machine_key, &self.recovery_key] {
            if !key.starts_with("age1") || !key.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return Err("A key could not be read.".into());
            }
        }
        Ok(())
    }
}

/// The whole configuration but the secrets and the hardware: `site/` and what
/// is beside it.
pub fn files(answers: &Answers, machine: &Machine) -> Result<Files, String> {
    machine.check()?;
    if answers.interface.is_none() {
        return Err("The network interface is not known.".into());
    }
    let mut files = crate::site(answers, &MODULES)?;
    let images = images().ok_or("The list of images could not be written.")?;
    files.insert("site/images.lock.json".into(), images);
    let mut add = |path: &str, text: String| files.insert(path.into(), text);
    let keys = |rule: &str| {
        format!(
            r#"# Who can open the secrets: this machine, and the recovery key. Public halves
# only. Daedalus reads this file and never writes it.
keys:
  - &machine {}
  - &recovery {}
creation_rules:
  - {rule}key_groups:
      - age: [*machine, *recovery]
"#,
            machine.machine_key, machine.recovery_key
        )
    };
    add(".sops.yaml", keys(""));
    add(
        "site/.sops.yaml",
        keys("path_regex: ^vault/(apps/)?[a-z0-9-]+\\.sops$\n    "),
    );
    add(
        "flake.nix",
        format!(
            r#"# This machine, run by Daedalus. `flake.lock` holds the exact version of
# everything it is built from.
{{
  inputs.daedalus.url = "{engine}";

  outputs =
    {{ self, daedalus }}:
    {{
      nixosConfigurations."{name}" = daedalus.lib.mkHost {{
        # What Daedalus writes, from its pages.
        site = ./site;
        # Yours. Daedalus never writes in these.
        modules = ./modules;
        custom = ./custom;
        # What NixOS wrote when it was installed.
        hardware = ./hardware-configuration.nix;
        extraModules = [ ./configuration.nix ];
        hostName = "{name}";
        revision = self.rev or self.dirtyRev or null;
      }};
    }};
}}
"#,
            engine = machine.engine,
            name = answers.name
        ),
    );
    add(
        "custom/host.nix",
        format!(
            r#"# Who owns this machine, and where its configuration and its key are. Written
# once by `daedalus-init`; from here on it is yours.
{{
  fleet = {{
    operator = {{
      user = "{owner}";
      uid = {uid};
    }};
    # The apps run as an account of their own, made here, which can sign in to
    # nothing and cannot read your files.
    appsUser.user = "daedalus-apps";
    config.repo = "{FOLDER}";
    # Daedalus is updated from its own pages, when you say so.
    autoupgrade.enable = false;{follow}
  }};

  users.users.{owner} = {{
    isNormalUser = true;
    uid = {uid};
    extraGroups = [ "wheel" ];
    # What runs here keeps running when nobody is signed in.
    linger = true;
  }};

  # The key that opens the secrets in site/vault. It never leaves this machine.
  sops.age = {{
    keyFile = "{KEY}";
    sshKeyPaths = [ ];
  }};

  nix.settings.experimental-features = [
    "nix-command"
    "flakes"
  ];
}}
"#,
            owner = answers.owner,
            uid = machine.uid,
            // Releases are what a published Daedalus is followed by; a copy of
            // one's own has none.
            follow = if machine.engine == ENGINE {
                ""
            } else {
                "\n    # It is built from your own copy, and follows that.\n    daedalus.follow = \"main\";"
            },
        ),
    );
    add(
        "modules/README.md",
        "# modules/\n\nYour own modules, one folder each: `<name>/module.json` says what it is and\n`<name>/module.nix` what it runs. Daedalus never writes here.\n".into(),
    );
    Ok(files)
}
