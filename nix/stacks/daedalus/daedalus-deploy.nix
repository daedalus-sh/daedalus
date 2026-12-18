# daedalus-deploy — the deploy platform beside Node (Daedalus 1.0 area 6.8).
# Node stays the deploy platform's authority: its app registry, its build
# queue and scheduler, its webhook, and the six tables they keep. What this
# adds is a passive copy of those tables in the controller's store (wave
# 6.8.2): a change stream captured on Node's database (assets/deploy-capture.sql)
# and followed, one committed transaction at a time, by the controller
# (agent/src/service/deploy.rs), which compares the copy with its source by
# count and content. Nothing here writes to Node's tables, starts a build or
# a deploy, or answers a request. Off by default; part of the daedalus stack
# (daedalus.nix holds the switch).
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    controllerDir
    verbsDir
    workspaceRoot
    workspacesDir
    envDir
    repoDir
    imageDir
    builderDir
    ;

  mirror = config.fleet.daedalus.deployMirror.enable;
  db = config.fleet.appDatabases.daedalus or null;
  role = "daedalus_deploy_history";
  dir = "${config.fleet.machineState}/controller-deploy";
  passFile = "${dir}/pgpass";
  # Every stack's env for the control plane, merged as container.nix does.
  dashboardEnv = lib.foldl' (env: d: env // d.env) { } (lib.attrValues config.fleet.dashboard);
  # Shotter's state as the app mounts it (fleet.dashboard's volumes): the
  # post-deploy screenshot pointers the app page reads.
  shotterVolume = lib.findFirst (v: lib.hasSuffix ":/shotter:ro" v) null (
    lib.concatMap (d: d.volumes or [ ]) (lib.attrValues config.fleet.dashboard)
  );
  psql = pkgs.postgresql;
  capture = pkgs.writeShellApplication {
    name = "daedalus-deploy-capture";
    runtimeInputs = [
      pkgs.podman
      pkgs.coreutils
      pkgs.gnugrep
    ];
    runtimeEnv = {
      MODE = if mirror then "install" else "remove";
      DB = "daedalus";
      ROLE = role;
      PASSFILE = passFile;
      SQL = "${./assets/deploy-capture.sql}";
    };
    text = builtins.readFile ./assets/deploy-capture.sh;
  };
in
{
  options.fleet.daedalus.deployMirror.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = ''
      Capture every change to the deploy platform's tables (the app registry,
      its variables and tasks, deploys, builds and webhook deliveries) into a
      bounded, ordered queue on the shared cluster, and keep a passive copy of
      them in the controller's store, compared with the source at its
      checkpoint. The app stays the authority: nothing is built, deployed or
      answered from the copy. Off removes the capture.
    '';
  };

  config =
    lib.mkIf (config.fleet.modules.daedalus.enable && config.fleet.modules.app-db.enable && db != null)
      (
        lib.mkMerge [
          {
            assertions = [
              {
                assertion = lib.versionAtLeast psql.version "17";
                message = "fleet.daedalus.deployMirror needs libpq 17 or later for the cluster's direct-TLS door.";
              }
            ];
            # Every start of the cluster runs it again: a crash empties the queue
            # (it is unlogged), and the bootstrap starts a new epoch. Off, it
            # drops what an earlier generation installed, and finds nothing else.
            systemd.services.daedalus-deploy-capture = {
              description = "Converge the deploy platform's change stream on the control plane's database";
              requires = [ "podman-pg.service" ];
              after = [
                "podman-pg.service"
                "state-paths.service"
                "app-db-daedalus-bootstrap.service"
                "podman-app-daedalus.service"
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
                ExecStart = lib.getExe capture;
                Restart = "on-failure";
                RestartSec = "15s";
              };
              unitConfig.StartLimitIntervalSec = 0;
            };
            fleet.statePaths.${dir}.mode = "0700";
            fleet.monitoredJobs.daedalus-deploy-capture = { };
            fleet.daedalus.viewer.units = [ "daedalus-deploy-capture" ];
          }

          # The controller's half: a psql child, as the read-only role, over the
          # cluster's TLS door, its password in a pgpass file only the child is
          # pointed at.
          (lib.mkIf mirror {
            systemd.services.daedalus-controller = {
              wants = [ "daedalus-deploy-capture.service" ];
              after = [ "daedalus-deploy-capture.service" ];
              environment = {
                DAEDALUS_DEPLOY_PSQL = "${psql}/bin/psql";
                DAEDALUS_DEPLOY_PASSFILE = passFile;
                DAEDALUS_DEPLOY_STATUS = "${controllerDir}/deploy-mirror.json";
                # The box's identity as the app reads it (container.nix, the
                # registry module's fleet.dashboard): the deploy reads beside
                # Node answer with the same hostnames.
                DAEDALUS_DEPLOY_BASE_DOMAIN = config.fleet.baseDomain;
                DAEDALUS_DEPLOY_GITHUB_OWNER = config.fleet.github.owner;
                DAEDALUS_DEPLOY_REGISTRY_HOST = dashboardEnv.REGISTRY_HOST or "";
                # The box builds' logs, which the app reads through its mount.
                DAEDALUS_DEPLOY_BUILD_LOGS = config.fleet.builder.logDir;
                # The files the app's registry pages read through its mounts
                # (container.nix): the root verbs' status files, the deploy
                # units' records and journals, the workspaces snapshot and the
                # clones' root, Shotter's pointers.
                DAEDALUS_DEPLOY_VERBS = verbsDir;
                DAEDALUS_DEPLOY_STATE = "/var/lib/app-deploy";
                DAEDALUS_DEPLOY_WORKSPACES = "${workspacesDir}/workspaces.json";
                DAEDALUS_DEPLOY_WORKSPACE_ROOT = workspaceRoot;
                # The containers' env snapshot (its values are secret material:
                # the app tab masks them, the reveal answers one) and the repo
                # facts (the operator secrets' history).
                DAEDALUS_DEPLOY_ENV = envDir;
                DAEDALUS_DEPLOY_REPO_FACTS = "${repoDir}/repo.json";
                # Apps › Builder: the image-freshness probe (the toolchain rows) and
                # the builder snapshot (its machinery).
                DAEDALUS_DEPLOY_IMAGE_FRESHNESS = "${imageDir}/freshness.json";
                DAEDALUS_DEPLOY_BUILDER_FACTS = "${builderDir}/builder.json";
                DAEDALUS_DEPLOY_SHOTTER =
                  if shotterVolume == null then "" else lib.removeSuffix ":/shotter:ro" shotterVolume;
                DAEDALUS_DEPLOY_DSN = lib.concatStringsSep " " [
                  "host=postgres.${config.fleet.baseDomain}"
                  "port=5432"
                  "dbname=daedalus"
                  "user=${role}"
                  "sslmode=verify-full"
                  "sslnegotiation=direct"
                  "sslrootcert=${config.security.pki.caBundle}"
                  "connect_timeout=10"
                  "keepalives_idle=30"
                  "tcp_user_timeout=30000"
                  "application_name=daedalus-deploy"
                ];
              };
            };
          })
        ]
      );
}
