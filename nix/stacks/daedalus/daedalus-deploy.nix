# The deploy platform. The controller is its only writer: its store keeps the
# ledger and allows one publication at a time.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    directHook
    siteLock
    verbsDir
    workspaceRoot
    workspacesDir
    workspaceIconsDir
    envDir
    repoDir
    imageDir
    builderDir
    ;

  lockGroup = "daedalus-site-read";
  # Match the host editor's sopsStatic (verbs-lib.nix). Only encryption
  # runs here. No identity or decrypted vault is mounted in the controller.
  sopsStatic = pkgs.sops.overrideAttrs (old: {
    env = (old.env or { }) // {
      CGO_ENABLED = "0";
    };
  });
  vaultPolicy = config.fleet.site.source + "/.sops.yaml";
  immutablePolicy = builtins.path {
    name = "daedalus-vault-policy.yaml";
    path = vaultPolicy;
  };
  vaultRecipients =
    pkgs.runCommand "daedalus-vault-recipients"
      {
        nativeBuildInputs = [ (pkgs.python3.withPackages (ps: [ ps.pyyaml ])) ];
        policy = immutablePolicy;
      }
      ''
        python3 ${./assets/deploy-recipients.py} "$policy" "$out"
      '';
  # Every stack's env for the control plane, merged.
  dashboardEnv = lib.foldl' (env: d: env // d.env) { } (lib.attrValues config.fleet.dashboard);
in
{
  config = lib.mkMerge [
    {
      assertions = [
        {
          assertion = !directHook || builtins.pathExists vaultPolicy;
          message = "The deploy platform requires site/.sops.yaml for write-only vault encryption.";
        }
      ];
    }
    (lib.mkIf directHook {
      # Preserve root's existing inode: the shared read and the root
      # verbs' exclusive flock must always refer to the same file.
      users.groups.${lockGroup} = { };
      systemd.tmpfiles.rules = [
        "f ${siteLock} 0640 root ${lockGroup} -"
        "z ${siteLock} 0640 root ${lockGroup} -"
      ];

      systemd.services.daedalus-controller = {
        environment = {
          DAEDALUS_DEPLOY_SOPS_CONFIG = toString immutablePolicy;
          DAEDALUS_DEPLOY_SOPS = "${sopsStatic}/bin/sops";
          DAEDALUS_DEPLOY_SCHEDULER = "1";
          DAEDALUS_DEPLOY_SITE_LOCK = siteLock;
          # The box's identity, the registry's name from its module's
          # fleet.dashboard.
          DAEDALUS_DEPLOY_BASE_DOMAIN = config.fleet.baseDomain;
          DAEDALUS_DEPLOY_GITHUB_OWNER = config.fleet.github.owner;
          DAEDALUS_DEPLOY_REGISTRY_HOST = dashboardEnv.REGISTRY_HOST or "";
          # The box builds' logs (build-agent.nix).
          DAEDALUS_DEPLOY_BUILD_LOGS = config.fleet.builder.logDir;
          # What the registry pages read: the root verbs' status files, the
          # deploy units' records, the workspaces snapshot and the clones'
          # root (Shotter's pointers are its module's to name).
          DAEDALUS_DEPLOY_VERBS = verbsDir;
          # The engine version the Apply stamps on its commit: this rev's.
          DAEDALUS_ENGINE_VERSION = (lib.importJSON ../../../ui/package.json).version;
          DAEDALUS_DEPLOY_STATE = "/var/lib/app-deploy";
          DAEDALUS_DEPLOY_WORKSPACES = "${workspacesDir}/workspaces.json";
          DAEDALUS_DEPLOY_WORKSPACE_ROOT = workspaceRoot;
          # Each workspace's icon, which the controller exports every
          # quarter hour for the session host (web/deploy/served.rs).
          DAEDALUS_DEPLOY_WORKSPACE_ICONS = workspaceIconsDir;
          # The containers' env snapshot (its values are secret material:
          # the app tab masks them, the reveal answers one) and the repo
          # facts (the operator secrets' history).
          DAEDALUS_DEPLOY_ENV = envDir;
          DAEDALUS_DEPLOY_REPO_FACTS = "${repoDir}/repo.json";
          # Apps › Builder: the image-freshness probe and the builder snapshot.
          DAEDALUS_DEPLOY_IMAGE_FRESHNESS = "${imageDir}/freshness.json";
          # Which Daedalus this server follows, and the newest release.
          DAEDALUS_ENGINE_FOLLOW = config.fleet.daedalus.follow;
          DAEDALUS_ENGINE_RELEASE = "${imageDir}/engine-release.json";
          DAEDALUS_DEPLOY_BUILDER_FACTS = "${builderDir}/builder.json";
        };
        serviceConfig = {
          EnvironmentFile = [ vaultRecipients ];
          SupplementaryGroups = [ lockGroup ];
          # The controller already reads this operator-owned checkout.
          # Only ciphertext names are consumed; no decryption key, extra
          # mount or writable site directory is needed.
          ReadOnlyPaths = [
            siteLock
            "-${config.fleet.config.repo}/site/vault/apps"
          ];
          ReadWritePaths = [ workspaceIconsDir ];
        };
      };
    })
  ];
}
