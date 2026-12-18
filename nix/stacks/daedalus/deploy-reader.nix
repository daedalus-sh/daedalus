# The deploy reader's switch and what it reads with (wave 6.8.2). The reader
# itself (agent/edge/src/deploy.rs, container `daedalus-deploy-reader`) is in
# controller.nix beside the other sealed readers; here are its two
# credentials, each the reader's alone:
#
# - GitHub: host/deploy-grant.sh opens with what it is. One installation
#   token per account the box trusts, `metadata`, `contents`, `pages` and
#   `deployments` read only, published 0400 to the reader's uid as
#   /run/daedalus-deploy-binding/github.json with the installations' facts
#   (no token in them). The primary token is never published.
# - Vercel: the box's token, rendered from its one encrypted home
#   (site/vault/vercel-api-token.sops) into the same binding, never copied
#   elsewhere. A rotation restarts the reader, which re-runs the render.
#
# Off by default: the controller's deploy pages then answer these sources as
# unreachable (reads.rs `Unsourced`), as they have so far.
{
  config,
  lib,
  pkgs,
  hostUid,
  mkSecretRender,
  ...
}:
let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    mkAgent
    haveGithubApp
    githubAppField
    githubTokenDir
    ;
  # controller.nix's `deployBinding`, mounted into the reader at /run/binding.
  dir = "/run/daedalus-deploy-binding";
  on = config.fleet.modules.daedalus.enable && config.fleet.daedalus.deployReader.enable;
  readerUid = hostUid config.fleet.daedalus.adapterUids.deploy;
  vercelVault = "${config.fleet.site.runtimeSource}/vault/vercel-api-token.sops";
  haveVercel = builtins.pathExists vercelVault;
  script = mkAgent {
    name = "daedalus-deploy-grant";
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
      OUT_DIR = dir;
      READER_UID = readerUid;
    };
    files = [
      ./host/github-lib.sh
      ./host/deploy-grant.sh
    ];
  };
in
{
  options.fleet.daedalus.deployReader.enable = lib.mkEnableOption ''
    the deploy reader: GitHub (read-only grants of its own, one per
    installation), Vercel, the registry and the apps' icons, read for the
    controller's deploy pages from a sealed container of their own
  '';

  config = lib.mkIf on (
    lib.mkMerge [
      {
        # The reader mounts it whether or not a credential is there yet. Its
        # one owner is root: the grant (root, no DAC_OVERRIDE) writes
        # github.json here and the Vercel render (dirOwner below) keeps it
        # so. Both files are handed to the reader's uid, 0400.
        systemd.tmpfiles.rules = [ "d ${dir} 0755 root root -" ];
      }
      (lib.mkIf haveGithubApp {
        systemd.services.daedalus-deploy-grant = {
          description = "Mint the deploy reader's read-only GitHub grants";
          after = [
            "network-online.target"
            "daedalus-github-token.service"
          ];
          wants = [ "network-online.target" ];
          serviceConfig = (import ../../platform/lib/hardening-lib.nix).hardening // {
            Type = "oneshot";
            ExecStart = "${script}/bin/daedalus-deploy-grant";
            # Per account: a listing, a mint and a revocation.
            TimeoutStartSec = "5min";
            UMask = "0077";
            ProtectSystem = "strict";
            ProtectHome = true;
            ReadWritePaths = [ "-${dir}" ];
            PrivateDevices = true;
            RestrictAddressFamilies = [
              "AF_UNIX"
              "AF_INET"
              "AF_INET6"
            ];
            RestrictNamespaces = true;
            SystemCallArchitectures = "native";
            # CHOWN hands the file to the reader; DAC_READ_SEARCH reads the
            # primary minter's installation files and the previous grant back.
            CapabilityBoundingSet = [
              "CAP_CHOWN"
              "CAP_DAC_READ_SEARCH"
            ];
          };
        };
        # GitHub's hour, every 20 minutes. Monotonic, so never on the hour.
        systemd.timers.daedalus-deploy-grant = {
          wantedBy = [ "timers.target" ];
          timerConfig = {
            OnBootSec = "3min";
            OnUnitActiveSec = "20min";
          };
        };
        # The facts follow the primary minter: each time it writes, the grant
        # republishes them (and mints, unless it did within the minute).
        systemd.paths.daedalus-deploy-grant = {
          wantedBy = [ "multi-user.target" ];
          pathConfig.PathChanged = [
            "${githubTokenDir}/installation.json"
            "${githubTokenDir}/installations.json"
          ];
        };
        sops.secrets."github-app-pem".restartUnits = [ "daedalus-deploy-grant.service" ];
        fleet.monitoredJobs.daedalus-deploy-grant = { };
        # Nothing hidden: the grant's journal is readable in the log viewer.
        fleet.daedalus.viewer.units = [ "daedalus-deploy-grant" ];
      })
      (lib.mkIf haveVercel {
        fleet.daedalus.viewer.units = [ "daedalus-deploy-vercel-key" ];
        systemd.services.daedalus-deploy-vercel-key = mkSecretRender {
          description = "Render the Vercel token for the deploy reader";
          prep = ''
            KEY=$(tr -d '\n' < ${config.sops.secrets."vercel-api-token".path})
          '';
          content = "$KEY";
          gates = [ "podman-daedalus-deploy-reader.service" ];
          inherit dir;
          # The tmpfiles rule's owner, so the render never re-owns the dir.
          dirOwner = "root";
          dirGroup = "root";
          file = "${dir}/vercel-token";
          owner = readerUid;
          group = readerUid;
        };
        systemd.services.podman-daedalus-deploy-reader = {
          requires = [ "daedalus-deploy-vercel-key.service" ];
          after = [ "daedalus-deploy-vercel-key.service" ];
        };
        sops.secrets."vercel-api-token".restartUnits = [ "podman-daedalus-deploy-reader.service" ];
      })
    ]
  );
}
