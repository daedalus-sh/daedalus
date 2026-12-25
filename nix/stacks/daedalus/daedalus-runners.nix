# daedalus-runners — the host half of GitHub Actions runners: the one root
# verb that registers a just-in-time runner on a repository as the GitHub App
# (host/runner-github.sh, which opens with why the key stays on the host),
# and the directory it answers in. It waits for the App
# (daedalus-github.nix holds its credentials). The runners themselves run on
# the operator's other machines, through the agent (agent/README.md "GitHub
# runners"); nothing here runs a job. Part of the daedalus stack; never
# imports its siblings.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    haveGithubApp
    runnerJitDir
    mkRootVerb
    ;
  inherit (import ./verbs-lib.nix { inherit config lib pkgs; }) runnerGithubScript;
in

{
  config = lib.mkIf (config.fleet.modules.daedalus.enable && haveGithubApp) (
    lib.mkMerge [
      {
        # Where the verb publishes a runner's config: root's alone to write,
        # so nothing the container controls can be planted at a name; `d` with
        # no age, the script prunes what is older than two minutes itself.
        systemd.tmpfiles.settings."10-daedalus-runner-jit".${runnerJitDir}.d = {
          mode = "0755";
          user = "root";
          group = "root";
        };
      }
      (mkRootVerb {
        verb = "runner-github";
        unit = "daedalus-runner-github";
        description = "Register or remove a GitHub Actions runner on daedalus's behalf";
        verbDescription = "Register a just-in-time Actions runner on one repository, or remove one";
        script = runnerGithubScript;
        # Four GitHub calls at 15 s each at most.
        timeoutStartSec = 120;
        # {op, owner, repo, run, name, labels} or {op, owner, repo, runner}.
        payloadMax = 2048;
        # A refusal is shown where it was asked and exits 0; what mails is
        # the key being unable to sign.
        unitAttrs = {
          after = [ "network-online.target" ];
          wants = [ "network-online.target" ];
        };
        serviceConfig = (import ../../platform/lib/hardening-lib.nix).hardening // {
          # The JWT, the token and the curl configs live in a mktemp dir in
          # its private /tmp (the shared hardening).
          UMask = "0077";
          ProtectSystem = "strict";
          ProtectHome = true;
          ReadWritePaths = [ runnerJitDir ];
          PrivateDevices = true;
          RestrictAddressFamilies = [
            "AF_UNIX"
            "AF_INET"
            "AF_INET6"
          ];
          RestrictNamespaces = true;
          SystemCallArchitectures = "native";
          # CHOWN: the published config is the operator's; SETUID/SETGID: the
          # drop to the operator that asks whose directory it is (host/lib.sh
          # write_json_atomic).
          CapabilityBoundingSet = [
            "CAP_CHOWN"
            "CAP_DAC_READ_SEARCH"
            "CAP_SETUID"
            "CAP_SETGID"
          ];
        };
      })
    ]
  );
}
