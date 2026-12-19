# immich — photo backup + ML. 4 containers on immich-net (server + ML +
# postgres + redis). Custom bridge because the server dials postgres and
# redis by DNS name (DB_HOSTNAME=database, REDIS_HOSTNAME=redis); pasta
# doesn't do inter-container DNS, a user-defined bridge does (via
# netavark/aardvark-dns). The server container also joins traefik-net:
# traefik dials the UI on 2283 by container DNS, and prometheus (same
# bridge) scrapes the api/microservices metrics ports 8081/8082 — no
# host ports published.
#
# Faithful translation of the upstream docker-compose to rootless
# oci-containers. Notable deviations:
#   - ML uses the -openvino tag for Alder Lake iGPU acceleration
#     (~5-10x faster than CPU on CLIP + face detection + OCR).
#   - Server + ML both get /dev/dri (QSV transcoding + OpenVINO).
#   - --userns=keep-id:uid=1000 maps container `node` (UID 1000) to
#     the host operator (compose runs rootful, so this is rootless-only).
#   - --network=immich-net:alias=database / :alias=redis preserves the
#     standard hostnames the server expects.
#   - IMMICH_TRUSTED_PROXIES set because traefik is in front.
#
# Postgres image is non-negotiable: ghcr.io/immich-app/postgres:<major>-vectorchord*
# — Immich uses the `vectorchord` extension for vector similarity
# (face recognition, smart search), built into this custom image.
#
# Storage layout:
#   <fleet.data.photos>/         UPLOAD_LOCATION
#     upload/                    fresh uploads
#     library/<storageLabel>/    managed, template-organized
#     thumbs/, encoded-video/    regenerable
#     profile/, backups/         avatars + auto pg_dumps
#   <stateRoot>/immich/{postgres19,model-cache}/   on NVMe

{
  config,
  appRun,
  lib,
  mkRootlessContainer,
  mkDotenvSecret,
  ...
}:

let
  # The server tag. Bump intentionally — iOS app version mismatches stall
  # background sync silently.

  # The ML tag, normally the server's, moved with it as one lockstep. Held
  # at v3.4.1 because v3.4.2 shipped no `-openvino` build: its workflow could
  # not clone onnxruntime, which Microsoft had made private. Upstream says to
  # keep v3.4.1-openvino with a v3.4.2 server (immich-app/immich#33470; no
  # ML changes in 3.4.2). Keep both tags in the lock. Restore
  # `fleet.imageUpdates.immich.lockstep = [ "immich-machine-learning" ]`,
  # once a release ships its openvino image.

  # The tag carries two versions that move by hand, never by the Update button:
  #  - the PostgreSQL MAJOR (19 since 2026-12-05, from 18; the newest Immich publishes). A new major will not
  #    open the old data dir, so it is a dump/restore into a NEW directory:
  #    stop immich + ML, `pg_dump --clean --if-exists` from the old container,
  #    initdb the new major in a throwaway container on the new dir (same
  #    POSTGRES_USER/DB/INITDB_ARGS, TZ and env file; --network none), restore
  #    with psql --single-transaction ON_ERROR_STOP plus the search_path `sed`
  #    from docs.immich.app/administration/backup-and-restore, compare a
  #    row-count/schema fingerprint of both, then point the volume below at
  #    the new dir. The immich server must never start against the empty dir:
  #    it would migrate it and show the first-admin onboarding page.
  #  - the vchord version (1.5.0 here). Immich runs ALTER EXTENSION UPDATE and
  #    reindexes on its own when the image carries a newer one; never go
  #    backwards ("currently has … activated").
  immichPostgresImage =
    config.fleet.images.${config.fleet.moduleDefinitions.immich.components.immich-postgres.pin};
in
{
  options.fleet.modules.immich.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = "Immich photo backup and ML, with its own postgres.";
  };
  options.fleet.modules.immich.exposeRemotely = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = "Publish it through the tunnel as well as on the LAN.";
  };
  config = lib.mkIf config.fleet.modules.immich.enable {
    fleet.daedalus.metricInputs."home.photos.storage" = "PHOTOS_STORAGE";
    # The read-only credentials the control plane reads this stack with
    # (site/vault/modules/daedalus/service-keys.sops, rendered by its dashboard-keys unit).
    fleet.dashboard.immich.serviceKeys = [ "IMMICH_API_KEY" ];

    # Its next tag is a PostgreSQL major or a vchord move, per the comment on
    # `immichPostgresImage`: a dump/restore or a reindex, never a pin edit.
    fleet.imageUpdates.immich-postgres.updatable = false;

    # POSTGRES_PASSWORD + DB_PASSWORD (shared by db and server): sops-encrypted env.sops, decrypted to
    # /run/secrets/immich-env at activation. Edit with `sops env.sops`.
    sops.secrets."immich-env" = mkDotenvSecret (config.fleet.site.moduleVault + "/immich/env.sops");

    fleet.networkRuns = {
      immich-postgres.attachments = [ "immich:alias=database" ];
      immich-redis.attachments = [ "immich:alias=redis" ];
      immich-machine-learning.attachments = [ "immich" ];
      immich.attachments = [
        "immich"
        "traefik"
      ];
    };

    fleet.logStacks.immich = [
      "immich"
      "immich-postgres"
      "immich-redis"
      "immich-machine-learning"
    ];

    fleet.statePaths = {
      "${config.fleet.stateRoot}/immich/model-cache".uid = 1000;
      # The PostgreSQL data dir, named for its major (see the note on
      # immichPostgresImage): the next major restores into a new one. Since
      # 18 the image's entrypoint keeps the cluster in a subdir of it named
      # for the major (`19/`).
      "${config.fleet.stateRoot}/immich/postgres19" = {
        uid = 999;
        mode = "0700";
      };
    };

    # One webApp: the UI (exposed remotely). The two telemetry ports (8081
    # api, 8082 microservices) are NOT published as web routes — prometheus
    # scrapes them directly by container DNS on traefik-net (see
    # prometheusScrapes below), so routing them through traefik + pi-hole +
    # gatus would be redundant surface for endpoints nobody browses by hand.
    fleet.webApps.immich = {
      serviceName = config.fleet.moduleDefinitions.immich.native.routes.immich.run;
      port = config.fleet.moduleDefinitions.immich.native.routes.immich.port;
      inherit (config.fleet.modules.immich) exposeRemotely;
    };

    # Bridge scrape — prometheus is on traefik-net too (see monitoring.nix).
    fleet.prometheusScrapes = [
      {
        job_name = "immich-api";
        static_configs = [ { targets = [ "immich:8081" ]; } ];
      }
      {
        job_name = "immich-microservices";
        static_configs = [ { targets = [ "immich:8082" ]; } ];
      }
    ];

    fleet.grafanaDashboardsByFolder."Services".immich = builtins.readFile ./assets/dashboard.json;

    virtualisation.oci-containers.containers.immich-postgres = mkRootlessContainer {
      image = immichPostgresImage;

      inherit ((appRun "immich" "immich-postgres")) volumes;

      environment = (appRun "immich" "immich-postgres").environment // {
        POSTGRES_USER = "immich";
        # Applied only on first initdb — can't be added later without
        # offline pg_checksums. Cheap insurance against bit-rot.
      };

      # POSTGRES_PASSWORD + DB_PASSWORD (same value, both keys consumed natively).
      environmentFiles = [ config.sops.secrets."immich-env".path ];

      extraOptions = [
        "--shm-size=128m"
      ];
    };

    virtualisation.oci-containers.containers.immich-redis = mkRootlessContainer {
      inherit ((appRun "immich" "immich-redis")) image;

    };

    virtualisation.oci-containers.containers.immich-machine-learning = mkRootlessContainer {
      inherit ((appRun "immich" "immich-machine-learning")) image;

      # The revised model set (3.3+, upstream's default "in a later release"):
      # fixes OpenVINO's occasional wrong outputs; no re-run of jobs needed.
      environment.MACHINE_LEARNING_MODEL_REVISION = "v2";

      # Keep the search model's TEXT half loaded so a search never waits on a
      # cold load. MODEL_TTL stays at its default (300s): an idle worker exits
      # and its replacement preloads only this, so the visual, OCR and face
      # models still leave memory between uploads (~1 GB resident, not ~7.6).
      # The name must match Admin › Machine Learning › Smart Search exactly —
      # any other spelling loads a second, unused copy (fixed upstream after
      # 3.3.6). Change both together.
      environment.MACHINE_LEARNING_PRELOAD__CLIP__TEXTUAL = "ViT-B-16-SigLIP2__webli";

      inherit ((appRun "immich" "immich-machine-learning")) volumes;

      extraOptions = [
        "--device=/dev/dri:/dev/dri"
      ];
    };

    virtualisation.oci-containers.containers.immich = mkRootlessContainer {
      inherit ((appRun "immich" "immich")) image;
      dependsOn = [
        "immich-postgres"
        "immich-redis"
        "immich-machine-learning"
      ];

      volumes = [
        "${config.fleet.data.photos}:/data"
        "/etc/localtime:/etc/localtime:ro"
      ];

      environment = (appRun "immich" "immich").environment // {
        # Match the bridge aliases above.
        DB_HOSTNAME = "database";
        DB_USERNAME = "immich";
        REDIS_HOSTNAME = "redis";

        # Honor X-Forwarded-For from traefik (correct IPs in audit logs).
        # Traefik dials immich over traefik-net, so the trusted peer is
        # that bridge's subnet (pinned in stacks/traefik).
        IMMICH_TRUSTED_PROXIES = config.fleet.bridgeSubnets.traefik;
        # /metrics on :8081 (api) + :8082 (microservices).
        # Bind explicitly to IPv4. Immich's default host is `::`, and from
        # v3.4.2 (@opentelemetry/exporter-prometheus 0.300.0) the metrics
        # server builds its base URL as `http://:::8081/` — invalid, so it
        # answers every scrape with 400 and both targets read up=0. The
        # bridges are IPv4-only, so 0.0.0.0 loses nothing for the API.
        IMMICH_HOST = "0.0.0.0";
      };

      # DB_PASSWORD — same env file as postgres so they stay in sync.
      environmentFiles = [ config.sops.secrets."immich-env".path ];

      extraOptions = [
        "--device=/dev/dri:/dev/dri" # iGPU for QSV transcoding
        "--userns=keep-id:uid=1000,gid=1000" # node (UID 1000) → the operator
      ];
    };
  };
}
