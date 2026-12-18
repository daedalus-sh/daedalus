# verbs-lib — the scripts behind the control plane's host verbs: the units
# of the root helper's verbs (ARCHITECTURE.md's root-helper table) and their
# reapers. Their services are daedalus-verbs.nix and daedalus-github.nix. Each is the env nix hands it
# followed by the shell under host/. A plain function, imported by path; never
# a module.
{
  config,
  lib,
  pkgs,
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    verbsDir
    prevDir
    siteLock
    registryApps
    engineRoot
    mkUpdateReaper
    mkAgent
    operatorVars
    operatorHomeVars
    commitVars
    grafanaVars
    workspaceVars
    workspaceRuntimeInputs
    githubAppField
    runnerJitDir
    githubTokenDir
    ;

  # The site-vault paths an Apply is allowed to write an operator secret to:
  # one per app in the committed registry. This is apply.sh's MANAGED list for
  # `vault/apps/`, and it is a LIST rather than a pattern on purpose — the
  # names an Apply may write are fixed host-side, because a name that came
  # from the container is a path traversal with extra steps. Nix spells them out
  # from the same apps.json declarations.nix reads, so an app that does not
  # exist has no writable path at all.
  #
  # Every app, not just the registry-mode ones: `<name>-env.sops` is the
  # operator's environment for the app, and nothing about that depends on where
  # the image comes from (buildableApps is a different question and has its own
  # filter). Baking this in makes apps.json part of daedalus-apply's
  # ExecStart, which the unit's `restartIfChanged = false` covers — see the
  # note there.
  vaultAppSecrets = map (n: "vault/apps/${n}-env.sops") secretApps;

  # The apps whose operator-secrets file the secret-set verb may write: the
  # same committed registry `vaultAppSecrets` above is built from, as bare
  # NAMES. One list, two shapes, because the two agents want different things
  # from it — apply.sh matches a payload key against a path, secret-set.sh
  # builds the path itself from a name it has matched.
  #
  # This is the security control on that verb (host/secret-set.sh), exactly as
  # `runnableTasks` is on the `task-run` verb: an app the box has not applied has no
  # writable file at all, and nothing from the request ever becomes a path.
  # The control plane is not in the registry and has a file too: the client
  # secret on Settings › Sign-in.
  secretApps = lib.attrNames registryApps ++ [ "daedalus" ];

  # Container → `{ members, probes }`, for the image updater's health check.
  # `members` is the container's stack as the log-stack registry names it
  # (a container in none is a stack of one); `probes` are the web apps one of
  # those members serves by name — gatus names a probe after its web app. A
  # web app reached through `serviceUrl` (a VPN tenant, the host netns) has no
  # container to tie it to and is left out, as are scrape targets dialled at
  # the host rather than a container name.
  imageHealth =
    let
      stacks = lib.attrValues config.fleet.logStacks;
      membersOf = c: lib.findFirst (s: lib.elem c s) [ c ] stacks;
      probesOf =
        ms:
        lib.attrNames (
          lib.filterAttrs (_: w: w.serviceName != null && lib.elem w.serviceName ms) config.fleet.webApps
        );
    in
    lib.genAttrs (lib.attrNames config.virtualisation.oci-containers.containers) (
      c:
      let
        ms = membersOf c;
      in
      {
        members = ms;
        probes = probesOf ms;
      }
    );

  # Set or remove ONE key in an app's operator-secrets file. The host half of
  # the write-only secrets editor: daedalus can seal a value (sopsStatic, the
  # public recipients) and can never open one, so every step that needs the
  # decryption identity is here. See host/secret-set.sh.
  secretSetScript = mkAgent {
    name = "daedalus-secret-set";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.git
      pkgs.gnugrep
      pkgs.jq
      pkgs.openssh # git push over ssh, as the operator
      pkgs.util-linux # setpriv, flock
    ];
    vars =
      operatorHomeVars
      // commitVars
      // {
        PREV_DIR = prevDir;
        SITE_LOCK = siteLock;
        # The identity sops opens the sealed value with, read by root alone:
        # the host's age key file when it names one, else its SSH host key.
        HOST_AGE_KEY = if config.sops.age.keyFile != null then config.sops.age.keyFile else "";
        HOSTKEY = if config.sops.age.sshKeyPaths != [ ] then lib.head config.sops.age.sshKeyPaths else "";
        SITE_DIR = config.fleet.site.path;
        SECRET_APPS = lib.concatStringsSep " " secretApps;
        # sopsStatic, the same binary the container bind-mounts. Nothing here
        # runs in a container, but `pkgs.sops` would be a SECOND 49 MB sops in
        # the system closure for no difference in behaviour.
        SOPS = "${sopsStatic}/bin/sops";
        # For a host on its SSH key: the same derivation sops-nix uses at
        # activation, so the identity matches that recipient in site/.sops.yaml.
        SSH_TO_AGE = "${pkgs.ssh-to-age}/bin/ssh-to-age";
      };
    files = [
      ./host/lib.sh
      ./host/site-lib.sh
      ./host/secret-set.sh
    ];
  };

  applyScript = mkAgent {
    name = "daedalus-apply";
    runtimeInputs = [
      pkgs.jq
      pkgs.git
      pkgs.util-linux # setpriv, flock
      pkgs.coreutils
      pkgs.gnugrep
      pkgs.gawk # lib.sh log_errtail
      config.system.build.nixos-rebuild # the system's own: ng, named nixos-rebuild
      config.fleet.upgradeGuard.package # fleet-switch-guard (host/lib.sh)
      pkgs.openssh # git push over ssh
      pkgs.curl # host/grafana-lib.sh
      pkgs.gnused
    ];
    vars =
      operatorHomeVars
      // commitVars
      // grafanaVars
      // {
        VERBS_DIR = verbsDir;
        PREV_DIR = prevDir;
        SITE_LOCK = siteLock;
        FLAKE = config.fleet.config.repo;
        SITE_DIR = config.fleet.site.path;
        # The one tree the engine override may build from (host/lib.sh
        # site_engine_override): nix's fact, never the document's.
        ENGINE_CLONE = engineRoot;
        VAULT_APP_SECRETS = vaultAppSecrets;
        # `core`: nodes.json is the nodes-file verb's, never an Apply's
        # (daedalus-nodes.nix).
        NODES_WRITER = config.fleet.daedalus.nodesWriter;
        # `core`: modules.json is a file an Apply writes, beside site.json
        # (daedalus-site.nix, wave 6.5.5).
        MODULES_WRITER = config.fleet.daedalus.modulesWriter;
        LOCKFILE = config.fleet.rebuildLock;
        HOSTNAME = config.networking.hostName;
      };
    files = [
      ./host/lib.sh
      ./host/grafana-lib.sh
      ./host/site-lib.sh
      ./host/apply.sh
    ];
  };

  # Register a new app without a rebuild: host/register.sh, the root helper's
  # `register`. Writes apps.json (entries awaiting their first image only),
  # stages and commits it; never runs nixos-rebuild.
  registerScript = mkAgent {
    name = "daedalus-register";
    runtimeInputs = [
      pkgs.jq
      pkgs.git
      pkgs.util-linux # setpriv, flock
      pkgs.coreutils
      pkgs.openssh # git push over ssh
    ];
    vars =
      operatorHomeVars
      // commitVars
      // {
        VERBS_DIR = verbsDir;
        PREV_DIR = prevDir;
        SITE_LOCK = siteLock;
        SITE_DIR = config.fleet.site.path;
        LOCKFILE = config.fleet.rebuildLock;
      };
    files = [
      ./host/lib.sh
      ./host/site-lib.sh
      ./host/register.sh
    ];
  };

  # The status file's undertaker for a register run (host/update-reaper.sh).
  registerReaper = mkUpdateReaper {
    name = "daedalus-register-reaper";
    statusFile = "register-status.json";
    nextSteps = "Check `journalctl -u 'daedalus-register@*'` and `git status` in ${config.fleet.config.repo} before creating the app again";
  };

  # Restart the box: the root helper's `reboot` (root-helper.nix). It
  # takes nothing from anyone — host/power.sh has why poweroff exists nowhere.
  powerScript = mkAgent {
    name = "daedalus-power";
    runtimeInputs = [
      pkgs.systemd
      pkgs.procps # pgrep
      pkgs.util-linux # flock
      pkgs.coreutils
      pkgs.jq
      pkgs.curl # host/grafana-lib.sh
      pkgs.gnugrep
      pkgs.gnused
    ];
    vars = grafanaVars // {
      LOCKFILE = config.fleet.rebuildLock;
    };
    files = [
      ./host/lib.sh
      ./host/grafana-lib.sh
      ./host/power.sh
    ];
  };

  # The clone agent. See host/workspace-clone.sh
  # for why the ssh key never enters the container and what shape the slug
  # is held to.
  workspaceCloneScript = mkAgent {
    name = "daedalus-workspace-clone";
    runtimeInputs = workspaceRuntimeInputs;
    vars = workspaceVars;
    files = [
      ./host/lib.sh
      ./host/workspace-lib.sh
      ./host/workspace-clone.sh
    ];
  };

  # Move a pin and rebuild onto it — the one root verb here that edits nix
  # source rather than copying bytes the app rendered.
  #
  # `PINS` is the same registry the freshness probe reads, plus the update
  # policy: it is simultaneously the parse (what ref is this container on),
  # the allowlist (a container absent from it reaches no command) and the
  # lockstep table. Rendered by nix from the running config, so it cannot
  # describe a container the box does not have. The hand-moved pins ride in
  # it too, keyed by their id and marked `local`: a base the configuration
  # pins is moved exactly like a container's pin and verified by its label;
  # the rest are there so a request for one is refused by name, with the file
  # to edit, rather than as an unknown container.
  # Two agents share it (`fleet.daedalus.imageUpdater`, Daedalus 1.0 wave
  # 6.7.4): the bash verb, and the Rust driver (agent controller/image_update.rs)
  # with host/image-run.sh doing one effect per call, from the same helpers.
  imageUpdateAgent =
    files:
    mkAgent {
      inherit files;
      name = "daedalus-image-update";
      # SC2016: the trace steps are jq programs ($e, $p … are jq's variables,
      # host/update-trace.sh), as in build-agent.nix.
      excludeShellChecks = [ "SC2016" ];
      runtimeInputs = [
        pkgs.jq
        pkgs.git
        pkgs.skopeo
        pkgs.gnugrep
        pkgs.gnused
        pkgs.util-linux # setpriv, flock
        pkgs.coreutils
        pkgs.gawk # lib.sh log_errtail
        config.system.build.nixos-rebuild # the system's own: ng, named nixos-rebuild
        config.fleet.upgradeGuard.package # fleet-switch-guard (host/lib.sh)
        pkgs.openssh # git push over ssh
        pkgs.curl # host/grafana-lib.sh
      ];
      vars =
        operatorHomeVars
        // commitVars
        // grafanaVars
        // {
          VERBS_DIR = verbsDir;
          FLAKE = config.fleet.config.repo;
          # For lib.sh's site_engine_override: the agent refuses while one is set.
          SITE_DIR = config.fleet.site.path;
          PINS =
            let
              inherit (config.fleet.export.domains.images) data;
            in
            pkgs.writeText "daedalus-image-pins.json" (
              builtins.toJSON (
                data.pins
                // lib.mapAttrs (
                  _: p:
                  {
                    local = true;
                  }
                  // lib.getAttrs [
                    "repo"
                    "tag"
                    "digest"
                    "updatable"
                    "lockstep"
                    "ceremony"
                    "containers"
                    "label"
                    "pinnedIn"
                  ] p
                ) data.manual
              )
            );
          # What "still working" means for each container, for the health half
          # of verify (host/image-update.sh): the stack it belongs to (whose
          # members' scrape targets it checks, by the instance's host part) and
          # the web apps those members serve (whose gatus probes it checks).
          HEALTH = pkgs.writeText "daedalus-image-health.json" (builtins.toJSON imageHealth);
          LOCKFILE = config.fleet.rebuildLock;
          HOSTNAME = config.networking.hostName;
          OPERATOR_RUNTIME_DIR = config.fleet.operator.runtimeDir;
          PODMAN = "${pkgs.podman}/bin/podman";
        };
    };
  imageUpdateScript = imageUpdateAgent [
    ./host/lib.sh
    ./host/grafana-lib.sh
    ./host/update-trace.sh
    ./host/image-lock.sh
    ./host/image-update.sh
  ];
  imageRunScript = imageUpdateAgent [
    ./host/lib.sh
    ./host/grafana-lib.sh
    ./host/update-trace.sh
    ./host/image-run.sh
  ];

  # The same undertaker for an Apply: a run killed mid-rebuild (its timeout,
  # OOM) would otherwise leave apply-status.json `running` and the Apply
  # button refused.
  applyReaper = mkUpdateReaper {
    name = "daedalus-apply-reaper";
    statusFile = "apply-status.json";
    quietKey = "apply";
    nextSteps = "The rebuild may or may not have completed — check `journalctl -u 'daedalus-apply@*'` and `git log` in ${config.fleet.config.repo} before applying again";
  };

  # The status file's undertaker (host/update-reaper.sh). A queued batch is a
  # long run, so the unit's timeout and the app's clock are both an hour; this
  # bounds the wedge a crash leaves to seconds.
  imageUpdateReaper = mkUpdateReaper {
    name = "daedalus-image-update-reaper";
    statusFile = "image-update-status.json";
    quietKey = "image-update";
    nextSteps = "Nothing was necessarily committed — check `journalctl -u 'daedalus-image-update@*'` and `git log` in ${config.fleet.config.repo}";
  };

  # sops for the host-side secrets editor (host/secret-set.sh): a value the
  # operator typed is sealed before it is committed. Static, so the script
  # carries one binary and no libc. The container has its own — the image
  # ships one (Dockerfile, the sops stage) for Settings › Integrations ›
  # Cloudflare › Replace token.
  sopsStatic = pkgs.sops.overrideAttrs (old: {
    env = (old.env or { }) // {
      CGO_ENABLED = "0";
    };
  });

  # The token minter. host/github-token.sh opens with why the key stays here.
  githubTokenScript = mkAgent {
    name = "daedalus-github-token";
    runtimeInputs = [
      pkgs.openssl
      pkgs.curl
      pkgs.jq
      pkgs.coreutils
      pkgs.gnused # gh_redact
      pkgs.util-linux # setpriv, for lib.sh's operator-side status publish
    ];
    vars = operatorVars // {
      PEM = config.sops.secrets."github-app-pem".path;
      CLIENT_ID = githubAppField "clientId";
      OWNER = githubAppField "owner";
      # The trusted constant, never site.json's copy (platform/site.nix
      # asserts the two agree).
      OWNER_ID = config.fleet.github.expectedOwnerId;
      # The accounts besides the owner it may mint (read-only) tokens for:
      # site.json's `github.trustedAccounts`, by numeric id.
      TRUSTED_ACCOUNT_IDS = map (a: a.id) config.fleet.github.trustedAccounts;
      OUT_DIR = githubTokenDir;
    };
    files = [
      ./host/lib.sh
      ./host/github-lib.sh
      ./host/github-token.sh
    ];
  };

  # The runners' one verb, as the GitHub App. host/runner-github.sh opens with why.
  runnerGithubScript = mkAgent {
    name = "daedalus-runner-github";
    runtimeInputs = [
      pkgs.openssl
      pkgs.curl
      pkgs.jq
      pkgs.coreutils
      pkgs.findutils
      pkgs.gnused # gh_redact
      pkgs.util-linux # setpriv, for lib.sh's operator-side check
    ];
    vars = operatorVars // {
      PEM = config.sops.secrets."github-app-pem".path;
      CLIENT_ID = githubAppField "clientId";
      OWNER = githubAppField "owner";
      # The trusted constant, never site.json's copy.
      OWNER_ID = config.fleet.github.expectedOwnerId;
      # The accounts besides the owner whose repositories may have a runner:
      # site.json's `github.trustedAccounts`, as `<login>:<id>`.
      TRUSTED_ACCOUNTS = map (a: "${a.login}:${toString a.id}") config.fleet.github.trustedAccounts;
      OUT_DIR = runnerJitDir;
    };
    files = [
      ./host/lib.sh
      ./host/github-lib.sh
      ./host/runner-github.sh
    ];
  };
in
{
  inherit
    runnerGithubScript
    secretApps
    secretSetScript
    applyScript
    applyReaper
    registerScript
    registerReaper
    powerScript
    workspaceCloneScript
    imageUpdateScript
    imageRunScript
    imageUpdateReaper
    githubTokenScript
    ;
}
