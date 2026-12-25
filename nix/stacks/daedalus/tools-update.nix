# daedalus-tools-update — the host side of the root helper's `tools-update`
# verb: a change to the list of tools (site/tools.json). A new version is
# looked up at its maker, written down with its fingerprints and committed.
# The other computers follow through their agent; this one is built again only
# when something it runs itself changed (platform/tools builds it).
# The machine in agent/updates (tools.rs) decides, host/tools-run.sh carries
# each effect out.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    verbsDir
    mkUpdateReaper
    mkAgent
    mkRootVerb
    operatorHomeVars
    commitVars
    grafanaVars
    ;

  updateScript = mkAgent {
    name = "daedalus-tools-update";
    # SC2016: the effects and replies are jq programs, as in build-agent.nix.
    excludeShellChecks = [ "SC2016" ];
    runtimeInputs = [
      pkgs.jq
      pkgs.git
      pkgs.curl
      pkgs.gnupg # a maker's signature
      pkgs.gnugrep
      pkgs.gnused # host/grafana-lib.sh
      pkgs.diffutils # cmp
      pkgs.util-linux # setpriv, flock
      pkgs.coreutils
      pkgs.gawk
      config.fleet.runner.package # fleet-runner: build, activate, undo
      config.fleet.upgradeGuard.package # fleet-switch-guard (host/lib.sh)
      pkgs.openssh # git push over ssh
    ];
    vars =
      operatorHomeVars
      // commitVars
      // grafanaVars
      // {
        UPDATE_KIND = "tools";
        VERBS_DIR = verbsDir;
        FLAKE = config.fleet.config.repo;
        SITE_DIR = config.fleet.site.path;
        LOCKFILE = config.fleet.rebuildLock;
        HOSTNAME = config.networking.hostName;
      };
    files = [
      ./host/lib.sh
      ./host/grafana-lib.sh
      ./host/update-site.sh
      ./host/maintenance-run.sh
      ./host/tools-run.sh
    ];
  };

  updateReaper = mkUpdateReaper {
    name = "daedalus-tools-update-reaper";
    statusFile = "tools-update-status.json";
    quietKey = "tools-update";
    nextSteps = "Check `journalctl -u 'daedalus-tools-update@*'` and `git log` in ${config.fleet.config.repo}";
  };
in
{
  config = lib.mkIf config.fleet.modules.daedalus.enable (mkRootVerb {
    verb = "tools-update";
    unit = "daedalus-tools-update";
    description = "Change the list of tools, on daedalus's behalf";
    verbDescription = "Change which tools run where and in which version";
    script = updateScript;
    # Pages, a build that fetches each tool, two switches and the way back.
    timeoutStartSec = 60 * 60;
    # `{change, actor}`: a few short strings.
    payloadMax = 4096;
    execStopPost = [ "${updateReaper}/bin/daedalus-tools-update-reaper" ];
    unitAttrs = {
      after = [
        "network-online.target"
        "linger-users.service"
      ];
      wants = [ "network-online.target" ];
    };
  });
}
