# switch-quiet — the quiet window for the switches and boots no daedalus verb
# started (host/switch-quiet.sh says why and what it covers). Part of the
# daedalus stack (daedalus.nix holds the switch); never imports its siblings.
#
# Two units over one script:
#   daedalus-switch-quiet  every `switch-to-configuration` (test, switch):
#                          PartOf sysinit-reactivation.target, which NixOS
#                          restarts on each activation, so this oneshot is
#                          restarted with it. The switch waits for it, so it
#                          never waits on Grafana: one try, then it moves on.
#   daedalus-boot-quiet    every boot, once Grafana is up (it waits for it).
#
# 25 minutes after a switch: one rarely restarts containers for more than
# ten, and the 5xx rule sums the last ten (grafana-lib.sh's QUIET_TAIL is 12
# for the same reason). 20 after a boot, the power verb's window.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; }) mkAgent grafanaVars;

  quietScript =
    { name, vars }:
    mkAgent {
      inherit name;
      runtimeInputs = [
        pkgs.coreutils
        pkgs.curl # host/grafana-lib.sh
        pkgs.gnugrep
        pkgs.gnused
        pkgs.jq
      ];
      vars = grafanaVars // vars;
      files = [
        ./host/grafana-lib.sh
        ./host/switch-quiet.sh
      ];
    };

  switchScript = quietScript {
    name = "daedalus-switch-quiet";
    vars = {
      QUIET_MINUTES = "25";
      QUIET_COMMENT = "switch-to-configuration: planned restarts";
      WAIT_FOR_GRAFANA = "0";
    };
  };

  bootScript = quietScript {
    name = "daedalus-boot-quiet";
    vars = {
      QUIET_MINUTES = "20";
      QUIET_COMMENT = "boot: planned restarts";
      WAIT_FOR_GRAFANA = "1";
    };
  };
in
{
  config = lib.mkIf (config.fleet.modules.daedalus.enable && config.fleet.modules.monitoring.enable) {
    systemd.services.daedalus-switch-quiet = {
      description = "Hold back restart alerts while a switch restarts containers";
      wantedBy = [ "sysinit-reactivation.target" ];
      partOf = [ "sysinit-reactivation.target" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = "${switchScript}/bin/daedalus-switch-quiet";
        # One API call with curl's own 10 s cap; never hold a switch longer.
        TimeoutStartSec = "30s";
      };
    };

    systemd.services.daedalus-boot-quiet = {
      description = "Hold back restart alerts while the box boots";
      wantedBy = [ "multi-user.target" ];
      after = [ "network-online.target" ];
      wants = [ "network-online.target" ];
      serviceConfig = {
        Type = "oneshot";
        ExecStart = "${bootScript}/bin/daedalus-boot-quiet";
        # Five minutes of waiting for Grafana, then one call.
        TimeoutStartSec = "6min";
      };
    };
  };
}
