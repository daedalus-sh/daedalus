# Deploy ownership. The controller (Rust) is the deploy platform's only
# writer since Daedalus 1.0 wave 6.8.6: Node's deploy code, its change
# capture, the passive copy and the transfer tooling are gone. What stays on
# the shared cluster is the ownership gate (assets/deploy-gate.sql): the
# owner row the Rust Apply fences on. A site that never ran the 6.8.4
# transfer starts under Rust ownership at the default writer.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    controllerDir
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

  cfg = config.fleet.daedalus;
  inherit (cfg) deployWriter;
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
  # Every stack's env for the control plane, merged as container.nix does.
  dashboardEnv = lib.foldl' (env: d: env // d.env) { } (lib.attrValues config.fleet.dashboard);
  # Shotter's state as the app mounts it (fleet.dashboard's volumes): the
  # post-deploy screenshot pointers the app page reads.
  shotterVolume = lib.findFirst (v: lib.hasSuffix ":/shotter:ro" v) null (
    lib.concatMap (d: d.volumes or [ ]) (lib.attrValues config.fleet.dashboard)
  );
  gateReady = "${pkgs.systemd}/bin/systemctl is-active --quiet daedalus-deploy-gate.service";
  gate = pkgs.writeShellApplication {
    name = "daedalus-deploy-gate";
    runtimeInputs = [
      pkgs.podman
      pkgs.coreutils
    ];
    runtimeEnv = {
      DB = "daedalus";
      SQL = "${./assets/deploy-gate.sql}";
      WRITER = toString deployWriter.generation;
      # What the capture (6.8.2–6.8.5) and the handoff tool left behind.
      STALE = lib.concatStringsSep " " [
        "${config.fleet.machineState}/controller-deploy/pgpass"
        "${config.fleet.machineState}/controller-deploy/handoff.pgpass"
        "${controllerDir}/deploy-mirror.json"
      ];
    };
    text = builtins.readFile ./assets/deploy-gate.sh;
  };
in
{
  options.fleet.daedalus.deployWriter = {
    epoch = lib.mkOption {
      type = lib.types.strMatching "[a-zA-Z0-9._-]{1,256}";
      default = "initial";
      description = ''
        The deploy ownership epoch the controller's ledger holds. A site that
        ran the 6.8.4 transfer names the epoch it reviewed then; a new site
        keeps the default, under which the controller's store starts empty.
      '';
    };
    generation = lib.mkOption {
      type = lib.types.ints.between 1 9007199254740991;
      default = 1;
      description = ''
        The Rust writer's generation, acknowledged by both deploy stores: the
        controller's ledger and the owner row on the shared cluster.
      '';
    };
  };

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
      assertions = [
        {
          assertion = lib.versionAtLeast pkgs.postgresql.version "17";
          message = "The deploy gate needs libpq 17 or later for the cluster's direct-TLS door.";
        }
      ];
      fleet.dashboard.deploy-owner.env.DAEDALUS_DEPLOY_GENERATION = "rust";

      # Every start of the cluster runs it again. It installs the gate where
      # none is, drops what the capture left, and fails unless the owner row
      # names this writer.
      systemd.services.daedalus-deploy-gate = {
        description = "Converge the deploy ownership gate on the control plane's database";
        requires = [ "podman-pg.service" ];
        after = [
          "podman-pg.service"
          "state-paths.service"
          "app-db-daedalus-bootstrap.service"
        ];
        wantedBy = [
          "multi-user.target"
          "podman-pg.service"
        ];
        serviceConfig = {
          Type = "oneshot";
          RemainAfterExit = true;
          User = config.fleet.operator.user;
          Environment = "XDG_RUNTIME_DIR=${config.fleet.operator.runtimeDir}";
          ExecStart = lib.getExe gate;
          Restart = "on-failure";
          RestartSec = "15s";
        };
        unitConfig.StartLimitIntervalSec = 0;
      };
      fleet.monitoredJobs.daedalus-deploy-gate = { };
      fleet.daedalus.viewer.units = [ "daedalus-deploy-gate" ];

      # Order starts, without tying either lifetime to every PG restart.
      systemd.services.podman-app-daedalus = {
        wants = [ "daedalus-deploy-gate.service" ];
        after = [ "daedalus-deploy-gate.service" ];
        serviceConfig.ExecStartPre = lib.mkBefore [ gateReady ];
      };

      systemd.services.daedalus-controller = {
        wants = [ "daedalus-deploy-gate.service" ];
        after = [ "daedalus-deploy-gate.service" ];
        environment = {
          DAEDALUS_DEPLOY_SOPS_CONFIG = toString immutablePolicy;
          DAEDALUS_DEPLOY_SOPS = "${sopsStatic}/bin/sops";
          DAEDALUS_DEPLOY_SCHEDULER = "1";
          DAEDALUS_DEPLOY_SITE_LOCK = siteLock;
          DAEDALUS_DEPLOY_GENERATION = "rust";
          DAEDALUS_DEPLOY_EPOCH = deployWriter.epoch;
          DAEDALUS_DEPLOY_WRITER_GENERATION = toString deployWriter.generation;
          # The box's identity as the app reads it (container.nix, the
          # registry module's fleet.dashboard).
          DAEDALUS_DEPLOY_BASE_DOMAIN = config.fleet.baseDomain;
          DAEDALUS_DEPLOY_GITHUB_OWNER = config.fleet.github.owner;
          DAEDALUS_DEPLOY_REGISTRY_HOST = dashboardEnv.REGISTRY_HOST or "";
          # The box builds' logs (build-agent.nix).
          DAEDALUS_DEPLOY_BUILD_LOGS = config.fleet.builder.logDir;
          # What the registry pages read: the root verbs' status files, the
          # deploy units' records, the workspaces snapshot and the clones'
          # root, Shotter's pointers.
          DAEDALUS_DEPLOY_VERBS = verbsDir;
          # The engine version the Apply stamps on its commit (wave 6.10.1;
          # the app read it from the package.json it runs out of): the
          # image's, which is this rev's, or in dev mode the checkout's own,
          # read when the Apply asks, as the app read its /app mount.
          DAEDALUS_ENGINE_VERSION = (lib.importJSON ../../../app/package.json).version;
          DAEDALUS_ENGINE_PACKAGE_JSON = lib.mkIf (
            config.fleet.daedalus.source == "dev"
          ) "${config.fleet.apps.daedalus.source.path}/package.json";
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
          DAEDALUS_DEPLOY_BUILDER_FACTS = "${builderDir}/builder.json";
          DAEDALUS_DEPLOY_SHOTTER =
            if shotterVolume == null then "" else lib.removeSuffix ":/shotter:ro" shotterVolume;
        };
        serviceConfig = {
          ExecStartPre = lib.mkBefore [ gateReady ];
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
