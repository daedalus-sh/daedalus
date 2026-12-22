# daedalus-nodes — the control plane's side of the machines that run the
# agent: their LAN names, handed to the resolver by the root helper's
# `nodes-dhcp` from what the controller reports (no rebuild). Their metrics
# are the controller's (controller.nix scrapes its /nodes/metrics). Part of
# the daedalus stack (daedalus.nix holds the switch); never imports its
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
    ;

  # The committed file as this generation reads it (platform/site.nix), for
  # the Apply bar: with the controller as the writer a policy change is a
  # commit, and it runs only after a rebuild (agent/controller-core/src/apply).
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

  historyDb = config.fleet.appDatabases.daedalus or null;
  # The change stream the app's `settings` fed the controller's store with
  # is removed, and the row the store takes over is kept in `historyRow`
  # (assets/history-capture.sh).
  historyDir = "${config.fleet.machineState}/controller-history";
  historyRow = "${historyDir}/providers-box.json";
  capture = pkgs.writeShellApplication {
    name = "daedalus-history-capture";
    runtimeInputs = [
      pkgs.podman
      pkgs.coreutils
    ];
    runtimeEnv = {
      DB = "daedalus";
      ROLE = "daedalus_history";
      PASSFILE = "${historyDir}/pgpass";
      ROW = historyRow;
    };
    text = builtins.readFile ./assets/history-capture.sh;
  };
  # The role the Apply calls the publication fence with (wave 6.10.1).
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
      MODE = "install";
      DB = "daedalus";
      ROLE = machinesRole;
      PASSFILE = machinesPassFile;
    };
    text = builtins.readFile ./assets/machines-writer.sh;
  };
in

{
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

  config = lib.mkIf config.fleet.modules.daedalus.enable (
    lib.mkMerge [
      (lib.mkIf (config.fleet.modules.app-db.enable && historyDb != null) {
        systemd.services.daedalus-machines-writer = {
          description = "Converge the role the controller calls the Apply's publication fence with";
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

      {
        # A machine that left still holding its token or tunnel is a fault:
        # where the controller does not hold enrollment, nothing removes
        # them, and it lists each beside its store (machines_owner/tail.rs).
        fleet.census.checks.machines-cleanup = {
          description = "No machine that left still holds an enrollment token or tunnel";
          command = config.fleet.census.mkCheck "machines-cleanup" [ pkgs.jq ] {
            OWED = "${config.fleet.machineState}/controller/machines-cleanup-owed.json";
          } ./assets/census-machines-cleanup.sh;
        };
        systemd.services.daedalus-controller = {
          environment = {
            DAEDALUS_GATEWAY_URL = lib.mkIf (
              config.fleet.daedalus.gatewayUrl != null
            ) config.fleet.daedalus.gatewayUrl;
            DAEDALUS_GATEWAY_KEY_FILE = lib.mkIf (
              config.fleet.daedalus.gatewayKeyFile != null
            ) config.fleet.daedalus.gatewayKeyFile;
            # The DHCP lines the host keeps from the last `nodes-dhcp`
            # (root's, 0644): handed over again only when they differ.
            DAEDALUS_NODES_DHCP_KEPT = "${verbsDir}/nodes-dhcp-hosts";
          };
        };
      }

      # The controller's half: the fence's psql child, and the kept row.
      # `wants`, not `requires`: neither unit may hold the controller down,
      # which asks for the row again on every turn of the machines' owner.
      (lib.mkIf (config.fleet.modules.app-db.enable && historyDb != null) {
        systemd.services.daedalus-controller = {
          wants = [
            "daedalus-machines-writer.service"
            "daedalus-history-capture.service"
          ];
          after = [
            "daedalus-machines-writer.service"
            "daedalus-history-capture.service"
          ];
          environment = {
            DAEDALUS_APP_SETTING = historyRow;
            DAEDALUS_MACHINES_PSQL = "${pkgs.postgresql}/bin/psql";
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
        systemd.services.daedalus-history-capture = {
          description = "Remove the history change stream from the control plane's database";
          requires = [ "podman-pg.service" ];
          after = [
            "podman-pg.service"
            "state-paths.service"
            "app-db-daedalus-bootstrap.service"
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
        fleet.statePaths.${historyDir}.mode = "0700";
        fleet.monitoredJobs.daedalus-history-capture = { };
        fleet.daedalus.viewer.units = [ "daedalus-history-capture" ];
      })

      {
        systemd.tmpfiles.rules = [ "d ${runDir} 0755 root root -" ];

        # Who writes site/nodes.json, and the file this generation was built
        # from (app host/contract/domains/nodes.ts).
        fleet.export.domains.nodes.data = {
          writer = "core";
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
      # (host/nodes-file.sh), asked only by the controller's `nodes.write_file`, which refuses the
      # verb to `root.run`. Root for the lock under /run/lock; the writes drop
      # to the operator. A refusal is the app's to retry, so it does not mail.
      (mkRootVerb {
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
      })
    ]
  );
}
