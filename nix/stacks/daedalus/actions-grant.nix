# The Actions tabs as tab inputs (wave 6.2.2): `actions.runs.github`,
# `actions.workflows.github` and `actions.minutes.github`
# (agent/src/service/web/daily/inputs/actions.rs), read by the feed reader
# (agent/edge/src/feed/live/actions.rs) with a grant of their own.
#
# The grant (host/feeds-actions-grant.sh opens with what it is): one
# installation token per account the box trusts, `actions: read` and
# `metadata: read` only, on that account's watched repositories alone,
# published beside the feed grant as /run/daedalus-feeds-grant/actions.json
# (mounted into daedalus-feeds alone, controller.nix) with the repositories
# the tabs watch, and beside them the watched repositories' workflow files
# as text (actions-files.json), which the host reads with the primary token
# so the reader needs no `contents`. The primary token never is published.
# Dormant until one of the three inputs is `both` or `rust` in
# site/dispatch.json, and only where the App's key is on the box.
{
  config,
  lib,
  pkgs,
  hostUid,
  ...
}:
let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    mkAgent
    haveGithubApp
    githubAppField
    githubTokenDir
    registryApps
    ;
  inputs = {
    "actions.runs.github" = "ACTIONS_RUNS";
    "actions.workflows.github" = "ACTIONS_WORKFLOWS";
    "actions.minutes.github" = "ACTIONS_MINUTES";
  };
  active = lib.any (
    id:
    builtins.elem (config.fleet.daedalus.dispatch.${id} or "node") [
      "both"
      "rust"
    ]
  ) (builtins.attrNames inputs);
  grant = config.fleet.modules.daedalus.enable && active && haveGithubApp;
  # controller.nix's `feedGrantDir`: an active Actions input reads the feed,
  # so the reader runs and the directory exists, mounted at /run/grant.
  dir = "/run/daedalus-feeds-grant";
  vercelVault = "${config.fleet.site.runtimeSource}/vault/vercel-api-token.sops";
  haveVercel = builtins.pathExists vercelVault;
  script = mkAgent {
    name = "daedalus-feeds-actions-grant";
    runtimeInputs = [
      pkgs.openssl
      pkgs.curl
      pkgs.jq
      pkgs.coreutils
      pkgs.gnused # gh_redact
    ];
    vars = {
      PEM = config.sops.secrets."github-app-pem".path;
      CLIENT_ID = githubAppField "clientId";
      OWNER = githubAppField "owner";
      OWNER_ID = config.fleet.github.expectedOwnerId;
      TOKEN_DIR = githubTokenDir;
      APPS = builtins.toJSON (builtins.attrNames registryApps);
      VERCEL_TOKEN_FILE = if haveVercel then config.sops.secrets."vercel-api-token".path else "";
      OUT_DIR = dir;
      READER_UID = hostUid config.fleet.daedalus.adapterUids.feeds;
    };
    files = [
      ./host/github-lib.sh
      ./host/feeds-actions-grant.sh
    ];
  };
in
{
  config = lib.mkMerge [
    (lib.mkIf config.fleet.modules.daedalus.enable {
      fleet.daedalus.metricInputs = inputs;
    })
    (lib.mkIf grant {
      systemd.services.daedalus-feeds-actions-grant = {
        description = "Mint the feed reader's read-only GitHub Actions grants";
        after = [
          "network-online.target"
          "daedalus-github-token.service"
        ];
        wants = [ "network-online.target" ];
        serviceConfig = (import ../../platform/lib/hardening-lib.nix).hardening // {
          Type = "oneshot";
          ExecStart = "${script}/bin/daedalus-feeds-actions-grant";
          # Per account: a listing, a probe, a mint, a check and two
          # revocations; then the off-box list, at most a few dozen reads.
          TimeoutStartSec = "5min";
          UMask = "0077";
          ProtectSystem = "strict";
          ProtectHome = true;
          ReadWritePaths = [ dir ];
          PrivateDevices = true;
          RestrictAddressFamilies = [
            "AF_UNIX"
            "AF_INET"
            "AF_INET6"
          ];
          RestrictNamespaces = true;
          SystemCallArchitectures = "native";
          # CHOWN hands the file to the reader; DAC_READ_SEARCH reads the
          # primary minter's files and the previous grant back.
          CapabilityBoundingSet = [
            "CAP_CHOWN"
            "CAP_DAC_READ_SEARCH"
          ];
        };
      };
      # GitHub's hour, every 20 minutes, as the feed grant. Monotonic, so
      # never on the hour.
      systemd.timers.daedalus-feeds-actions-grant = {
        wantedBy = [ "timers.target" ];
        timerConfig = {
          OnBootSec = "3min";
          OnUnitActiveSec = "20min";
        };
      };
      sops.secrets."github-app-pem".restartUnits = [ "daedalus-feeds-actions-grant.service" ];
      fleet.monitoredJobs.daedalus-feeds-actions-grant = { };
    })
  ];
}
