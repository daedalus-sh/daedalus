# daedalus-nodes — the control plane's side of the machines that run the
# agent: their LAN names, handed to the resolver by the root helper's
# `nodes-dhcp` from what the controller reports (no rebuild). Their metrics
# are the controller's (controller.nix scrapes its /nodes/metrics). And the
# games the machines report: the change stream a passive mirror of the game
# history reads (`fleet.daedalus.historyMirror`, below). Part of the
# daedalus stack (daedalus.nix holds the switch); never imports its
# siblings.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    verbsDir
    prevDir
    siteLock
    mkAgent
    mkRootVerb
    operatorVars
    operatorHomeVars
    commitVars
    controllerDir
    ;

  # Who writes site/nodes.json (wave 6.3.3, the option below).
  writer = config.fleet.daedalus.nodesWriter;

  # The committed file as this generation reads it (platform/site.nix), for
  # the Apply bar: with the controller as the writer a policy change is a
  # commit, and it runs only after a rebuild (app host/apply-flow.ts).
  nodesFile = "${config.fleet.site.source}/nodes.json";
  builtNodes =
    if builtins.pathExists nodesFile then
      {
        sha256 = builtins.hashFile "sha256" nodesFile;
        nodes = (builtins.fromJSON (builtins.readFile nodesFile)).nodes or [ ];
      }
    else
      {
        sha256 = null;
        nodes = [ ];
      };

  # Root, writing bytes the controller rendered: host/nodes-file.sh. Every
  # write and git call drops to the operator (host/site-lib.sh).
  nodesFileScript = mkAgent {
    name = "daedalus-nodes-file";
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
        SITE_DIR = config.fleet.site.path;
        LOCKFILE = config.fleet.rebuildLock;
      };
    files = [
      ./host/lib.sh
      ./host/site-lib.sh
      ./host/nodes-file.sh
    ];
  };

  # The resolver's directory: pi-hole reads it as `dhcp-hostsdir`
  # (modules/pihole).
  runDir = "/run/daedalus-nodes";

  # Root, and writing what the container chose: host/nodes-dhcp.sh validates
  # every line before root writes a byte.
  agent = mkAgent {
    name = "daedalus-nodes-dhcp";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.gnugrep
      pkgs.jq
      pkgs.util-linux # logger
      pkgs.systemd
    ];
    vars = operatorVars // {
      STORE = "${verbsDir}/nodes-dhcp-hosts";
      DST = "${runDir}/dhcp-hosts";
      PIHOLE = if config.fleet.modules.pihole.enable then "1" else "0";
    };
    files = [
      ./host/lib.sh
      ./host/nodes-dhcp.sh
    ];
  };

  # What both of its units may touch: the kept copy and the resolver's.
  sandbox = (import ../../platform/lib/hardening-lib.nix).hardening // {
    ProtectSystem = "strict";
    ProtectHome = true;
    ReadWritePaths = [
      verbsDir
      runDir
    ];
  };

  # Area 6.3's change stream (wave 6.3.2). Node's game tables, `nodes` and
  # the allowlisted `settings` rows (the reader is granted a view of those,
  # never the table) stay the authority; assets/history-capture.sql adds
  # triggers that queue
  # every committed change, in commit order, in a bounded `history` schema
  # beside them, and the controller follows that queue into its own store:
  # a passive copy, compared with the source at its checkpoint
  # (agent/src/service/history.rs). Off by default. Turning it off drops the
  # capture again, on the next start of the unit.
  mirror = config.fleet.daedalus.historyMirror.enable;
  historyDb = config.fleet.appDatabases.daedalus or null;
  historyRole = "daedalus_history";
  historyDir = "${config.fleet.machineState}/controller-history";
  historyPassFile = "${historyDir}/pgpass";
  psql = pkgs.postgresql;
  capture = pkgs.writeShellApplication {
    name = "daedalus-history-capture";
    runtimeInputs = [
      pkgs.podman
      pkgs.coreutils
      pkgs.gnugrep
    ];
    runtimeEnv = {
      MODE = if mirror then "install" else "remove";
      DB = "daedalus";
      ROLE = historyRole;
      PASSFILE = historyPassFile;
      SQL = "${./assets/history-capture.sql}";
    };
    text = builtins.readFile ./assets/history-capture.sh;
  };

  # Who owns the machines (wave 6.3.4, the option below). At `rust` the
  # controller's store is the authority and `nodes` its passive copy, fed
  # with a role of its own that may write that table alone; at `node`, after
  # a handoff, the same role carries the way back.
  machinesOwner = config.fleet.daedalus.machinesOwner;
  machinesRust = machinesOwner == "rust";
  machinesHanded = machinesOwner != null;
  # Whether the controller still feeds `nodes` and the game tables (wave
  # 6.3.5, the option below).
  machinesPassive = config.fleet.daedalus.machinesPassive;
  machinesRole = "daedalus_machines";
  machinesDir = "${config.fleet.machineState}/controller-machines";
  machinesPassFile = "${machinesDir}/pgpass";
  machinesWriter = pkgs.writeShellApplication {
    name = "daedalus-machines-writer";
    runtimeInputs = [
      pkgs.podman
      pkgs.coreutils
      pkgs.gnugrep
    ];
    runtimeEnv = {
      MODE = if machinesHanded then "install" else "remove";
      DB = "daedalus";
      ROLE = machinesRole;
      PASSFILE = machinesPassFile;
    };
    text = builtins.readFile ./assets/machines-writer.sh;
  };
in

{
  options.fleet.daedalus.historyMirror.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = ''
      Capture every change to the app's game tables (League and Age of
      Empires) into a bounded, ordered queue on the shared cluster, and keep
      a passive copy of that history in the controller's store, compared
      with the source at its checkpoint. Postgres stays the authority. Off
      removes the capture.
    '';
  };

  options.fleet.daedalus.machinesOwner = lib.mkOption {
    type = lib.types.nullOr (
      lib.types.enum [
        "node"
        "rust"
      ]
    );
    default = null;
    description = ''
      Who owns the machines (Daedalus 1.0 wave 6.3.4). Unset (the default):
      the app's `nodes` table is the authority, as before, and the controller
      reads nothing of it. `rust`: the controller's store is, from a snapshot
      of the table taken at the handoff, its writes journalled in order into
      `nodes` as a passive copy (through the `daedalus_machines` role, which
      may write that table and the seven game tables alone) until 6.3.5; the
      game history is then the controller's too, its journal fed the same
      way. Needs `historyMirror.enable`. `node`: the way back, at the
      latest checkpoint; the role stays so the controller can hand the
      family back, and the option is unset once the controller's log shows
      it did. Needs `nodesWriter = "core"` at `rust`. Run the wave's
      preflight (runner queue empty, no install running) before either
      move. `node_tokens` and `node_tunnels` stay the app's until 6.4.3.
    '';
  };

  options.fleet.daedalus.machinesPassive = lib.mkOption {
    type = lib.types.bool;
    default = true;
    description = ''
      Whether the controller keeps feeding the passive copy while it owns
      the machines (Daedalus 1.0 wave 6.3.5). `true` (the default): its
      journal goes on into `nodes`, the game tables and the runner tables, as
      since 6.3.4. `false`: replication stops. The journal stays whole in the
      controller's store and the app reads the machines' rows from the
      controller (`machines.rows`), never from the frozen copy. Legal only at
      `machinesOwner = "rust"`. The way back is `true` first: the copy
      catches up on every change since the stop, in order, and only then may
      the owner go back to `node`. The writer role stays either way, since
      the controller reads the app's `node_tunnels` with it and the way back
      needs it; the history capture stays too, since it carries the app's
      `providers.box` setting to the controller.
    '';
  };

  options.fleet.daedalus.gatewayUrl = lib.mkOption {
    type = lib.types.nullOr (lib.types.strMatching "https://[^/]+");
    default = null;
    example = "https://litellm.example.org";
    description = ''
      Where the controller reaches the AI gateway (LiteLLM) for the model
      sync it runs once it owns the machines (wave 6.3.4): the gateway's
      published HTTPS origin, through traefik, never its bridge. Set by the
      module that runs the gateway. Unset: no gateway on this box, and the
      sync says so, as Node's does.
    '';
  };

  options.fleet.daedalus.gatewayKeyFile = lib.mkOption {
    type = lib.types.nullOr lib.types.str;
    default = null;
    example = "/run/litellm-daedalus/env";
    description = ''
      The file the controller reads the gateway's key from for that sync: the
      same file the app's own sync reads (a bare key, or a `LITELLM_API_KEY=`
      line), rendered by the module that runs the gateway from the key's one
      source and readable by the operator, whom the controller runs as. Never
      a copy of its own: the power moves from the app to the controller, it
      is not added. Unset: the controller's sync says it has no key.
    '';
  };

  options.fleet.daedalus.nodesWriter = lib.mkOption {
    type = lib.types.enum [
      "legacy"
      "core"
    ];
    default = "legacy";
    description = ''
      Who writes `site/nodes.json`. `legacy`: every Apply renders it from the
      app's nodes table and writes it with the rest. `core` (Daedalus 1.0 wave
      6.3.3): the controller renders it on every policy change and the root
      helper's `nodes-file` verb commits that one path under the rebuild
      lock, at once; an Apply never writes it, and rebuilds when it moved
      since the running generation. Switch back to `legacy` together with the
      file as the table renders it: the two are never on at once.
    '';
  };

  config = lib.mkIf config.fleet.modules.daedalus.enable (
    lib.mkMerge [
      # Wave 6.3.4's writer role, converged both ways like the capture:
      # unset (the default) removes the role's login, a no-op until the
      # switch was ever set.
      (lib.mkIf (config.fleet.modules.app-db.enable && historyDb != null) {
        assertions = [
          {
            assertion = machinesRust -> writer == "core";
            message = "fleet.daedalus.machinesOwner = \"rust\" needs fleet.daedalus.nodesWriter = \"core\": an Apply must not render nodes.json from the passive copy.";
          }
          {
            assertion = !machinesPassive -> machinesRust;
            message = "fleet.daedalus.machinesPassive = false needs fleet.daedalus.machinesOwner = \"rust\": only the controller's copy can stop, and the way back to node needs it on.";
          }
          {
            assertion = machinesRust -> mirror;
            message = "fleet.daedalus.machinesOwner = \"rust\" needs fleet.daedalus.historyMirror.enable: the controller hands the game tables over from its copy of them.";
          }
        ];
        systemd.services.daedalus-machines-writer = {
          description = "Converge the role the controller writes the machines' copy with";
          requires = [ "podman-pg.service" ];
          after = [
            "podman-pg.service"
            "state-paths.service"
            "app-db-daedalus-bootstrap.service"
            "podman-app-daedalus.service"
          ];
          wantedBy = [
            "multi-user.target"
            "podman-pg.service"
          ];
          serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
            User = config.fleet.operator.user;
            Environment = "XDG_RUNTIME_DIR=${config.fleet.operator.runtimeDir}";
            ExecStart = lib.getExe machinesWriter;
            Restart = "on-failure";
            RestartSec = "15s";
          };
          unitConfig.StartLimitIntervalSec = 0;
        };
        fleet.statePaths.${machinesDir}.mode = "0700";
        fleet.monitoredJobs.daedalus-machines-writer = { };
        fleet.daedalus.viewer.units = [ "daedalus-machines-writer" ];
      })

      # The controller's half, whenever the switch is set: who owns the
      # machines, and the psql child that feeds the copy or hands it back
      # (the history mirror's TLS door).
      (lib.mkIf (machinesHanded && config.fleet.modules.app-db.enable && historyDb != null) {
        # At `rust` the app writes no row of `nodes`: its own writes (a
        # sighting, a policy request, device facts, a log-in's or a
        # pairing's row) go to the controller's `machines.write`
        # (app/src/host/machines-door.ts).
        fleet.dashboard.machines-owner.env = lib.mkIf machinesRust {
          DAEDALUS_MACHINES_OWNER = "rust";
        };
        systemd.services.daedalus-controller = {
          wants = [ "daedalus-machines-writer.service" ];
          after = [ "daedalus-machines-writer.service" ];
          environment = {
            DAEDALUS_MACHINES_OWNER = machinesOwner;
            DAEDALUS_MACHINES_PASSIVE = lib.mkIf (!machinesPassive) "off";
            DAEDALUS_GATEWAY_URL = lib.mkIf (
              config.fleet.daedalus.gatewayUrl != null
            ) config.fleet.daedalus.gatewayUrl;
            DAEDALUS_GATEWAY_KEY_FILE = lib.mkIf (
              config.fleet.daedalus.gatewayKeyFile != null
            ) config.fleet.daedalus.gatewayKeyFile;
            DAEDALUS_MACHINES_PSQL = "${psql}/bin/psql";
            DAEDALUS_MACHINES_PASSFILE = machinesPassFile;
            DAEDALUS_MACHINES_DSN = lib.concatStringsSep " " [
              "host=postgres.${config.fleet.baseDomain}"
              "port=5432"
              "dbname=daedalus"
              "user=${machinesRole}"
              "sslmode=verify-full"
              "sslnegotiation=direct"
              "sslrootcert=${config.security.pki.caBundle}"
              "connect_timeout=10"
              "application_name=daedalus-machines"
            ];
          };
        };
      })

      (lib.mkIf (config.fleet.modules.app-db.enable && historyDb != null) {
        assertions = [
          {
            assertion = lib.versionAtLeast psql.version "17";
            message = "fleet.daedalus.historyMirror needs libpq 17 or later for the cluster's direct-TLS door.";
          }
        ];
        # Every start of the cluster runs it again: a crash empties the
        # queue (it is unlogged), and the bootstrap starts a new epoch.
        systemd.services.daedalus-history-capture = {
          description = "Converge the game history change stream on the control plane's database";
          requires = [ "podman-pg.service" ];
          after = [
            "podman-pg.service"
            "state-paths.service"
            "app-db-daedalus-bootstrap.service"
            "podman-app-daedalus.service"
          ];
          wantedBy = [
            "multi-user.target"
            "podman-pg.service"
          ];
          serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
            User = config.fleet.operator.user;
            Environment = "XDG_RUNTIME_DIR=${config.fleet.operator.runtimeDir}";
            ExecStart = lib.getExe capture;
            Restart = "on-failure";
            RestartSec = "15s";
          };
          unitConfig.StartLimitIntervalSec = 0;
        };
        # The pgpass's directory, the operator's and no one else's.
        fleet.statePaths.${historyDir}.mode = "0700";
        fleet.monitoredJobs.daedalus-history-capture = { };
        fleet.daedalus.viewer.units = [ "daedalus-history-capture" ];
      })

      # The controller's half: a psql child, as the read-only role, over the
      # cluster's TLS door (verify-full against the system trust store), its
      # password in a pgpass file only the child is pointed at.
      (lib.mkIf (mirror && config.fleet.modules.app-db.enable && historyDb != null) {
        # After the capture has minted the reader's pgpass and granted the
        # role: started before it, the first reads fail their sign-in.
        # `wants`, not `requires`: a capture waiting on the app's migrations
        # must not hold the controller down; the mirror retries on its own.
        systemd.services.daedalus-controller = {
          wants = [ "daedalus-history-capture.service" ];
          after = [ "daedalus-history-capture.service" ];
        };
        systemd.services.daedalus-controller.environment = {
          DAEDALUS_HISTORY_PSQL = "${psql}/bin/psql";
          DAEDALUS_HISTORY_PASSFILE = historyPassFile;
          DAEDALUS_HISTORY_STATUS = "${controllerDir}/history-mirror.json";
          DAEDALUS_HISTORY_DSN = lib.concatStringsSep " " [
            "host=postgres.${config.fleet.baseDomain}"
            "port=5432"
            "dbname=daedalus"
            "user=${historyRole}"
            "sslmode=verify-full"
            "sslnegotiation=direct"
            "sslrootcert=${config.security.pki.caBundle}"
            "connect_timeout=10"
            "keepalives_idle=30"
            "tcp_user_timeout=30000"
            "application_name=daedalus-history"
          ];
        };
      })

      {
        systemd.tmpfiles.rules = [ "d ${runDir} 0755 root root -" ];

        # Who writes site/nodes.json, and the file this generation was built
        # from (app host/contract/domains/nodes.ts).
        fleet.export.domains.nodes.data = {
          inherit writer;
          built = builtNodes;
        };

        # Once at boot, after the resolver, so the lines the last run kept are
        # in place when the first lease asks: the kept copy (in verbsDir, which
        # outlives a reboot) into the resolver's directory, which does not.
        systemd.services.daedalus-nodes-dhcp = {
          description = "Hand the nodes' kept DHCP name bindings to the resolver";
          wantedBy = [ "multi-user.target" ];
          after = lib.optional config.fleet.modules.pihole.enable "pihole-ftl.service";
          unitConfig.ConditionPathExists = "${verbsDir}/nodes-dhcp-hosts";
          serviceConfig = sandbox // {
            Type = "oneshot";
            ExecStart = lib.getExe agent;
          };
        };
      }

      # The nodes' names on the LAN: the control plane hands the root helper's
      # `nodes-dhcp` one dnsmasq `dhcp-host` line per approved node,
      # `<MAC>[,<IPv4>],<name>`, and the unit keeps them and copies them where
      # the resolver reads them (`dhcp-hostsdir`, modules/pihole), then sends
      # FTL a HUP, which is what `pihole reloaddns` sends: dnsmasq re-reads its
      # hosts and dhcp-hosts files and renames the leases, without a restart
      # and without a gap in DNS. A directory rather than the file itself
      # because dnsmasq picks a NEW file in a hostsdir up on its own and needs
      # the signal only for a changed one. Runtime rather than nix on purpose:
      # a MAC address is not for git (the household's reservations are sops for
      # the same reason), and a machine joining must not cost a rebuild. A MAC
      # the household file already names is the app's job to leave out, since
      # dnsmasq would see the same address twice. A refusal (a line of another
      # shape) is shown nowhere but the app's log, so it does not mail either.
      (mkRootVerb {
        verb = "nodes-dhcp";
        unit = "daedalus-nodes-dhcp";
        description = "Hand the nodes' DHCP name bindings to the resolver";
        verbDescription = "Set the approved nodes' DHCP name bindings on the resolver";
        script = agent;
        timeoutStartSec = 60;
        # At most 1024 lines of a MAC, an address and a DNS label.
        payloadMax = 131072;
        monitored = false;
        unitAttrs.after = lib.optional config.fleet.modules.pihole.enable "pihole-ftl.service";
        serviceConfig = sandbox;
      })

      # The box browser's board snapshots (`machine.report`'s and the
      # Motherboard tab's Gigabyte releases): the controller reads them, and
      # asks for a page not read yet in their request.json (nodes/system.rs).
      {
        systemd.services.daedalus-controller.environment.DAEDALUS_CONTROLLER_BOARDS =
          config.fleet.daedalus.boardsDir;
      }

      # site/nodes.json, committed as the controller rendered it
      # (host/nodes-file.sh): only with the controller as its writer, and
      # asked only by the controller's `nodes.write_file`, which refuses the
      # verb to `root.run`. Root for the lock under /run/lock; the writes drop
      # to the operator. A refusal is the app's to retry, so it does not mail.
      (lib.mkIf (writer == "core") (mkRootVerb {
        verb = "nodes-file";
        unit = "daedalus-nodes-file";
        description = "Commit site/nodes.json as the controller rendered it";
        verbDescription = "Commit the machines' site/nodes.json; no rebuild";
        script = nodesFileScript;
        # The rebuild lock's 20-minute wait, a commit and a push.
        timeoutStartSec = 25 * 60;
        # The file and its digests: a few hundred bytes a machine.
        payloadMax = 131072;
        monitored = false;
        unitAttrs = {
          after = [ "network-online.target" ];
          wants = [ "network-online.target" ];
        };
      }))
    ]
  );
}
