# access — the browser sign-in, the controller's own (waves 6.4.2 and 6.4.5;
# agent/src/service/web/access.rs, agent/people). Part of the daedalus stack;
# never imports its siblings.
#
# On with the private UI (`fleet.daedalus.privateWeb`), and the only one: the
# controller answers /access/api/* (JSON: sign-in, first-owner setup, sign-out,
# an owner's list of people) for the pages at /access, and its own session
# decides every operation. `daedalus-access-setup` on PATH mints the first
# owner's one-time code on the host. Pocket ID, its client for this app (kept
# until the rollback window closes) and every other app's sign-in are
# untouched; so are SSH and the recovery path (recovery.nix).
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; }) mkAgent accessVars;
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
  config = lib.mkIf (config.fleet.modules.daedalus.enable && config.fleet.daedalus.privateWeb) {
    environment.systemPackages = [ setup ];
  };
}
