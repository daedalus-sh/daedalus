# seerr — request & discovery front-end for the Jellyfin + *arr stack
# (seerr-team/seerr, the continuation of jellyseerr + overseerr). Single
# container on traefik-net; traefik dials http://seerr:5055. LAN-only:
# household requests + operator-facing.
#
# Runs as the image's `node` user (uid 1000 -> host 100999 under rootless
# podman), which must own /app/config on disk (100999:100999).
#
# Upstreams are configured in the web UI, not here:
#   - Jellyfin  http://jellyfin:8096                     (traefik-net, tv.nix)
#   - Radarr and Sonarr use the historical host.containers.internal alias
#     on 7878 and 8989. downloads maps it to the private gluetun-seerr link.
#
# Every GET /api/v1/request (a metrics exporter scrapes it every 30s) makes seerr ask
# both *arrs for their quality profiles. When that call fails the promise
# goes unhandled and Next.js prints the whole AxiosError: ~150 lines, with
# the *arr API key in the URL (`?apikey=`), in `params` and in the raw
# request header block. From 09-21 to 09-28 those calls stalled ~30% of the
# time (the leaking rootless-netns pasta, see configuration.nix "Container
# runtime"): ~500k lines a day, and the Sonarr + Radarr keys in journald in
# plaintext. Both keys were rotated on 2026-09-28. assets/redact-stderr.cjs,
# preloaded below, turns an AxiosError into one line and redacts
# credential-shaped values from anything else on console.error/warn before
# it reaches stderr, so neither the flood nor the key comes back.

{
  config,
  appRun,
  lib,
  mkRootlessContainer,
  ...
}:

{
  options.fleet.modules.seerr.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = "Seerr — request and discovery front-end for Jellyfin.";
  };

  config = lib.mkIf config.fleet.modules.seerr.enable {
    # The read-only credentials the control plane reads this stack with
    # (site/vault/modules/daedalus/service-keys.sops, rendered by its dashboard-keys unit).
    fleet.dashboard.seerr.serviceKeys = [ "SEERR_API_KEY" ];

    # Multiple modules contribute bridges. Keep the deployed route order.
    fleet.networkRuns.seerr.priority = [
      "seerr"
      "traefik"
      "app-db"
      "daedalus-modules"
    ];
    fleet.networkRuns.seerr.attachments = [
      "traefik"
      "app-db"
    ];

    # Database on the shared app-db cluster (see stacks/app-db/); the
    # container joins app-db-net and dials `pg` by container DNS.
    fleet.appDatabases.seerr.consumers = [ "seerr" ];

    # The image's node user (uid 1000) maps to host 100999; the config
    # dir must exist with that ownership or a fresh install fails on
    # first write. Lives in the tv/ group with the *arrs it fronts.
    fleet.statePaths."${config.fleet.stateRoot}/tv/seerr".uid = 1000;

    fleet.webApps.seerr = {
      serviceName = config.fleet.moduleDefinitions.seerr.native.routes.seerr.run;
      port = config.fleet.moduleDefinitions.seerr.native.routes.seerr.port;
    };

    virtualisation.oci-containers.containers.seerr = mkRootlessContainer {
      inherit ((appRun "seerr" "seerr")) image;

      volumes = [
        "${config.fleet.stateRoot}/tv/seerr:/app/config"
        "${./assets/redact-stderr.cjs}:/opt/redact-stderr.cjs:ro"
      ];

      environment = (appRun "seerr" "seerr").environment // {
        DB_HOST = "pg";
        DB_USER = "seerr";
        # Default is debug — which logs "Starting scheduled job: <name>"
        # every 60s (the Download Sync job among them). info drops that
        # per-minute chatter. Unhandled rejections bypass the app logger
        # (Next.js prints them on console.error); the preload handles those.
        # `npm start` hands this to the node it spawns.
      };

      # DB_PASS from the app-db bootstrap env file.
      environmentFiles = [ config.fleet.appDatabases.seerr.envFile ];

    };
  };
}
