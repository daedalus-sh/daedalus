# daedalus-runners — the runners GitHub App's host half: its credentials, the
# webhook-secret copy and the one root verb that registers a just-in-time
# Actions runner on a repository (host/runner-github.sh, which opens with why
# the key stays on the host). Everything waits for
# site/vault/github-runners-app.sops to be in the flake. The runners
# themselves run on the operator's other machines, through the agent
# (agent/README.md "GitHub runners"); nothing here runs a job. Part of the
# daedalus stack (daedalus.nix holds the switch, and asserts the App's two
# halves agree); never imports its siblings.
{
  config,
  lib,
  pkgs,
  mkSecretRender,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    runnersAppVault
    haveRunnersApp
    runnersRenderDir
    runnerJitDir
    mkRootVerb
    ;
  inherit (import ./verbs-lib.nix { inherit config lib pkgs; }) runnerGithubScript;
in

{
  config = lib.mkIf (config.fleet.modules.daedalus.enable && haveRunnersApp) (
    lib.mkMerge [
      {
        # One sops JSON file, the first App's shape: `pem`, `webhookSecret`,
        # `clientSecret` (unused). The key is read where it is decrypted, by
        # the root verb below.
        sops.secrets."github-runners-app-pem" = {
          sopsFile = runnersAppVault;
          format = "json";
          key = "pem";
          owner = "root";
          mode = "0400";
        };
        sops.secrets."github-runners-app-webhook-secret" = {
          sopsFile = runnersAppVault;
          format = "json";
          key = "webhookSecret";
          owner = "root";
          mode = "0400";
          restartUnits = [
            "daedalus-github-runners-render.service"
            "podman-app-daedalus.service"
          ];
        };

        # The webhook secret's copy, the container's /github-runners: `install`
        # of the decrypted file, never the heredoc, for the first App's reason
        # (daedalus-github.nix: an HMAC keyed on "secret\n" rejects everything).
        systemd.services.daedalus-github-runners-render = mkSecretRender {
          description = "Copy the runners GitHub App's webhook secret for daedalus to verify deliveries";
          gates = [ "podman-app-daedalus.service" ];
          dir = runnersRenderDir;
          file = "${runnersRenderDir}/source";
          mode = "0444";
          prep = ''
            install -m 0400 -o ${config.fleet.operator.user} -g ${config.fleet.operator.group} ${
              config.sops.secrets."github-runners-app-webhook-secret".path
            } ${runnersRenderDir}/webhook-secret
          '';
          content = "webhook-secret: copied from the sops secret github-runners-app-webhook-secret (site/vault/github-runners-app.sops, key webhookSecret)";
        };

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
        # {op, repo, name, labels} or {op, repo, runner}.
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
