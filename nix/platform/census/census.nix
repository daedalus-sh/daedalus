# platform/census — `fleet-census`: is everything this box declares still
# here?
#
# One command, run before and after every change, that answers from what the
# box declares about itself rather than from a list someone keeps by hand.
# Each check is a small program contributed to `fleet.census.checks` by the
# module that owns the thing it checks: the platform checks units,
# containers, published hostnames and replication; the monitoring module
# checks alerts, scrape targets, probes and machine links; the resolver checks
# DNS; and so on. A host adds checks of its own the same way.
#
# A check is a program run with no arguments, as root:
#   - exit 0 with nothing on stdout: nothing wrong;
#   - exit 1 with one line per thing wrong on stdout. A line is
#     `<item>` or `<item>\t<detail>`; the item is the stable name a baseline
#     can accept (a container, a hostname, an alert), the detail is shown;
#   - any other exit, or a timeout, is the check itself failing, and counts
#     as red. stderr is shown then.
#
# Green is "no worse than accepted". Two things accept an item:
#   - the baseline file (`fleet.census.baselineFile`, or --baseline), a
#     JSON document of known exceptions with the reason for each, which
#     should only ever shrink. An entry that no longer matches anything is
#     reported, so it can be removed;
#   - `--compare <earlier run's --json>`: what was already wrong before a
#     change is not the change's fault. This is how "every machine linked
#     before is linked after" and "no alert fires that did not fire before"
#     are asked.
#
# The command is installed and nothing runs it on a timer: it has no unit.

{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.fleet.census;
  inherit (config.fleet) operator;

  manifest = pkgs.writeText "fleet-census-checks.json" (
    builtins.toJSON (
      lib.mapAttrsToList (name: c: {
        inherit name;
        inherit (c) description;
        command = lib.getExe c.command;
      }) cfg.checks
    )
  );

  census = pkgs.writeShellApplication {
    name = "fleet-census";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.gnugrep
      pkgs.jq
    ];
    text = ''
      MANIFEST=${manifest}
      BASELINE_DEFAULT=${lib.escapeShellArg (if cfg.baselineFile == null then "" else cfg.baselineFile)}
      CHECK_TIMEOUT=${toString cfg.checkTimeout}

      ${builtins.readFile ./assets/census.sh}
    '';
  };

  check =
    name: runtimeInputs: vars: script:
    pkgs.writeShellApplication {
      name = "census-${name}";
      inherit runtimeInputs;
      text = ''
        ${lib.concatStringsSep "\n" (lib.mapAttrsToList (k: v: "${k}=${lib.escapeShellArg v}") vars)}

        ${builtins.readFile script}
      '';
    };

  containers = lib.mapAttrsToList (name: c: {
    inherit name;
    user = c.podman.user or "root";
  }) config.virtualisation.oci-containers.containers;

  webApps = lib.concatStrings (
    lib.mapAttrsToList (
      _: w: "${w.hostname}\t${if w.healthPath == null then "/" else w.healthPath}\n"
    ) config.fleet.webApps
  );

  replications = lib.concatStrings (
    lib.mapAttrsToList (source: r: "${source}\t${r.target}\n") config.fleet.backup.replications
  );
in
{
  options.fleet.census = {
    checks = lib.mkOption {
      type = lib.types.attrsOf (
        lib.types.submodule {
          options = {
            description = lib.mkOption {
              type = lib.types.str;
              description = "One line: what this check asks.";
            };
            command = lib.mkOption {
              type = lib.types.package;
              description = ''
                The program the census runs, with no arguments, as root
                (`lib.getExe` of it). The protocol is in
                platform/census/census.nix.
              '';
            };
          };
        }
      );
      default = { };
      description = ''
        What `fleet-census` checks, by name. A module contributes the checks
        for what it owns, inside its own switch; a host adds checks that
        belong to that box alone.
      '';
    };

    baselineFile = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      example = "/etc/nixos/census-baseline.json";
      description = ''
        Run-time path of the JSON file of accepted exceptions the census
        reads when no --baseline is given. A run-time path, so editing it is
        not a rebuild. Its shape:
        `{ "checks": { "<check>": { "accepted": [ { "item": "<glob>", "why": "…" } ] } } }`.
      '';
    };

    checkTimeout = lib.mkOption {
      type = lib.types.ints.positive;
      default = 180;
      description = "Seconds one check may run before it counts as failed.";
    };

    mkCheck = lib.mkOption {
      type = lib.types.raw;
      readOnly = true;
      default = check;
      description = ''
        `mkCheck name runtimeInputs vars script`: a check program from a
        script file, with `vars` (an attrset of strings) set as shell
        variables ahead of it. What a module uses to contribute a check.
      '';
    };

    package = lib.mkOption {
      type = lib.types.package;
      readOnly = true;
      default = census;
      description = "The `fleet-census` command.";
    };
  };

  config = {
    environment.systemPackages = [ census ];

    fleet.census.checks = {
      units-failed = {
        description = "No failed unit, in the system or in a user manager";
        command =
          check "units-failed"
            [
              config.systemd.package
              pkgs.gawk
              pkgs.gnugrep
            ]
            {
              USER_NAMES = lib.concatStringsSep " " (
                lib.unique [
                  operator.user
                  config.fleet.appsUser.user
                ]
              );
            }
            ./assets/units-failed.sh;
      };

      containers-running = lib.mkIf (containers != [ ]) {
        description = "Every declared container is running, read from podman, not from its unit";
        command =
          check "containers-running"
            [
              config.systemd.package
              pkgs.podman
              pkgs.jq
              pkgs.util-linux
              pkgs.coreutils
              pkgs.gnugrep
            ]
            {
              DECLARED = toString (pkgs.writeText "census-containers.json" (builtins.toJSON containers));
            }
            ./assets/containers-running.sh;
      };

      webapps-answer = lib.mkIf (config.fleet.webApps != { }) {
        description = "Every published hostname answers its health path below 500, through the proxy";
        command =
          check "webapps-answer"
            [
              pkgs.curl
              pkgs.coreutils
            ]
            {
              WEBAPPS = toString (pkgs.writeText "census-webapps.tsv" webApps);
              LAN_IP = config.fleet.lanIp;
            }
            ./assets/webapps-answer.sh;
      };

      replication-recent = lib.mkIf (config.fleet.backup.replications != { }) {
        description = "Every replica holds a snapshot newer than a day and two hours";
        command =
          check "replication-recent"
            [
              config.boot.zfs.package
              pkgs.coreutils
            ]
            {
              REPLICATIONS = toString (pkgs.writeText "census-replications.tsv" replications);
              MAX_AGE_HOURS = "26";
            }
            ./assets/replication-recent.sh;
      };
    };
  };
}
