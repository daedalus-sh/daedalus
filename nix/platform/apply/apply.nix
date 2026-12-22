# fleet-apply — the one command that lands every local change: commit and
# push the engine clone, move the lock onto it, build, test, switch, commit
# and push this configuration. Run as the operator after reading `git status`
# in both trees; the body and its usage are in apply.sh.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  apply = pkgs.writeShellApplication {
    name = "fleet-apply";
    runtimeInputs = [
      pkgs.git
      pkgs.jq
      pkgs.coreutils
      pkgs.gawk
      pkgs.gnused
      pkgs.gnugrep
      pkgs.util-linux # flock
      pkgs.openssh # git push over ssh
    ];
    # nix, sudo, systemctl and fleet-switch-guard come from
    # the system PATH: the system's own, not a store copy of them.
    text = ''
      RUNNER=${lib.getExe config.fleet.runner.package}
      CONFIG=${lib.escapeShellArg config.fleet.config.repo}
      ENGINE=${lib.escapeShellArg "${config.fleet.operator.home}/projects/daedalus"}
      HOST=${lib.escapeShellArg config.networking.hostName}
      LOCKFILE=${lib.escapeShellArg config.fleet.rebuildLock}
      ${builtins.readFile ./apply.sh}
    '';
  };
in
{
  environment.systemPackages = [ apply ];
}
