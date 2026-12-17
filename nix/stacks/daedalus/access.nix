# access — wave 6.4.2: the controller's own browser sign-in, beside Pocket
# ID (agent/src/service/web/access.rs, agent/people). Part of the daedalus
# stack; never imports its siblings.
#
# `fleet.daedalus.browserSignIn`:
#   off        (the default) nothing changes: the controller serves
#              /access/* as an app page and never creates the people tables
#              in its store; Auth.js with Pocket ID and the break-glass local
#              login stay the only ways in.
#   alongside  the controller answers /access/* (sign-in, first-owner setup,
#              sign-out, an owner's list of people) and its own session
#              authorizes the operations Rust serves. Every other operation
#              is still decided by Node's own sign-in, which keeps working.
#              `daedalus-access-setup` on PATH mints the first owner's
#              one-time code on the host.
# Turning it back off restores the previous sign-in path; the tables stay
# in the store, unread, for the next time.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; }) mkAgent;
  on = config.fleet.daedalus.browserSignIn == "alongside";
  setup = mkAgent {
    name = "daedalus-access-setup";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.util-linux # setpriv
    ];
    vars = {
      STORE = "${config.fleet.machineState}/controller/core.sqlite";
      OPERATOR = config.fleet.operator.user;
      SITE = "https://${config.fleet.webApps.daedalus.hostname}";
    };
    files = [ ./host/access-setup.sh ];
  };
in

{
  options.fleet.daedalus.browserSignIn = lib.mkOption {
    type = lib.types.enum [
      "off"
      "alongside"
    ];
    default = "off";
    description = ''
      The controller's own browser sign-in (a username and password per
      person, sessions kept in the controller's store), beside the control
      plane's Pocket ID sign-in. `off` leaves it dormant; `alongside` serves
      it at `/access/` and adds `daedalus-access-setup`, which mints the first
      owner's one-time code on the host. Needs `privateWeb`.
    '';
  };

  config = lib.mkIf (config.fleet.modules.daedalus.enable && on) {
    assertions = [
      {
        assertion = config.fleet.daedalus.privateWeb;
        message = "fleet.daedalus.browserSignIn needs fleet.daedalus.privateWeb: the controller serves the browser only there.";
      }
    ];
    systemd.services.daedalus-controller.serviceConfig.Environment = [
      "DAEDALUS_WEB_SIGNIN=alongside"
    ];
    environment.systemPackages = [ setup ];
  };
}
