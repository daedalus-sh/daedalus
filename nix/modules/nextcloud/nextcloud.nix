# nextcloud — app + redis on nextcloud-net, custom-built image +
# host-side cron timer. The database lives on the shared app-db
# cluster (stacks/app-db); config.php holds the live connection
# values (dbhost=pg, db/role `nextcloud`).
#
# nextcloud-net carries inter-container DNS (redis). The app container
# also joins app-db-net (to dial `pg`) and traefik-net so traefik
# dials it as `http://nextcloud-app:80` without host-publishing. The
# websecure + cfweb dual-router shape is materialized by
# `exposeRemotely = true`.
#
# A version upgrade. The entrypoint runs `occ upgrade` on first start (one
# major at a time); the rest is by hand, because it is slow and would block
# startup. Before a MAJOR: `occ app:list --disabled` — a disabled app whose
# code still sits in custom_apps can crash 35's post-upgrade schema check and
# leave maintenance mode on (server#65453); `occ app:remove` it first. Take a
# `zfs snapshot` of the state dataset and a `pg_dump -Fc nextcloud` (exec in
# `pg`) — the database is on the shared cluster, so a dataset rollback is not
# the way back for it. After, each as
# `podman exec -u www-data nextcloud-app php occ <cmd>`:
#   db:add-missing-indices, db:add-missing-columns, db:add-missing-primary-keys
#   maintenance:repair --include-expensive
#   db:schema:check -v   (exit 1 is normal: it lists tables of long-removed
#     apps, migrations of disabled ones — systemtags owns oc_systemtag's
#     etag/color — and upstream's known false positives, server#64505)

{
  config,
  appRun,
  lib,
  pkgs,
  mkRootlessContainer,
  mkDotenvSecret,
  mkLocalImage,
  mkSecretRender,
  hostUid,
  ...
}:

let
  # The base release, tag + digest — the one place it is pinned (the tag is
  # also the built image's version). Moved from System › Updates (the
  # `nextcloud-ffmpeg` row): the rebuild builds the image on it and restarts
  # the app; then run the post-upgrade `occ` commands above by hand. A new
  # MAJOR asks for the name typed first (majorCeremony below), one at a time.
  nextcloudBase = config.fleet.images.nextcloud-ffmpeg;

  # Official nextcloud:N doesn't ship ffmpeg, but the preview generator
  # and `recognize` ML app both want it. Build localhost/nextcloud-ffmpeg
  # once via the systemd oneshot below; podman layer-caches subsequent
  # builds (~instant).
  nextcloudImageBuildDir = pkgs.writeTextDir "Containerfile" ''
    ARG BASE
    FROM ''${BASE}
    RUN apt-get update \
     && apt-get install -y --no-install-recommends ffmpeg \
     && apt-get clean \
     && rm -rf /var/lib/apt/lists/*
  '';

  nextcloudImage = mkLocalImage {
    name = "nextcloud-ffmpeg";
    bases.BASE = nextcloudBase;
    contextDir = nextcloudImageBuildDir;
    gates = [ "podman-nextcloud-app.service" ];
  };
in
{
  options.fleet.modules.nextcloud.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = "Nextcloud file sync: app + redis on a custom-built image.";
  };
  options.fleet.modules.nextcloud.exposeRemotely = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = "Publish it through the tunnel as well as on the LAN.";
  };
  options.fleet.nextcloud.externalRoots = lib.mkOption {
    type = lib.types.listOf lib.types.str;
    default = [ ];
    example = [ "/tank/family" ];
    description = ''
      Host directories Nextcloud's External Storage app serves, each
      bind-mounted at the SAME path inside the container — the path is what
      `occ files_external` records in the database, so it must not change
      between the two sides. Whose folders these are is the host's business
      (usually `fleet.data` entries); the stack only needs the list. Order is
      the order of the bind mounts.
    '';
  };

  config = lib.mkIf config.fleet.modules.nextcloud.enable {
    fleet.daedalus.viewer.units = [
      "nextcloud-cron"
      "nextcloud-image-build"
    ];
    # The read-only credentials the control plane reads this stack with
    # (site/vault/modules/daedalus/service-keys.sops, rendered by its dashboard-keys unit).
    fleet.dashboard.nextcloud.serviceKeys = [ "NEXTCLOUD_KEY" ];

    fleet.manualPins = lib.mkMerge [
      nextcloudImage.pins
      {
        nextcloud-ffmpeg = {
          upstream = "nextcloud/server";
          note = "After a bump, run the occ chores in the module header by hand; a major is one step at a time.";
        };
      }
    ];

    # A re-pull of `34` is a minor or a patch and moves like any pin; `35` is
    # an upgrade Nextcloud runs on first start and will not skip a major for.
    fleet.imageUpdates.nextcloud-ffmpeg.majorCeremony = "to a new major is an upgrade Nextcloud runs on its first start and cannot skip a major for: move one at a time, then run the occ chores in stacks/nextcloud's header by hand";

    # REDIS_HOST_PASSWORD (one sops source, two consumers: the app's
    # redis.config.php reads it from env; the redis server gets it via
    # the rendered redis.conf below): env.sops, decrypted to
    # /run/secrets/nextcloud-env at activation. Edit with `sops env.sops`.
    # The DB password lives in config.php (mutable app state), sourced
    # from the app-db bootstrap env (they must stay in sync — rotation
    # of the nextcloud db password means updating config.php too).
    sops.secrets."nextcloud-env" = mkDotenvSecret (
      config.fleet.site.moduleVault + "/nextcloud/env.sops"
    );

    # redis.conf on tmpfs: the stock entrypoint drops privileges to the
    # image's redis user only when argv is `redis-server <conf...>` — a
    # password-in-cmd shell wrapper would defeat the drop and run redis
    # as container root. The file is owned by the container redis uid
    # (999 → host 100998) so the dropped process can read it; the DIR is
    # mounted (not the file) so a re-render can't pin a stale inode.
    systemd.services.nextcloud-redis-conf = mkSecretRender {
      description = "Render redis.conf for nextcloud-redis (requirepass from sops)";
      gates = [ "podman-nextcloud-redis.service" ];
      dir = "/run/nextcloud-redis-conf";
      file = "/run/nextcloud-redis-conf/redis.conf";
      owner = hostUid 999;
      prep = ''
        REDIS_HOST_PASSWORD=$(grep '^REDIS_HOST_PASSWORD=' /run/secrets/nextcloud-env | cut -d= -f2-)
      '';
      content = ''
        requirepass ''${REDIS_HOST_PASSWORD}
        dir /data
      '';
    };

    # Database on the shared app-db cluster: role + db + env file with
    # DATABASE_URL, materialized by app-db-nextcloud-bootstrap.service
    # (see stacks/app-db/). config.php holds the live connection values.
    fleet.appDatabases.nextcloud.consumers = [ "nextcloud-app" ];

    fleet.networkRuns = {
      # The app resolves redis via REDIS_HOST (redis.config.php overrides
      # config.php's legacy redis block), so the container name is enough.
      nextcloud-redis.endpoints.cache = {
        bridge = "nextcloud";
        protocol = "tcp";
        port = 6379;
      };
      nextcloud-app.peers.redis = {
        run = "nextcloud-redis";
        endpoint = "cache";
      };
      # Observe new routed IPv4 packets only. Cache clients share this bridge.
      nextcloud-redis.observeOutbound = lib.mkIf config.fleet.modules.monitoring.enable { };
      nextcloud-redis.attachments = [ "nextcloud" ];
      nextcloud-app.attachments = [
        "nextcloud"
        "app-db"
        "traefik"
      ]; # config.php dials pg:5432
    };

    fleet.logStacks.nextcloud = [
      "nextcloud-app"
      "nextcloud-redis"
    ];

    fleet.statePaths = {
      "${config.fleet.stateRoot}/nextcloud/nc_config".uid = 33; # www-data
      "${config.fleet.stateRoot}/nextcloud/nc_redis".uid = 999;
    };

    # Split-horizon publish — same hostname for LAN (websecure) + off-LAN
    # (cfweb via CF tunnel), wildcard cert covers both. HSTS is set by
    # Nextcloud itself in its .htaccess/config.php.
    fleet.webApps.nextcloud = {
      serviceName = config.fleet.moduleDefinitions.nextcloud.native.routes.nextcloud.run;
      port = config.fleet.moduleDefinitions.nextcloud.native.routes.nextcloud.port;
      inherit (config.fleet.modules.nextcloud) exposeRemotely;
    };

    virtualisation.oci-containers.containers.nextcloud-redis = mkRootlessContainer {
      inherit ((appRun "nextcloud" "nextcloud-redis")) image;

      volumes = [
        "${config.fleet.stateRoot}/nextcloud/nc_redis:/data"
        "/run/nextcloud-redis-conf:/etc/redis:ro"
      ];

      # Stock entrypoint: `redis-server <conf>` argv → gosu-drop to the
      # redis user (uid 999 → host 100998) before serving. The requirepass
      # lives in the rendered conf, not in argv or env.
      cmd = [
        "redis-server"
        "/etc/redis/redis.conf"
      ];
    };

    virtualisation.oci-containers.containers.nextcloud-app = mkRootlessContainer {
      # Built by nextcloud-image-build below; the tag carries the build
      # context hash so digest/Containerfile bumps restart the app.
      inherit (nextcloudImage) image;
      dependsOn = [ "nextcloud-redis" ];

      volumes =
        (appRun "nextcloud" "nextcloud-app").volumes
        # Only the external-storage paths occ actually serves — NOT the whole
        # bulk pool. A Nextcloud compromise (public, RCE-prone) cannot reach the
        # photo archive, the media library or the backups. Verified via
        # `occ files_external:list`.
        ++ map (p: "${p}:${p}") config.fleet.nextcloud.externalRoots;

      environment = {
        REDIS_HOST = config.fleet.networkPlan.nextcloud-app.peers.redis.address.host;
        # No POSTGRES_* vars: the instance is installed, so the image
        # only reads DB settings from config.php.

        TRUSTED_PROXIES = config.fleet.bridgeSubnets.traefik;
        PHP_MEMORY_LIMIT = "2G";
        NEXTCLOUD_TRUSTED_DOMAINS = config.fleet.webApps.nextcloud.hostname;
        NEXTCLOUD_INIT_HTACCESS = "true";

        # Nextcloud config.php overrides (NC_<key> -> config[key]).
        "NC_overwrite.cli.url" = "https://${config.fleet.webApps.nextcloud.hostname}";
        "NC_overwriteprotocol" = "https";
        "NC_default_phone_region" = "UY";
        # 2 = warning (upstream default). 0 would be full debug — floods
        # nextcloud.log on the 16K-recordsize, frequent-snapshot dataset.
        "NC_loglevel" = "2";
        # >= 24 disables the window gate: background jobs may run at any
        # hour (100 is also upstream's "not configured" default).
        "NC_maintenance_window_start" = "100";
      };

      # REDIS_HOST_PASSWORD — read by the stock entrypoint's
      # redis.config.php; no entrypoint override needed.
      environmentFiles = [ config.sops.secrets."nextcloud-env".path ];

      extraOptions = [
        # tmpfs for /tmp speeds up the `recognize` ML app per its README.
        "--tmpfs=/tmp:exec"
      ];
    };

    systemd.services.nextcloud-image-build = nextcloudImage.service;

    # Nextcloud expects cron.php every 5 min for background jobs
    # (file scans, notifications, indexing). Official image doesn't ship
    # cron — podman-exec from a host-side systemd timer instead.
    systemd.services.nextcloud-cron = {
      description = "Run Nextcloud cron.php inside the nextcloud-app container";
      after = [ "podman-nextcloud-app.service" ];
      requires = [ "podman-nextcloud-app.service" ];
      serviceConfig = {
        Type = "oneshot";
        User = config.fleet.operator.user;
        Environment = "XDG_RUNTIME_DIR=${config.fleet.operator.runtimeDir}";
        ExecStart = "${pkgs.podman}/bin/podman exec -u www-data nextcloud-app php -f /var/www/html/cron.php";
      };
    };

    systemd.timers.nextcloud-cron = {
      description = "Run Nextcloud cron every 5 minutes";
      wantedBy = [ "timers.target" ];
      partOf = [ "nextcloud-cron.service" ];
      timerConfig = {
        OnCalendar = "*:0/5";
        Persistent = true; # catch up if the server was off
      };
    };
  };
}
