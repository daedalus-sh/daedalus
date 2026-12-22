# access — wave 6.4.2: the controller's own browser sign-in, beside Pocket
# ID (agent/src/service/web/access.rs, agent/people). Part of the daedalus
# stack; never imports its siblings.
#
# `fleet.daedalus.browserSignIn` must be `only` since wave 6.4.5, which
# retired the panel's legacy sign-in (Auth.js with Pocket ID and the
# break-glass local admins): the controller answers /access/api/* (JSON:
# sign-in, first-owner setup, sign-out, an owner's list of people) for the
# app's pages at /access, /access/sign-in and /access/setup, decides every
# operation, the bootstrap, the log viewer and the dispatch page by its own
# session, and tells the app who is signed in on its socket (app/src/core/
# controller-person.ts). /login goes to /access/sign-in and /api/auth/* is
# not served. `daedalus-access-setup` on PATH mints the first owner's
# one-time code on the host. Pocket ID itself, its client for this app
# (kept until the rollback window closes) and every other app's sign-in are
# untouched; so are SSH and the recovery path.
#
# `off` and `alongside` stay in the type so a host that still names one is
# refused with the reason below rather than with a type error: with the
# legacy code gone, either would leave the panel with no way in. The way
# back from 6.4.5 is the previous engine pin, not this switch.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; }) mkAgent accessVars;
  mode = config.fleet.daedalus.browserSignIn;
  setup = mkAgent {
    name = "daedalus-access-setup";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.util-linux # setpriv
    ];
    vars = accessVars;
    files = [
      ./host/access-agent.sh
      ./host/access-setup.sh
    ];
  };
in

{
  options.fleet.daedalus.browserSignIn = lib.mkOption {
    type = lib.types.enum [
      "off"
      "alongside"
      "only"
    ];
    default = "only";
    description = ''
      The controller's own browser sign-in (a username and password per
      person, sessions kept in the controller's store), the control panel's
      only one since wave 6.4.5. Must be `only`: `off` and `alongside` were
      the steps before the legacy panel sign-in was retired, and are refused.
      Adds `daedalus-access-setup`, which mints the first owner's one-time
      code on the host. Needs `privateWeb`.
    '';
  };

  config = lib.mkIf config.fleet.modules.daedalus.enable {
    assertions = [
      {
        assertion = mode == "only";
        message = "fleet.daedalus.browserSignIn must be \"only\": wave 6.4.5 retired the panel's legacy sign-in, so `${mode}` would leave the control panel with no way in. The way back is the previous engine pin.";
      }
      {
        assertion = config.fleet.daedalus.privateWeb;
        message = "fleet.daedalus.browserSignIn needs fleet.daedalus.privateWeb: the controller serves the browser only there.";
      }
    ];
    systemd.services.daedalus-controller.serviceConfig.Environment = [
      "DAEDALUS_WEB_SIGNIN=${mode}"
    ];
    environment.systemPackages = [ setup ];
  };
}
