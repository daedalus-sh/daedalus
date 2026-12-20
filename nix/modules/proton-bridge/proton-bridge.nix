# proton-bridge — Proton Mail Bridge, headless: the Proton mailbox as IMAP and
# SMTP for exactly one client, the Proton Mail MCP server, which will join this
# container's network namespace. Nothing else can reach it, by design. Built
# from what Bridge v3.27.1's source actually does (read 2026-10-30); the
# line references below are to that tag.
#
# ── where the binary comes from ────────────────────────────────────────
#
# nixpkgs' `protonmail-bridge`: Proton's source at the release tag, the
# source and the Go modules pinned by hash, built by the same channel the
# rest of the OS comes from. It builds only `cmd/Desktop-Bridge`, so there
# is no launcher (the piece that would exec self-downloaded updates) and no
# Sentry DSN (no crash reports leave the box). Proton supports only its own
# packages; a third-party build is ours to answer for.
#
# Pinned by the host, not taken from nixos-unstable: `release.version` and
# its two hashes move together, by hand, with the release notes read. Bump:
# set the version, set both hashes to lib.fakeHash, build, paste what each
# mismatch reports. System › Updates shows the gap to upstream (the host's
# fleet.manualPins.proton-bridge). Don't let it lag: Proton retires old versions server-side at will
# (API code 5003, every call refused, "please update") and publishes no
# support window.
#
# The image is nix-built too (dockerTools.streamLayeredImage, loaded by the
# unit through `imageStream`): Bridge, pass, gnupg, docker-credential-pass,
# CA certificates. No distro base, no registry.
#
# ── network: loopback only, and a fence ────────────────────────────────
#
# Bridge binds IMAP (1143) and SMTP (1025) to 127.0.0.1, a Go const
# (internal/constants/constants.go:71) with no flag to change it. Every
# community image puts a forwarder on 0.0.0.0 in front of it; this stack
# doesn't. Proton has never tested Bridge against a hostile local client
# (proton-bridge PR #270), and the ports show it: an IMAP/SMTP login as
# `crash@bandicoot` panics Bridge before any password check
# (services/useridentity/state.go:231), SMTP accepts AUTH without TLS, and
# the one Bridge password per account grants read, send and permanent
# delete. So the only client shares this namespace and dials 127.0.0.1.
#
# A podman bridge isolates nothing on this box (see hermes-agent's header),
# so an idle owner installs the shared fence before either tenant starts.
# The timer reconciles the same atomic ruleset every minute.
#   in : with a client (fleet.modules.proton-bridge.client), the gateway's
#        fixed address to the client's port; nothing else new
#   out: loopback, replies; the client's uid NOTHING more (it holds the
#        Bridge password and needs no route out); then for Bridge: DNS to
#        the bridge gateway, every private / link-local / CGNAT /
#        multicast range REJECTED, then the internet (mail-api.proton.me,
#        and an hourly version check at proton.me that cannot be switched
#        off)
#   v6 : dropped, and disabled by sysctl
# `proton-mail` is a bridge of its own with a pinned subnet, so the gateway
# the rules name cannot move and litellm can later take a fixed address.
#
# ── the keychain, and why the vault is safe at rest ────────────────────
#
# Bridge keeps everything (the session's refresh token, the passphrase that
# unlocks the account's PGP keys, the Bridge password, the cache key) in
# vault.enc, AES-256-GCM under sha256 of a 32-byte key it fetches from a
# keychain. Two traps in that:
#   - no keychain does not stop it: it falls back to a vault keyed by
#     sha256(""), i.e. plaintext (internal/app/vault.go). A keychain item
#     that goes missing makes it mint a new key and wipe the vault.
#   - it logs hex(sha256(key)), the AES key itself, at Info on every start
#     (app/vault.go:213), and the default level is debug. Hence
#     `--log-level warn`, and the log directory on tmpfs regardless.
# Community images keep an unprotected gpg key beside the pass store, which
# protects nothing. Here the key is BRIDGE_VAULT_KEY in env.sops, generated
# once (`head -c 32 /dev/urandom | base64`). The entrypoint builds a
# throwaway gpg key and pass store on tmpfs at every start, stores the key
# through the same docker-credential-helpers backend Bridge reads it with,
# checks it reads back, and only then starts Bridge. Nothing on disk
# opens the vault without env.sops.
#
# Changing BRIDGE_VAULT_KEY makes the old vault unreadable: Bridge resets
# it, and the account needs a fresh login (with a new Bridge password and
# a new TLS certificate for the MCP to pin).
#
# ── state ──────────────────────────────────────────────────────────────
#
# /var/lib/proton-bridge, on the root dataset: outside every snapshot and
# outside the backup mirror, deliberately. It holds vault.enc (sealed, above), the
# message cache (encrypted under a key in the vault) and gluon's SQLite
# index, whose subjects and addresses are PLAINTEXT. None of it needs a
# backup: a login and a re-sync rebuild all of it from Proton. Container uid
# 2001 (host 102000) owns it, mode 0700.
#
# ── the supervisor, and what the Communications page reads ─────────────
#
# Bridge runs in its gRPC mode under bridge-supervisor (supervisor/main.go,
# built inside Bridge's tree), the only mode that reports anything. The
# supervisor holds the event stream (Bridge quits when that client goes),
# converges the settings at every start — automatic updates off (no
# launcher here to run them), telemetry off, no autostart file, IMAP and
# SMTP on SSL (the STARTTLS listeners accept a plaintext login) — and
# writes /run/proton-bridge-status/status.json (schema v2): version,
# connectivity, Bridge's settings, the cache's size on disk, each account's
# state, addresses, storage and sync, the last 30 events, and what the
# account's mailbox holds — folder and label counts, 30 days of mail per day,
# top senders, the newest INBOX messages. That last part it reads every five
# minutes and after each sync through Bridge's own IMAP listener on loopback,
# always read-only (EXAMINE). Subjects and senders make the file the
# operator's alone (0640 in a setgid 2750 directory); never a password.
# Daedalus mounts the directory read-only (fleet.dashboard), so nothing
# outside this container can ask Bridge anything. The gRPC token, which
# amounts to code execution as Bridge's user, never leaves the supervisor;
# the Bridge password it is handed for the IMAP read is written nowhere.
#
# The supervisor also serves 127.0.0.1:1189 GET /v1/account (creds.go): the
# IMAP/SMTP endpoints, Bridge's certificate (for pinning; the exported key
# is deleted at once) and the account's Bridge password, read from Bridge
# per request. Its one client is the host's MCP server
# (fleet.modules.proton-bridge.client), which joins this network namespace; loopback, so
# only the two programs in the namespace can reach it.
#
# ── logging in ─────────────────────────────────────────────────────────
#
# Once, from an SSH terminal:
#   sudo proton-bridge-cli
# It stops the service, opens Bridge's shell over the same state, and
# starts the service again on exit. In the shell:
#   login    Proton username, password, then the 2FA code (TOTP: a
#            security-key-only account cannot log in headless unless
#            Proton's remote flag allows it). If Proton asks for human
#            verification it prints a URL to open in any browser, then ENTER.
#   info     the IMAP/SMTP settings and the Bridge password: type it into
#            the MCP's env.sops, never paste it anywhere else
#   exit     leaving mid-sync is fine: the service resumes it
# A login lasts until the session is revoked (password change, "sign out
# everywhere"); then do it again. Bridge needs a paid plan.
#
# ── behaviour worth knowing ────────────────────────────────────────────
#
# - When Proton's API is unreachable Bridge CLOSES its listeners and reopens
#   them on reconnect: the client sees ECONNREFUSED, not a hang.
# - Bridge has no SIGTERM handling; the supervisor turns a stop into a gRPC
#   Quit (hence --stop-timeout). A crash ends the container, and podman
#   owns restarts. `--init` reaps the gpg/pass children Bridge spawns.
# - Its IMAP listener can wedge: connections accepted, LOGIN never answered,
#   the process and the gRPC stream both alive. proton-bridge-imap-watch (a
#   five-minute timer, assets/imap-watch.sh) reads the supervisor's mailbox
#   read from status.json and restarts the unit, which takes the client with
#   it; three restarts without a good read and it fails once, which mails.
# - One instance per state directory (a lock in the cache dir), which is
#   why proton-bridge-cli stops the service first.
# - Logs: warnings and errors go to stdout → Loki, stack="proton-bridge".
#
# The host brings:
#   fleet.modules.proton-bridge.enable    the switch (default off, as every catalog module)
#   fleet.modules.proton-bridge.release   version, hash, vendorHash of the Bridge release
#   fleet.manualPins.proton-bridge        its Updates row (version, upstream ProtonMail/proton-bridge,
#                                         containers [ "proton-bridge" ]), beside the values
#   fleet.modules.proton-bridge.client    optional: the one client sharing the namespace; its
#                                         container joins `proton-bridge-netns` and its unit
#                                         takes `clientService`
#   site/vault/modules/proton-bridge/env.sops   BRIDGE_VAULT_KEY
#   site/network.json                     the bridge `proton-mail` (a /24) and, with a client,
#                                         the peer `proton-mail.litellm`

{
  config,
  lib,
  pkgs,
  enginePath,
  mkDotenvSecret,
  mkRootlessContainer,
  ...
}:

let
  cfg = config.fleet.modules.proton-bridge;
  # Release notes: github.com/ProtonMail/proton-bridge/releases. The host's
  # three values move together (see the header).
  bridgeVersion = cfg.release.version;
  bridge =
    lib.warnIf (lib.versionAtLeast pkgs.protonmail-bridge.version bridgeVersion)
      "proton-bridge.nix: stock protonmail-bridge (${pkgs.protonmail-bridge.version}) has reached the pinned ${bridgeVersion}; the override can go"
      (
        pkgs.protonmail-bridge.overrideAttrs (
          finalAttrs: _: {
            version = bridgeVersion;
            src = pkgs.fetchFromGitHub {
              owner = "ProtonMail";
              repo = "proton-bridge";
              rev = "v${finalAttrs.version}";
              inherit (cfg.release) hash;
            };
            inherit (cfg.release) vendorHash;
          }
        )
      );

  # supervisor/main.go, compiled inside Bridge's own tree: it imports the
  # generated gRPC client of this very release, and every module it needs is
  # one Bridge already pins, so the vendor hash is Bridge's.
  supervisor = bridge.overrideAttrs (_: {
    pname = "proton-bridge-supervisor";
    subPackages = [ "cmd/bridge-supervisor" ];
    postPatch = ''
      mkdir -p cmd/bridge-supervisor
      cp ${./supervisor}/*.go cmd/bridge-supervisor/
    '';
    postInstall = "";
    meta.mainProgram = "bridge-supervisor";
  });

  # What Bridge reports Proton's API as its platform (the desktop app sends
  # the OS's name), and the os-release it reads.
  platform = "NixOS ${config.system.nixos.release}";

  # pass without its clipboard and dmenu extras (X11, Wayland): only the
  # store is used.
  pass = pkgs.pass.override {
    x11Support = false;
    waylandSupport = false;
    dmenuSupport = false;
  };

  uid = 2001; # container uid -> host 102000; no other stack uses it
  stateDir = "/var/lib/proton-bridge";
  # tmpfs; not /run/proton-bridge, which is the unit's own RuntimeDirectory
  # and goes whenever the container stops.
  statusDir = "/run/proton-bridge-status";
  unit = "podman-proton-bridge.service";

  network = "proton-mail";
  subnet = config.fleet.allocations.subnets."proton-mail";
  gateway = config.fleet.allocations.gateway24 network; # aardvark, the only DNS the fence allows

  # The host's one client (an MCP server) shares this namespace. Its port is
  # the fence's one opening, for litellm at a fixed address on this bridge;
  # its uid may send nothing but replies (the rules below).
  mcp = cfg.client != null;
  mcpUid = cfg.client.uid;
  mcpPort = cfg.client.port;
  litellmIp = config.fleet.allocations.peer "proton-mail" "litellm";

  entrypoint = pkgs.writeShellApplication {
    name = "proton-bridge-entrypoint";
    runtimeInputs = [
      bridge
      supervisor
      pass
      pkgs.gnupg
      pkgs.docker-credential-helpers
      pkgs.coreutils
      pkgs.gawk
    ];
    text = ''
      STATE=/state
      SCRATCH=/tmp/bridge
      STATUS_FILE=/status/status.json
      BRIDGE_PLATFORM=${lib.escapeShellArg platform}

      ${builtins.readFile ./assets/entrypoint.sh}
    '';
  };

  imageStream = pkgs.dockerTools.streamLayeredImage {
    name = "localhost/proton-bridge";
    contents = [ pkgs.cacert ];
    # Mount points for --read-only's tmpfs; a passwd entry so gpg and pass
    # find a name and a home for the uid; an os-release, without which
    # Bridge logs an error at every hourly update check.
    extraCommands = ''
      mkdir -p -m 1777 tmp
      mkdir -p run var/tmp etc state status
      echo 'bridge:x:${toString uid}:${toString uid}:Proton Mail Bridge:/tmp/bridge/home:/sbin/nologin' > etc/passwd
      echo 'bridge:x:${toString uid}:' > etc/group
      printf '%s\n' 'NAME=NixOS' 'ID=nixos' 'VERSION_ID="${config.system.nixos.release}"' \
        'PRETTY_NAME="${platform}"' > etc/os-release
    '';
    config = {
      Entrypoint = [ (lib.getExe entrypoint) ];
      Cmd = [ "run" ];
      User = "${toString uid}:${toString uid}";
      Env = [ "SSL_CERT_FILE=${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt" ];
    };
  };
  image = "${imageStream.imageName}:${imageStream.imageTag}";

  # The run options the service and proton-bridge-cli share, so the shell
  # sees exactly the state, user and limits the service does.
  hardening = [
    "--cap-drop=ALL"
    "--read-only"
    "--init"
    # Bridge sizes its sync buffers from HOST memory (up to half of it), not
    # the cgroup's; 2 GiB is its default ceiling. Swap equal to memory: see
    # the --memory-swap trap in the monitoring rule.
    "--memory=3g"
    "--memory-swap=3g"
    "--pids-limit=512"
    "--sysctl=net.ipv6.conf.all.disable_ipv6=1"
    # The supervisor asks Bridge to quit and waits up to 15 s for it.
    "--stop-timeout=25"
  ];
  envFile = config.sops.secrets."proton-bridge-env".path;
  cliArgs = [
    "--user=${toString uid}:${toString uid}"
    "--security-opt=no-new-privileges:true"
    "--volume=${stateDir}:/state"
    "--env-file=${envFile}"
  ]
  ++ hardening;

  owner = "proton-bridge-netns";
  fence = (import (enginePath + "/platform/lib/fence.nix") { inherit pkgs; }).mkOwner {
    name = owner;
    tenants = config.fleet.networkGroups.${owner}.tenants;
    policy = {
      inbound = lib.optional mcp {
        address = litellmIp;
        port = mcpPort;
      };
      members = [
        {
          inherit uid;
          internet = true;
          peers =
            map
              (proto: {
                address = gateway;
                port = 53;
                inherit proto;
              })
              [
                "tcp"
                "udp"
              ];
        }
      ]
      ++ lib.optional mcp { uid = mcpUid; };
    };
  };
  fenceCheck = pkgs.writeShellApplication {
    name = "proton-bridge-fence-check";
    runtimeInputs = [ config.systemd.package ];
    text = ''
      if systemctl is-active --quiet podman-${owner}.service; then
        exec ${lib.getExe fence.load}
      fi
    '';
  };

  imapWatch = pkgs.writeShellApplication {
    name = "proton-bridge-imap-watch";
    runtimeInputs = [
      config.systemd.package
      pkgs.jq
      pkgs.coreutils
    ];
    text = ''
      STATUS_FILE=${statusDir}/status.json
      UNIT=${unit}
      STATE_DIR=/run/proton-bridge-imap-watch

      ${builtins.readFile ./assets/imap-watch.sh}
    '';
  };

  cli = pkgs.writeShellApplication {
    name = "proton-bridge-cli";
    runtimeInputs = [
      config.systemd.package
      pkgs.podman
      pkgs.util-linux # runuser
      pkgs.coreutils
    ];
    text = ''
      UNIT=${unit}
      OPERATOR=${lib.escapeShellArg config.fleet.operator.user}
      RUNTIME_DIR=${lib.escapeShellArg config.fleet.operator.runtimeDir}
      IMAGE=${lib.escapeShellArg image}
      IMAGE_STREAM=${imageStream}
      RUN_ARGS=(${lib.escapeShellArgs cliArgs})

      ${builtins.readFile ./assets/cli.sh}
    '';
  };
in
{
  options.fleet.modules.proton-bridge = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "Proton Mail Bridge, headless: the Proton mailbox as loopback IMAP/SMTP for one client in its namespace.";
    };

    release = {
      version = lib.mkOption {
        type = lib.types.str;
        example = "3.27.2";
        description = ''
          The Bridge release built from nixpkgs' recipe. No default: Proton
          retires old versions server-side at will, so the host keeps it
          current, with its row on System › Updates
          (`fleet.manualPins.proton-bridge`, which the host defines beside it).
        '';
      };
      hash = lib.mkOption {
        type = lib.types.str;
        example = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        description = "SRI hash of the release's source tree (fetchFromGitHub).";
      };
      vendorHash = lib.mkOption {
        type = lib.types.str;
        example = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        description = "SRI hash of the release's Go modules.";
      };
    };

    client = lib.mkOption {
      type = lib.types.nullOr (
        lib.types.submodule {
          options = {
            name = lib.mkOption {
              type = lib.types.str;
              description = "The client's container, and the alias the gateway dials it by on the bridge.";
            };
            uid = lib.mkOption {
              type = lib.types.int;
              description = "The container uid the fence lets send nothing but replies.";
            };
            port = lib.mkOption {
              type = lib.types.port;
              description = "The client's port: the fence's one opening, for the gateway's fixed address.";
            };
          };
        }
      );
      default = null;
      description = ''
        The one program that shares Bridge's network namespace (an MCP server
        the host runs). Null: none, and the fence admits nothing from outside.
        The host defines the client's container (`join` the namespace owner)
        and gives its unit `clientService`.
      '';
    };

    clientService = lib.mkOption {
      type = lib.types.attrsOf lib.types.anything;
      readOnly = true;
      internal = true;
      description = "What the client's unit takes from the fence: ordered after the namespace owner and the fence, stopped and started with Bridge.";
    };
  };

  config = lib.mkIf cfg.enable {
    fleet.modules.proton-bridge.clientService = fence.tenantService // {
      partOf = fence.tenantService.partOf ++ [ unit ];
      wantedBy = fence.tenantService.wantedBy ++ [ unit ];
    };

    # Mail content: the log viewer never lists Proton containers or stacks.
    fleet.daedalus.viewer.privatePrefixes = [ "proton" ];
    fleet.daedalus.metricInputs = {
      "communications.proton.metrics" = "PROTON_METRICS";
      "communications.proton.loki" = "PROTON_LOGS";
    };
    # The release's row on System › Updates (fleet.manualPins.proton-bridge)
    # is the host's, beside the three values it names: its file is where a
    # bump is made.

    fleet.bridgeSubnets.${network} = subnet;
    # With a client: litellm reaches it by its name, from the one address the
    # fence admits.
    fleet.networkRuns = {
      proton-bridge.attachments = [ ];
      ${owner}.attachments = [ (if mcp then "${network}:alias=${cfg.client.name}" else network) ];
    }
    // lib.optionalAttrs (mcp && config.fleet.modules.litellm.enable) {
      litellm.attachments = [ "${network}:ip=${litellmIp}" ];
    };

    fleet.statePaths = {
      ${stateDir} = {
        inherit uid;
        mode = "0700";
      };
      # The status names subjects and senders, so only the operator reads it
      # (the control plane's container runs as the operator): group = the
      # operator's (container gid 0), setgid so the supervisor's files take
      # that group, and the supervisor writes them 0640. Never a password.
      ${statusDir} = {
        inherit uid;
        gid = 0;
        mode = "2750";
      };
    };

    # The Communications page (its Proton Mail tab). The directory, read-only (a single-file bind would pin
    # the inode the supervisor's rename replaces); the version for its gap to
    # upstream.
    fleet.dashboard.proton-bridge = {
      volumes = [ "${statusDir}:/proton-bridge:ro" ];
      env = {
        PROTON_BRIDGE_STATUS_FILE = "/proton-bridge/status.json";
        PROTON_BRIDGE_VERSION = bridgeVersion;
      };
    };

    fleet.logStacks.proton-bridge = [
      "proton-bridge"
      owner
    ];
    fleet.manualPins.${owner} = {
      version = pkgs.catatonit.version;
      upstream = "openSUSE/catatonit";
      containers = [ owner ];
      note = "Idle network namespace owner. Catatonit follows the nixpkgs pin.";
    };

    # BRIDGE_VAULT_KEY — see the header. A changed key resets the vault.
    sops.secrets."proton-bridge-env" =
      (mkDotenvSecret (config.fleet.site.moduleVault + "/proton-bridge/env.sops"))
      // {
        restartUnits = [ unit ];
      };

    virtualisation.oci-containers.containers.proton-bridge = mkRootlessContainer {
      join = owner;
      inherit image imageStream;
      user = "${toString uid}:${toString uid}";
      volumes = [
        "${stateDir}:/state"
        "${statusDir}:/status"
      ];
      environmentFiles = [ envFile ];
      extraOptions = lib.filter (arg: !(lib.hasPrefix "--sysctl=net.ipv6." arg)) hardening;
    };

    virtualisation.oci-containers.containers.${owner} = mkRootlessContainer (
      fence.container
      // {
        namespaceKind = "pod";
        extraOptions = fence.container.extraOptions ++ [ "--sysctl=net.ipv6.conf.all.disable_ipv6=1" ];
      }
    );
    systemd.services."podman-${owner}" = fence.ownerService;
    systemd.services.podman-proton-bridge = fence.tenantService;

    systemd.services.proton-bridge-fence-check = {
      description = "Re-check the Proton Bridge network fence";
      after = [
        "podman-rootless-ready.service"
        "linger-users.service"
        unit
      ];
      path = [ "/run/wrappers" ]; # newuidmap for `podman unshare`
      serviceConfig = {
        Type = "oneshot";
        User = config.fleet.operator.user;
        Group = config.fleet.operator.group;
        Environment = "XDG_RUNTIME_DIR=${config.fleet.operator.runtimeDir}";
        ExecStart = lib.getExe fenceCheck;
      };
    };
    systemd.timers.proton-bridge-fence-check = {
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnBootSec = "3min";
        OnUnitActiveSec = "1min";
        AccuracySec = "5s";
      };
    };
    fleet.monitoredJobs.proton-bridge-fence-check = { };

    # Bridge's IMAP listener can stop answering LOGIN while everything else
    # about it looks alive (2026-11-24: an hour of it, the Proton Mail tools
    # dead, no unit failed, nothing mailed). assets/imap-watch.sh restarts it.
    systemd.services.proton-bridge-imap-watch = {
      description = "Restart Proton Bridge when its IMAP stops answering logins";
      after = [ unit ];
      serviceConfig = {
        Type = "oneshot";
        RuntimeDirectory = "proton-bridge-imap-watch";
        RuntimeDirectoryPreserve = true;
        ExecStart = lib.getExe imapWatch;
      };
    };
    systemd.timers.proton-bridge-imap-watch = {
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnBootSec = "10min";
        OnUnitActiveSec = "5min";
        AccuracySec = "30s";
      };
    };
    fleet.monitoredJobs.proton-bridge-imap-watch = { };

    environment.systemPackages = [ cli ];
  };
}
