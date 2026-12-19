# Deploy ownership (6.8.2–6.8.5). Passive replication stays on through
# handoff. A reviewed Rust fence is the one opt-in for the controller's
# scheduler, the signed ingress and the GitHub reporter. The intermediate
# paused generation admits neither writer and exposes only the offline
# handoff tool. Never select the old writer by clearing a Rust setting.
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
    envDir
    repoDir
    imageDir
    builderDir
    ;

  cfg = config.fleet.daedalus;
  inherit (cfg.deployMirror) generation writer;
  lockGroup = "daedalus-site-read";
  # Cover every deploy unit modules/apps creates, including apps declared
  # outside the editable registry. No tag poll may race a transfer.
  deployUnits = map (name: "app-${name}-deploy") (
    lib.attrNames (lib.filterAttrs (_: app: app.deploy.enable) config.fleet.apps)
  );
  masked = {
    enable = lib.mkForce false;
    wantedBy = lib.mkForce [ ];
  };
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
  mirror = config.fleet.daedalus.deployMirror.enable;
  # 6.8.5: the follower and its reader stop; the capture schema, its
  # frozen head and the ownership gate stay for the way back.
  inherit (cfg.deployMirror) passive;
  follows = mirror && passive;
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
  mirrorDsn = lib.concatStringsSep " " [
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
  transferPass = "${dir}/handoff.pgpass";
  agent = pkgs.callPackage ../../pkgs/daedalus-agent.nix { };
  handoff = pkgs.writeShellApplication {
    name = "daedalus-deploy-handoff";
    runtimeEnv = {
      DAEDALUS_CONTROLLER_STORE = "${config.fleet.machineState}/controller/core.sqlite";
      DAEDALUS_CONTROLLER_EXPORT = "/run/daedalus-export";
      DAEDALUS_DEPLOY_REBUILD_LOCK = config.fleet.rebuildLock;
      DAEDALUS_DEPLOY_SITE_LOCK = siteLock;
      DAEDALUS_DEPLOY_SYSTEMCTL = "${pkgs.systemd}/bin/systemctl";
      DAEDALUS_DEPLOY_GIT = lib.getExe pkgs.git;
      DAEDALUS_DEPLOY_REPO = config.fleet.config.repo;
      DAEDALUS_DEPLOY_PSQL = "${psql}/bin/psql";
      DAEDALUS_DEPLOY_PG_HOST = "postgres.${config.fleet.baseDomain}";
      DAEDALUS_DEPLOY_CA = config.security.pki.caBundle;
      DAEDALUS_DEPLOY_TRANSFER_PASSFILE = transferPass;
      # Catch up with late, committed deliveries before the frozen copy
      # is compared. The transfer login is never used for this read.
      DAEDALUS_DEPLOY_DSN = mirrorDsn;
      DAEDALUS_DEPLOY_PASSFILE = passFile;
    };
    text = ''
      # reconcile alone also names the reviewed row: kind, token, evidence.
      if [ "$UID" -ne 0 ] || { [ "$#" -ne 4 ] && ! { [ "$#" -eq 7 ] && [ "$1" = reconcile ]; }; }; then
        echo "Run with sudo. Expected action, source, generation and reviewed epoch; reconcile adds kind, token and evidence." >&2
        exit 1
      fi
      row=("''${@:5}")
      ${captureReady}
      export DAEDALUS_DEPLOY_EPOCH="$4"
      # The root-only lock files can be absent on a fresh boot. Use the
      # same lock order as Apply and drop privileges before opening data.
      umask 077
      exec 9>>"$DAEDALUS_DEPLOY_REBUILD_LOCK"
      ${pkgs.util-linux}/bin/flock -n 9
      exec 8>>"$DAEDALUS_DEPLOY_SITE_LOCK"
      ${pkgs.util-linux}/bin/flock -n 8
      exec ${pkgs.util-linux}/bin/setpriv --reuid=${toString config.fleet.operator.uid} \
        --regid=${config.fleet.operator.group} --init-groups --no-new-privs \
        ${agent}/bin/daedalus-agent deploy-handoff "$1" "$2" "$3" "''${row[@]}"
    '';
  };
  # Order starts, without tying controller lifetime to every PG restart.
  # Wants alone lets the scheduler run after a failed convergence.
  gated = generation != null && generation != "paused";
  captureReady = "${pkgs.systemd}/bin/systemctl is-active --quiet daedalus-deploy-capture.service";
  capture = pkgs.writeShellApplication {
    name = "daedalus-deploy-capture";
    runtimeInputs = [
      pkgs.podman
      pkgs.coreutils
      pkgs.gnugrep
    ];
    runtimeEnv = {
      MODE = if mirror then "install" else "remove";
      PASSIVE = if passive then "on" else "off";
      DB = "daedalus";
      ROLE = role;
      PASSFILE = passFile;
      TRANSFER_PASSFILE = if generation == "paused" then transferPass else "";
      HANDOFF_PATH = transferPass;
      EXPECT_OWNER =
        if !gated then
          ""
        else if directHook && writer != null then
          "rust:${toString writer.generation}"
        else
          "legacy:${toString generation}";
      SQL = "${./assets/deploy-capture.sql}";
      GATE = if generation == null then "" else "${./assets/deploy-gate.sql}";
    };
    text = builtins.readFile ./assets/deploy-capture.sh;
  };
in
{
  options.fleet.daedalus.deployMirror.generation = lib.mkOption {
    type = lib.types.nullOr (
      lib.types.either (lib.types.ints.between 1 9007199254740991) (
        lib.types.enum [
          "paused"
          "rust"
        ]
      )
    );
    default = null;
    description = ''
      Stage the durable deployment gate with the current legacy generation.
      Paused and rust stop Node effects. Null is for unconfigured sites only.
      After transfer the PostgreSQL fence independently rejects stale writers.
    '';
  };

  options.fleet.daedalus.deployMirror.writer = lib.mkOption {
    type = lib.types.nullOr (
      lib.types.submodule {
        options = {
          epoch = lib.mkOption {
            type = lib.types.strMatching "[a-zA-Z0-9._-]{1,256}";
            description = "Externally reviewed deploy ownership epoch.";
          };
          generation = lib.mkOption {
            type = lib.types.ints.between 1 9007199254740991;
            description = "Exact generation acknowledged by both deploy stores.";
          };
        };
      }
    );
    default = null;
    description = ''
      Activate the scheduler and signed webhook with the exact transferred
      Rust writer. Set generation to paused and remove writer before a
      transfer in either direction. Resume only after synchronizing both stores.
    '';
  };

  options.fleet.daedalus.deployMirror.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = ''
      Capture every change to the deploy platform's tables (the app registry,
      its variables and tasks, deploys, builds and webhook deliveries) into a
      bounded, ordered queue on the shared cluster, and keep a passive copy of
      them in the controller's store, compared with the source at its
      checkpoint. The passive copy is never the scheduler's source. Only a
      transferred Rust ledger may run it. Off removes the capture.
    '';
  };

  options.fleet.daedalus.deployMirror.passive = lib.mkOption {
    type = lib.types.bool;
    default = true;
    description = ''
      Keep the passive copy following PostgreSQL (Daedalus 1.0 wave 6.8.5).
      False stops it once Rust owns deploys (generation `rust` with its
      writer): the controller runs no follower and no hourly comparison, and
      the reader role loses its login. The capture schema stays installed, so
      the frozen head and the ownership gate the reverse transfer checks are
      kept, and `enable` stays true. The way back sets this to true again,
      in the same generation as `generation = "paused"`.
    '';
  };

  config = lib.mkMerge [
    {
      assertions = [
        {
          assertion =
            generation == null
            || (
              config.fleet.modules.daedalus.enable && config.fleet.modules.app-db.enable && db != null && mirror
            );
          message = "Deploy handoff requires the controller, the app database and passive replication.";
        }
        {
          assertion = passive || (directHook && writer != null && mirror);
          message = "fleet.daedalus.deployMirror.passive = false needs the Rust writer (generation \"rust\" and its writer) with the capture kept on: stop replication only after Rust owns deploys, and turn it back on before a pause.";
        }
        {
          assertion = directHook == (writer != null);
          message = "Rust deployment ownership requires the exact transferred writer fence.";
        }
        {
          assertion = !directHook || (cfg.privateWeb && cfg.deployReader.enable && cfg.deployReporter.enable);
          message = "Rust deployment ownership requires private controller routing, deploy reader and reporter.";
        }
        {
          assertion = !directHook || builtins.pathExists vaultPolicy;
          message = "Rust deployment ownership requires site/.sops.yaml for write-only vault encryption.";
        }
      ];
    }
    (lib.mkIf (config.fleet.modules.daedalus.enable && config.fleet.modules.app-db.enable && db != null)
      (
        lib.mkMerge [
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
              };
              serviceConfig = {
                EnvironmentFile = [ vaultRecipients ];
                SupplementaryGroups = [ lockGroup ];
                # The controller already reads this operator-owned checkout.
                # Only ciphertext names are consumed; no decryption key,
                # extra mount or writable site directory is needed.
                ReadOnlyPaths = [
                  siteLock
                  "-${config.fleet.config.repo}/site/vault/apps"
                ];
              };
            };
          })
          (lib.mkIf gated {
            systemd.services.daedalus-controller.serviceConfig.ExecStartPre = lib.mkBefore [ captureReady ];
            systemd.services.podman-app-daedalus = {
              wants = [ "daedalus-deploy-capture.service" ];
              after = [ "daedalus-deploy-capture.service" ];
              serviceConfig.ExecStartPre = lib.mkBefore [ captureReady ];
            };
          })
          (lib.mkIf (generation == "paused") {
            # Maintenance is test-only. Mask the entry points so late
            # socket activity cannot race the offline inventory check.
            systemd.tmpfiles.rules = [ "z ${siteLock} 0600 root root -" ];
            systemd.sockets.daedalus-root = masked;
            systemd.timers = lib.genAttrs deployUnits (_: masked);
            systemd.services = lib.genAttrs (
              [
                "daedalus-controller"
                "podman-app-daedalus"
              ]
              ++ deployUnits
            ) (_: masked);
            system.preSwitchChecks.daedalus-deploy-window = ''
              case "''${2:-}" in
                test|dry-activate|check) ;;
                *) echo 'The deployment pause is temporary. Use test only.' >&2; exit 1 ;;
              esac
              # Do not interrupt an app in its health check or rollback.
              # Recheck starts and armed timers after masking in the CLI.
              busy=$(${pkgs.systemd}/bin/systemctl list-units --no-legend --no-pager --plain \
                --state=active,activating,deactivating,reloading,refreshing,maintenance \
                'app-*-deploy.service' 'daedalus-build@*.service' 'daedalus-build-cancel@*.service' \
                'daedalus-register@*.service' 'daedalus-apply@*.service' 'daedalus-secret-set@*.service' 2>&1) || exit 1
              if [ -n "$busy" ]; then
                echo 'Wait for builds, deployments and site edits to finish before pausing.' >&2
                exit 1
              fi
            '';
          })
          {
            environment.systemPackages = lib.optional (generation == "paused") handoff;
            fleet.dashboard.deploy-owner.env = lib.mkIf (generation != null) {
              DAEDALUS_DEPLOY_GENERATION = toString generation;
            };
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
              ]
              # Only the original unconfigured bootstrap depends on Node
              # migrations. Handoff requires a provisioned schema up front.
              ++ lib.optional (generation == null) "podman-app-daedalus.service";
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
              environment =
                lib.optionalAttrs follows {
                  DAEDALUS_DEPLOY_PSQL = "${psql}/bin/psql";
                  DAEDALUS_DEPLOY_PASSFILE = passFile;
                  DAEDALUS_DEPLOY_STATUS = "${controllerDir}/deploy-mirror.json";
                  DAEDALUS_DEPLOY_DSN = mirrorDsn;
                }
                // lib.optionalAttrs (!passive) {
                  # 6.8.5: no follower; the Rust ledger serves every read.
                  DAEDALUS_DEPLOY_PASSIVE = "off";
                }
                // {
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
                }
                // lib.optionalAttrs (generation != null) {
                  DAEDALUS_DEPLOY_GENERATION = toString generation;
                }
                // lib.optionalAttrs (writer != null) {
                  DAEDALUS_DEPLOY_EPOCH = writer.epoch;
                  DAEDALUS_DEPLOY_WRITER_GENERATION = toString writer.generation;
                };
            };
          })
        ]
      )
    )
  ];
}
