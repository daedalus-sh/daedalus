# access — wave 6.4.2: the controller's own browser sign-in, beside Pocket
# ID (agent/src/service/web/access.rs, agent/people). Part of the daedalus
# stack; never imports its siblings.
#
# `fleet.daedalus.browserSignIn`:
#   off        (the default) nothing changes: the controller hands
#              /access/api/* to the app like any path and never creates the
#              people tables in its store; Auth.js with Pocket ID and the
#              break-glass local login stay the only ways in. The app's
#              /access pages then say the sign-in is off.
#   alongside  the controller answers /access/api/* (JSON: sign-in,
#              first-owner setup, sign-out, an owner's list of people) for
#              the app's pages at /access, /access/sign-in and /access/setup,
#              and its own session decides the operations Rust serves. Every
#              operation Node serves is still decided by Node's own sign-in,
#              which keeps working. `daedalus-access-setup` on PATH mints the
#              first owner's one-time code on the host.
#   only       (wave 6.4.5) the same door, and the legacy panel sign-in is
#              off: the controller decides every operation, the bootstrap,
#              the log viewer and the dispatch page by its own session and
#              hands nothing to Node to authorize; Node hears who is signed
#              in from the controller alone (PANEL_SIGNIN=controller, app/
#              src/core/controller-person.ts), its Auth.js endpoints are not
#              served, /login goes to /access/sign-in and the break-glass
#              local login answers as switched off. Pocket ID itself, its
#              client for this app and every other app's sign-in are
#              untouched; so are SSH and the recovery path.
# Turning it back off restores the previous sign-in path; the tables stay
# in the store, unread, for the next time. From `only`, back to
# `alongside` and a rebuild re-opens both legacy doors as they were: none
# of their code, data, secret or client registration is removed here.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; }) mkAgent accessVars;
  mode = config.fleet.daedalus.browserSignIn;
  on = mode != "off";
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
    default = "off";
    description = ''
      The controller's own browser sign-in (a username and password per
      person, sessions kept in the controller's store), beside the control
      plane's Pocket ID sign-in. `off` leaves it dormant; `alongside` answers
      its JSON at `/access/api/` for the app's pages under `/access`, and adds
      `daedalus-access-setup`, which mints the first owner's one-time code on
      the host. `only` is the same door with the legacy panel sign-in
      (Auth.js with Pocket ID, the break-glass local login) switched off:
      the controller is then the only browser authority, and `alongside`
      is the way back. Needs `privateWeb`.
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
      "DAEDALUS_WEB_SIGNIN=${mode}"
    ];
    # The app's own half of `only`: no Auth.js, no local login, and the
    # controller's word on its socket for who is signed in.
    fleet.apps.daedalus.env = lib.mkIf (mode == "only") { PANEL_SIGNIN = "controller"; };
    environment.systemPackages = [ setup ];
  };
}
