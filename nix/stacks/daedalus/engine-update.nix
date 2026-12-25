# daedalus-engine-update — the host side of the root helper's `engine-update`
# verb: the engine's own upgrade path.
#
# The engine reaches a box as the configuration's `daedalus` flake input,
# pinned by rev in its flake.lock, and nothing moves that pin on its own: the
# weekly upgrade names the inputs it touches and the engine is not one of
# them (platform/autoupgrade). This is the deliberate move, done the way
# Server › Updates moves an image — the app asks the root helper, and this
# unit fast-forwards the engine clone, asks nix to re-resolve the input,
# builds, commits the lock, switches, verifies that the control plane answers
# again, reverts if it does not, and pushes.
# The machine in agent/updates (engine.rs) decides every step; host/engine-run.sh
# carries each effect out (wave 6.7.6, the only driver since 6.7.7).
#
# Its own module beside daedalus.nix, like build-agent.nix: a verb with a
# script, a unit and a reaper is a page of nix, and daedalus.nix is long
# enough. Gated like the control plane itself.
#
# What it reads from elsewhere, and why each is a derivation rather than a copy:
#   FLAKE, SITE_DIR   fleet.config.repo and fleet.site.path — where the lock
#                     and site.json live. The override it refuses on is read
#                     from site.json at run time, never from nix (nix does not
#                     read that key; an Apply that sets it is already governed
#                     by it — agent controller/apply_run.rs).
#   CONTROL_PLANE_HOST, HEALTH_PATH
#                     fleet.webApps.daedalus — the address and health path the
#                     control plane publishes, which is what "came back" is
#                     checked against, through the proxy on fleet.lanIp.

{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    verbsDir
    controllerDir
    siteLock
    workspacesDir
    mkUpdateReaper
    mkAgent
    mkRootVerb
    operatorHomeVars
    commitVars
    grafanaVars
    ;

  updateScript = mkAgent {
    name = "daedalus-engine-update";
    # SC2016: the effects and replies are jq programs, as in build-agent.nix.
    excludeShellChecks = [ "SC2016" ];
    runtimeInputs = [
      pkgs.jq
      pkgs.git
      pkgs.curl
      pkgs.gnugrep
      pkgs.util-linux # setpriv, flock
      pkgs.coreutils
      pkgs.gawk # lib.sh log_errtail
      config.fleet.runner.package # fleet-runner: build, activate, look, undo
      config.fleet.upgradeGuard.package # fleet-switch-guard (host/lib.sh)
      pkgs.openssh # git fetch and push over ssh, as the operator
      pkgs.gnused # host/grafana-lib.sh
      pkgs.gnutar
      pkgs.diffutils
      config.systemd.package
    ];
    vars =
      operatorHomeVars
      // commitVars
      // grafanaVars
      // {
        UPDATE_KIND = "engine";
        ENGINE_FOLLOW = config.fleet.daedalus.follow;
        DAEDALUS_ENGINE_READY = "${controllerDir}/engine-ready";
        SITE_LOCK = siteLock;
        PROBE_DELAY = "5";
        SWITCH_DELAY = "20";
        VERBS_DIR = verbsDir;
        FLAKE = config.fleet.config.repo;
        SITE_DIR = config.fleet.site.path;
        LOCKFILE = config.fleet.rebuildLock;
        HOSTNAME = config.networking.hostName;
        CONTROL_PLANE_HOST = config.fleet.webApps.daedalus.hostname;
        HEALTH_PATH = config.fleet.webApps.daedalus.healthPath;
        LAN_IP = config.fleet.lanIp;
        # The workspace lock the clone is mutated under (host/lib.sh).
        WORKSPACES_DIR = workspacesDir;
      };
    files = [
      ./host/lib.sh
      ./host/grafana-lib.sh
      ./host/update-site.sh
      ./host/maintenance-run.sh
      ./host/engine-run.sh
    ];
  };

  # The status file's undertaker (host/update-reaper.sh), shared by every
  # rebuilding verb.
  updateReaper = mkUpdateReaper {
    name = "daedalus-engine-update-reaper";
    statusFile = "engine-update-status.json";
    quietKey = "engine-update";
    nextSteps = "Nothing was necessarily committed — check `journalctl -u 'daedalus-engine-update@*'` and `git log` in ${config.fleet.config.repo}";
  };
in

{
  # The sibling of the image update: it takes the shared rebuild lock, commits
  # to the flake, and switches the system. What is different is the file it
  # moves — flake.lock — and the second tree it touches, the engine clone the
  # control plane runs out of. It moves the whole engine input, so its own
  # ExecStart changes on exactly the commits it applies: mkRootVerb's
  # `restartIfChanged = false` is what keeps that switch from SIGTERMing the
  # run before its verify and push. A failed update means
  # the box may have been rolled back without anyone watching the page that
  # started it — the page it restarts, no less — so it mails.
  #
  # The run waits for the replacement controller's readiness receipt
  # (updates-plan.nix). Since 6.7.7 there is no other engine driver.
  config = lib.mkIf config.fleet.modules.daedalus.enable (mkRootVerb {
    verb = "engine-update";
    unit = "daedalus-engine-update";
    description = "Move the engine's flake pin and rebuild, on daedalus's behalf";
    verbDescription = "Fast-forward the engine clone, move the configuration's lock onto it and rebuild";
    script = updateScript;
    # A fetch, a build of the whole system against a new engine, two
    # switch attempts and a verify that may wait ten minutes for the
    # control plane.
    timeoutStartSec = 70 * 60;
    # `{actor}`: nothing to choose — one input, one branch.
    payloadMax = 1024;
    execStopPost = [
      "${updateReaper}/bin/daedalus-engine-update-reaper"
    ];
    unitAttrs = {
      after = [
        "network-online.target"
        "linger-users.service"
      ];
      wants = [ "network-online.target" ];
    };
  });
}
