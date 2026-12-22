# recovery — wave 6.4.4: the two ways back in after losing every device, for
# the controller's own browser sign-in (access.nix; agent/people/src/
# recovery.rs). One of the daedalusModules (flake.nix); on whenever that
# sign-in is (`alongside` or `only`), and needs nothing of Pocket ID,
# Postgres or Node.
#
# - The recovery key is the controller's alone: made at the first owner's
#   setup and on an owner's request, shown once in the browser.
# - The console code is the box's. `daedalus-access-console` on PATH mints
#   one in a terminal on the box (SSH, or a shell at its own screen). And
#   with `fleet.daedalus.recovery.consoleTty` set, a fresh browser at
#   /access/recover can ask the box to print one on that terminal device:
#   the controller only touches `console-request` in its data dir; the path
#   unit below starts the root oneshot, which mints the code as the operator
#   and writes it to the screen, never to the journal. With no screen on the
#   box the request prints into nothing, and the SSH verb is the way.
#   While a code still works the request mints none and the screen says so.
#
# And the way back in for the box itself: `daedalus-access-repair`, run as
# root with the controller stopped, when a cut-off write, a restored
# database or a new disk left the store and the enrollment witness in
# disagreement and the controller will not start (host/access-repair.sh).
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    mkAgent
    controllerDataDir
    accessVars
    ;
  cfg = config.fleet.daedalus;
  on = config.fleet.modules.daedalus.enable && cfg.browserSignIn != "off";
  tty = cfg.recovery.consoleTty;
  request = "${controllerDataDir}/console-request";
  inputs = [
    pkgs.coreutils
    pkgs.util-linux # setpriv
  ];
  console = mkAgent {
    name = "daedalus-access-console";
    runtimeInputs = inputs;
    vars = accessVars;
    files = [
      ./host/access-agent.sh
      ./host/access-console.sh
    ];
  };
  repair = mkAgent {
    name = "daedalus-access-repair";
    runtimeInputs = inputs;
    vars = accessVars;
    files = [
      ./host/access-agent.sh
      ./host/access-repair.sh
    ];
  };
  print = mkAgent {
    name = "daedalus-console-print";
    runtimeInputs = inputs;
    vars = accessVars // {
      TTY = tty;
    };
    files = [
      ./host/access-agent.sh
      ./host/console-print.sh
    ];
  };
in

{
  options.fleet.daedalus.recovery.consoleTty = lib.mkOption {
    type = lib.types.nullOr (lib.types.strMatching "/dev/tty[0-9]+");
    default = "/dev/tty1";
    description = ''
      The box's own screen, where a console code is printed when a fresh
      browser asks for one at /access/recover (wave 6.4.4). `null` turns the
      request off; `daedalus-access-console` in a terminal on the box still
      mints one.
    '';
  };

  config = lib.mkIf on (
    lib.mkMerge [
      {
        environment.systemPackages = [
          console
          repair
        ];
      }
      (lib.mkIf (tty != null) {
        systemd.services.daedalus-controller.serviceConfig.Environment = [
          "DAEDALUS_CONSOLE_REQUEST=${request}"
        ];
        systemd.paths.daedalus-console-print = {
          description = "Daedalus: print a console code when a browser asks";
          wantedBy = [ "paths.target" ];
          pathConfig = {
            PathModified = request;
            # The controller already allows one request per two minutes.
            TriggerLimitIntervalSec = "120s";
            TriggerLimitBurst = 2;
          };
        };
        systemd.services.daedalus-console-print = {
          description = "Daedalus: print a one-time console code on ${tty}";
          serviceConfig = {
            Type = "oneshot";
            ExecStart = "${print}/bin/daedalus-console-print";
            PrivateNetwork = true;
            PrivateTmp = true;
          };
        };
        # Its runs (never the code) in the control plane's log viewer.
        fleet.daedalus.viewer.units = [ "daedalus-console-print" ];
      })
    ]
  );
}
