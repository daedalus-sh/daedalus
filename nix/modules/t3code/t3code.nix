# T3 Code — pingdotgg's control plane for coding agents, as a server on the
# box: one place that runs Claude Code and Codex threads here and shows them in a
# browser, the desktop app or a phone (https://github.com/pingdotgg/t3code).
#
# What it is, in this box's terms: a paired device is a shell as the
# operator. T3 Code is not a sandbox and says so (its SECURITY.md): a
# session opens terminals and starts agents with the server user's
# privileges, and here that user has passwordless sudo. Everything below is
# about who can get a session, never about what one can do.
#
#   package    the maker's own build, from the list of tools: `t3code` in
#              site/tools.json says the version and its fingerprint, and it is
#              the same on every computer (platform/tools). Computers › Tools
#              moves it. Never the maker's installer, `t3 up`, `t3 service
#              install` or `t3 update`: each puts a copy of its own under ~/.t3.
#              The agents are the list's too: `claude` and `codex`.
#   unit       `t3code.service`, a system unit running as the operator with
#              the operator's login environment — the session host's
#              pattern (<engine>/nix/stacks/daedalus/session-host.nix), for
#              the same reason: its children `git push`, build and run
#              `sudo nixos-rebuild`, so no ProtectSystem or NoNewPrivileges.
#              restartIfChanged = false: every running agent turn and
#              terminal is a child, so a switch installs a new build and
#              leaves the running one alone. `sudo systemctl restart t3code`
#              applies it, when nothing is mid-turn. The page's Restart button
#              is the root verb `t3code-restart`.
#   listen     plain HTTP on every address (`0.0.0.0:<port>`), and the
#              firewall does NOT open the port: the LAN cannot reach it.
#              Two things do, and each needs a different address. Traefik:
#              a container's connection to `host.containers.internal`
#              arrives as local traffic to the LAN address (pasta does not
#              reach the host's 127.0.0.1). T3 Connect's tunnel: it only
#              ever forwards to loopback. Hence the wildcard. So
#              can every other container on the box, and so can an ssh
#              port forward — both skip the Pocket ID gate, and what stops
#              them is the second lock: a session needs a pairing token.
#   publish    `t3.<baseDomain>` through traefik, on the LAN (and through the
#              Cloudflare tunnel, module.json's `reach`), behind TWO locks:
#                1. Pocket ID forward-auth (`auth = "oidc"`, admins only).
#                   T3 has no OIDC login of its own — its sign-in is the
#                   pairing below. Nothing unauthenticated reaches
#                   the server except `healthPath`, a static icon.
#                2. T3's own pairing, per browser.
#              The gate means a BROWSER is the only client of this
#              hostname: the phone and desktop apps speak bearer tokens to
#              the API and cannot follow the gate's redirect. Through the
#              tunnel Cloudflare terminates TLS, as for every remote app
#              here: it can read this traffic, terminals included.
#   connect    T3 Connect, the operator's call (2026-11-19): the phone and
#              desktop apps cannot pass the Pocket ID gate, and Connect is
#              how they reach this server from anywhere. It is a SECOND
#              door, beside the gate and not behind it: the operator's T3
#              account signs a device in, T3's relay brokers the session,
#              and traffic comes in through a Cloudflare tunnel T3 runs
#              (`cloudflared`, a child of this unit, from the store) to
#              loopback. What keeps a stolen account or a compromised relay
#              from being a shell here is `requireConnectDeviceApproval`,
#              locked on: a device that is new must be approved from one
#              already in, or with `t3 auth connect-device approve <code>`.
#              Linked once, by the operator: `t3 connect link --headless`
#              (a URL and a code to approve with the account), then a
#              restart. `t3 connect status` checks it; `t3 connect unlink`
#              closes the door. Never `t3 up`: it installs a service of
#              its own. Linking also turns on publishing thread and project
#              titles to the relay for phone notifications (Settings ›
#              Sharing & access turns that off).
#   pairing    `t3 pair` on the box (as the operator) prints a one-time
#              token; paste it at `https://t3.<baseDomain>` once signed in.
#              The URL and QR it prints name the plain-HTTP address, which
#              nothing off the box can reach. A paired browser stays signed
#              in for 30 days of use and can mint tokens for further ones
#              (Settings › Sharing & access, which also lists and revokes
#              them). The token `t3 serve` prints at every start is kept
#              out of the journal (assets/serve.sh).
#   policy     /etc/t3code/policy.json, T3's managed policy, read at start
#              and enforced by the server for every client; it refuses to
#              start on a policy it cannot fully enforce. It turns off
#              product telemetry, webhook tasks, cookie import, the updater
#              and the agents' updating by itself (the list owns both
#              binaries), guest links and the
#              agent's device access; allows Claude alone and
#              pins its binary to the list's. `maxRuntimeMode` is
#              `full-access`, the operator's call: nothing is ruled out,
#              and new threads still START in `auto` unless one is given
#              more. Naming a ceiling at all keeps the provider's launch
#              arguments and environment coming from the policy alone. Change the file, then
#              `t3 policy check` it before a rebuild: the server refuses to
#              start on a key it does not know.
#   browser    T3's browser tabs: a headless Chrome on THIS box that an agent
#              drives (open, click, read, screenshot) and a paired browser
#              watches as a stream and can take over. It runs as the
#              operator in the host network, sandbox on, and nothing fences
#              where it goes: it reaches the internet, the LAN and every
#              loopback service, as a shell already does. Profiles (cookies
#              included) persist under `userdata/server-browser`. The binary
#              is the store's (`chromeShell` below, and why).
#   state      `<stateRoot>/t3code` (T3CODE_HOME): the sqlite database with
#              threads AND the sessions of every paired device, settings,
#              logs. Snapshotted and mirrored with the rest of stateRoot.
#              `T3CODE_HOME` is also in the system environment so `t3 pair`
#              and `t3 policy show` in a shell find the running server.
#   projects   `t3code-projects.service`: every workspace the control plane
#              keeps (and the config checkout) is a T3 project, added when
#              the server starts and whenever the workspace list is
#              rewritten — so cloning a repo in Daedalus is what makes it
#              codeable here. A workspace switched off on System ›
#              T3 Code (site.json `modules.hiddenProjects.t3code`) is never
#              added, and is removed while it holds no thread; nothing else
#              is ever removed (assets/projects.sh).
#   status     `t3code-status.timer`, every two minutes: one JSON file under
#              /run/t3code with the running version, projects, threads
#              (running, waiting on a person), paired devices and unspent
#              pairing links. Daedalus's System › T3 Code reads it through
#              a read-only mount; no T3 credential enters that container.
#              Both units reach the API with a read-only session of their
#              own, kept in machine state (assets/lib.sh).
#
# The web client is served by the server itself, so the two never disagree
# on a version.
#
# The host brings:
#   fleet.modules.t3code.enable          the switch (default off, as every catalog module)
#   `t3code`, `claude-code` and `codex` in site/tools.json, on this computer (`home`)
{
  config,
  lib,
  nixpkgs-unstable,
  pkgs,
  utils,
  ...
}:

let
  cfg = config.fleet.modules.t3code;
  op = config.fleet.operator;

  unstable = import nixpkgs-unstable {
    inherit (pkgs.stdenv.hostPlatform) system;
    config.allowUnfree = true;
  };
  package =
    config.fleet.tools.packages.t3code
      or (throw "T3 Code runs here, and site/tools.json does not put it on this computer (`home`)");

  stateDir = "${config.fleet.stateRoot}/t3code";

  # What the maker's build has to be told here.
  toolEnv = {
    # The tunnel client T3 would otherwise download into its home: the
    # store's.
    T3CODE_CLOUDFLARED_PATH = lib.getExe unstable.cloudflared;
  };
  hostname = "t3.${config.fleet.baseDomain}";

  # T3's browser. The server wants ONE exact Chrome for Testing build
  # (`chrome-headless-shell`, the version its source pins) at a fixed path under
  # T3CODE_HOME, and fetches it there on first use; nothing lets it be pointed
  # elsewhere. A downloaded binary cannot start on NixOS, so the same build
  # comes from the store, patched to find its libraries, and each start of the
  # server links it under the version its T3 names (assets/serve.sh): T3 finds
  # the file in place and fetches nothing. Chrome's own version moves here; a
  # T3 that names another one gets this one.
  chromeVersion = "158.0.8127.88";
  chromeShell = unstable.stdenv.mkDerivation {
    pname = "t3code-chrome-headless-shell";
    version = chromeVersion;
    src = unstable.fetchzip {
      url = "https://storage.googleapis.com/chrome-for-testing-public/${chromeVersion}/linux64/chrome-headless-shell-linux64.zip";
      sha256 = "1p7vg1ljcqv1vfh5vm1jahbgvkp13brcac6zijb9xqpypi98h348";
    };
    nativeBuildInputs = [ unstable.autoPatchelfHook ];
    buildInputs = with unstable; [
      alsa-lib
      at-spi2-atk
      cairo
      cups
      dbus
      expat
      glib
      libgbm
      libx11
      libxcb
      libxcomposite
      libxdamage
      libxext
      libxfixes
      libxkbcommon
      libxrandr
      nspr
      nss
      pango
      stdenv.cc.cc.lib
      systemd
    ];
    dontConfigure = true;
    dontBuild = true;
    installPhase = "mkdir -p $out && cp -r . $out/";
  };
  # The Chrome versions this T3 names, one a line. None: T3 changed how it
  # names them, and its browser tabs would miss silently.
  chromeWanted = pkgs.runCommand "t3code-chrome-versions" { } ''
    grep -rahoE '1[0-9]{2}\.0\.[0-9]{4}\.[0-9]{1,3}' ${package}/libexec/t3code/*/t3 | sort -u >$out || true
    if [ ! -s $out ]; then
      echo "T3 Code ${package.version} names no Chrome version where t3code.nix looks" >&2
      exit 1
    fi
  '';

  # What the two glue units keep for themselves: the read-only session they
  # reach the server's API with (assets/lib.sh).
  readerFile = "${config.fleet.machineState}/t3code/reader";

  # The status file the control plane reads (assets/status.sh). /run: derived
  # state, rewritten every two minutes, gone on reboot.
  runDir = "/run/t3code";

  # The control plane's published workspace list (its workspace-lib.sh writes
  # it on every clone and sync). The engine has no option for the path; it is
  # the same /run contract its own units read.
  workspacesFile = "/run/daedalus-workspaces/workspaces.json";
  projectsRoot = "${op.home}/projects";

  # The workspaces switched off on System › T3 Code (site.json
  # `modules.hiddenProjects.t3code`): one root per line, never added, and
  # removed from T3 while they hold no thread.
  hiddenFile = pkgs.writeText "t3code-hidden-projects" (
    lib.concatLines (config.fleet.site.hiddenProjects.t3code or [ ])
  );

  unlocked = value: {
    inherit value;
    locked = false;
  };

  policy = {
    schemaVersion = 1;
    organization = config.networking.hostName;
    settings = {
      defaultRuntimeMode = unlocked "auto";
      # One checkout per repo, work on main: a thread runs in the project's
      # own directory unless a worktree is asked for.
      defaultThreadEnvMode = unlocked "local";
      addProjectBaseDirectory = unlocked projectsRoot;
      # Upstream's own default for Claude. Without one, `t3 thread start`
      # (and anything scripted on it) has to name a model every time.
      defaultModelSelection = unlocked {
        instanceId = "claudeAgent";
        model = "claude-opus-5-6";
      };
      # Upstream fetches every repo each 30 s; twenty-odd repos do not need it.
      automaticGitFetchInterval = unlocked 300000;
      "storageCleanup.logsAfterDays" = unlocked 30;
      # Upstream's default, said out loud: agents may use the browser.
      enableAgentBrowserAccess = unlocked true;
      # Links to the operator's other machines (their call, 2026-11-20): an
      # agent here, or an outside one signed in here, can start and follow
      # work on a linked machine. A link is made by hand, with a pairing
      # code from the other side, and lasts 30 days.
      linkedEnvironmentsEnabled = unlocked true;
    }
    // {
      # T3 Connect only with a say over each new device (see the header).
      requireConnectDeviceApproval = {
        value = true;
        locked = true;
      };
    }
    //
      lib.genAttrs
        [
          "guestSharingEnabled"
          "enableAgentDeviceAccess"
          "enableDeviceSupport"
          # Moves the agents by itself; the list of tools does that. Its checks
          # stay on: they also bring the maker's new models to the menu.
          "autoUpdateProviders"
        ]
        (_: {
          value = false;
          locked = true;
        });
    limits = {
      # No mode is ruled out (the operator's call, 2026-11-20): full access,
      # which is Claude Code with its permission checks bypassed, is there
      # for a thread, for an agent's own threads and for an outside agent
      # granted that level. Named rather than left out because a ceiling,
      # even the highest, keeps the provider's launch arguments and
      # environment coming from this file alone.
      maxRuntimeMode = "full-access";
      clients = [ "remote" ];
      telemetry = false;
      webhookTasks = false;
      browserCookieImport = false;
      providers = {
        allowedDrivers = [
          "claudeAgent"
          "codex"
        ];
        # OpenAI's Codex CLI (the list's). No homePath: it reads the
        # operator's own ~/.codex, so `codex login --device-auth` in a shell
        # is the sign-in T3 uses (the unit runs as the operator, HOME set).
        instances.codex = {
          locked = true;
          binaryPath = "/run/current-system/sw/bin/codex";
        };
        instances.claudeAgent = {
          locked = true;
          binaryPath = "/run/current-system/sw/bin/claude";
          # Claude in Chrome: the operator's Chrome extension answers a
          # session on this box (claude.ai relays it; tested 2026-12-07).
          # Locked like the rest, so it is set here, not in T3's UI.
          launchArgs = "--chrome";
          # Task lists in a thread (upstream's providers-claude doc).
          environment = [
            {
              name = "CLAUDE_CODE_ENABLE_TODO_TOOLS";
              value = "1";
            }
          ];
        };
      };
      updates = {
        mode = "off";
        allowNightly = false;
      };
    };
  };

  serve = pkgs.writeShellApplication {
    name = "t3code-serve";
    runtimeInputs = [
      package
      pkgs.coreutils
      pkgs.gnugrep
    ];
    runtimeEnv = {
      CHROME = chromeShell;
      CHROME_WANTED = chromeWanted;
    };
    # The operator's PATH comes from the unit and must stay in front.
    inheritPath = true;
    text = builtins.readFile ./assets/serve.sh;
  };

  glue =
    name:
    pkgs.writeShellApplication {
      name = "t3code-${name}";
      runtimeInputs = [
        package
        pkgs.coreutils
        pkgs.curl
        pkgs.gnugrep
        pkgs.jq
      ];
      text = builtins.readFile ./assets/lib.sh + builtins.readFile ./assets/${name}.sh;
    };

  glueUnit = {
    after = [ "t3code.service" ];
    environment = {
      HOME = op.home;
      T3CODE_HOME = stateDir;
      T3CODE_READER = readerFile;
      T3CODE_TELEMETRY_ENABLED = "false";
      # The CLI logs to stdout; these units parse it.
      T3CODE_LOG_LEVEL = "Error";
    };
    serviceConfig = {
      Type = "oneshot";
      User = op.user;
      Group = op.group;
      UMask = "0022";
    };
  };

in
{
  options.fleet.modules.t3code = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "T3 Code: a web, desktop and phone front for the Claude Code on this box.";
    };

    port = lib.mkOption {
      type = lib.types.port;
      default = 3773;
      description = ''
        The port the T3 Code server listens on, on the LAN address. Never
        opened in the firewall: traefik is the way in.
      '';
    };
  };

  config = lib.mkIf cfg.enable (
    lib.mkMerge [
      {
        # `t3 pair`, `t3 policy show`, `t3 auth …` in the operator's shell.
        environment.variables = {
          T3CODE_HOME = stateDir;
          T3CODE_TELEMETRY_ENABLED = "false";
        }
        // toolEnv;

        environment.etc."t3code/policy.json".text = builtins.toJSON policy;

        systemd.tmpfiles.rules = [
          "d ${stateDir} 0700 ${op.user} ${op.group} -"
          "d ${dirOf readerFile} 0700 ${op.user} ${op.group} -"
          "d ${runDir} 0755 ${op.user} ${op.group} -"
          "d ${stateDir}/tools 0755 ${op.user} ${op.group} -"
          "d ${stateDir}/tools/chrome-headless-shell 0755 ${op.user} ${op.group} -"
          "d ${stateDir}/tools/chrome-headless-shell/linux64 0755 ${op.user} ${op.group} -"
        ];

        fleet.webApps.t3code = {
          inherit hostname;
          # A host service — no container DNS name to dial. See the header.
          serviceUrl = "http://host.containers.internal:${toString cfg.port}";
          auth = "oidc";
          # The manifest's route says where it is reached (module.json, `reach`);
          # the module inventory holds the two to the same answer.
          exposeRemotely = config.fleet.moduleDefinitions.t3code.native.routes.t3code.reach == "tunnel";
          # The one path that skips the gate: a static icon the server itself
          # serves, so it proves the upstream and tells a stranger nothing.
          healthPath = config.fleet.moduleDefinitions.t3code.native.routes.t3code.probe;
        };

        fleet.ssoClients.t3code = {
          displayName = "T3 Code";
          description = "Claude Code threads on this server";
        };

        fleet.monitoredJobs = {
          t3code = { };
          t3code-projects = { };
          t3code-projects-hidden = { };
          t3code-status = { };
        };

        systemd.services.t3code = {
          description = "T3 Code server: Claude Code threads for paired devices";
          wantedBy = [ "multi-user.target" ];
          wants = [ "network-online.target" ];
          after = [ "network-online.target" ];
          restartIfChanged = false;
          # The operator's PATH, as an ssh login gets it (wrappers first, for sudo).
          path = [
            "/run/wrappers"
            "/etc/profiles/per-user/${op.user}"
            "/run/current-system/sw"
          ];
          environment = {
            HOME = op.home;
            USER = op.user;
            LOGNAME = op.user;
            SHELL = utils.toShellPath config.users.users.${op.user}.shell;
            LANG = config.i18n.defaultLocale;
            XDG_RUNTIME_DIR = op.runtimeDir;
            T3CODE_HOME = stateDir;
            T3CODE_HOST = "0.0.0.0";
            T3CODE_PORT = toString cfg.port;
            T3CODE_NO_BROWSER = "true";
            # The policy says so too; this covers a start the policy has not
            # been read for yet.
            T3CODE_TELEMETRY_ENABLED = "false";
          }
          // toolEnv;
          unitConfig.RequiresMountsFor = [ stateDir ];
          serviceConfig = {
            Type = "simple";
            User = op.user;
            Group = op.group;
            WorkingDirectory = op.home;
            UMask = "0022";
            ExecStart = lib.getExe serve;
            # What the server returns when it is asked to stop: a clean stop,
            # not a failure to mail about.
            SuccessExitStatus = 130;
            Restart = "always";
            RestartSec = "5s";
            # The soft limit. The hard one stays systemd's default: an agent's
            # `podman exec` sets the container's own limits (Podman 6) and may
            # not raise past the caller's.
            LimitNOFILE = "8192:524288";
          };
        };

        # ── projects: every workspace is a T3 project ────────────────────────
        # Runs when the server starts and whenever the control plane rewrites
        # its workspace list (a clone, and every sync), so a repo cloned from
        # Daedalus is in T3 within seconds. assets/projects.sh has the rules.
        systemd.services.t3code-projects = lib.recursiveUpdate glueUnit {
          description = "Register the box's project workspaces in T3 Code";
          wantedBy = [ "t3code.service" ];
          # The list is rewritten every half hour whether or not it changed.
          startLimitIntervalSec = 0;
          environment = {
            WORKSPACES_FILE = workspacesFile;
            # The config checkout is not a workspace, and is worked on most.
            EXTRA_ROOTS = config.fleet.config.repo;
            HIDDEN_FILE = hiddenFile;
          };
          serviceConfig.ExecStart = lib.getExe (glue "projects");
        };
        # An Apply that moves a switch changes the list, but a switch skips a
        # oneshot that is not running. This one stays up, so the switch
        # restarts it when the list changes, and it starts the sync.
        systemd.services.t3code-projects-hidden = {
          description = "Re-sync T3 Code projects when the hidden list changes";
          wantedBy = [ "multi-user.target" ];
          after = [ "t3code.service" ];
          restartTriggers = [ hiddenFile ];
          serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
            ExecStart = "${config.systemd.package}/bin/systemctl start --no-block t3code-projects.service";
          };
        };
        systemd.paths.t3code-projects = {
          description = "Watch the control plane's workspace list for T3 Code";
          wantedBy = [ "paths.target" ];
          pathConfig.PathChanged = workspacesFile;
        };

        # ── status: what the control plane shows ─────────────────────────────
        systemd.services.t3code-status = lib.recursiveUpdate glueUnit {
          description = "Publish T3 Code's status for the control plane";
          environment = {
            STATUS_FILE = "${runDir}/status.json";
            T3CODE_INSTALLED = package.version;
          };
          serviceConfig.ExecStart = lib.getExe (glue "status");
        };
        systemd.timers.t3code-status = {
          wantedBy = [ "timers.target" ];
          timerConfig = {
            OnBootSec = "1min";
            OnUnitActiveSec = "2min";
            AccuracySec = "10s";
          };
        };

        # The page's Restart button: the only way a new build or policy takes
        # over, and it ends every running turn — the page says how many.
        systemd.services.t3code-restart = {
          description = "Restart T3 Code on daedalus's behalf";
          serviceConfig = {
            Type = "oneshot";
            ExecStart = "${config.systemd.package}/bin/systemctl restart t3code.service";
            ExecStartPost = "${config.systemd.package}/bin/systemctl start --no-block t3code-status.service";
            TimeoutStartSec = "2min";
          };
        };
      }

      # The page: the status file and the installed version. No T3 credential
      # goes to the controller.
      (lib.mkIf config.fleet.modules.daedalus.enable {
        fleet.dashboard.t3code.env = {
          T3CODE_STATUS_FILE = "${runDir}/status.json";
        };

        fleet.daedalus.rootVerbs.t3code-restart = {
          unit = "t3code-restart.service";
          description = "Restart T3 Code (ends its running turns)";
          timeoutSec = 150;
        };
      })
    ]
  );
}
