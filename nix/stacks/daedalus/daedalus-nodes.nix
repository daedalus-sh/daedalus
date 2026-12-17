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
in

{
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
