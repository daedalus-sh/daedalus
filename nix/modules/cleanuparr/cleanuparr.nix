# cleanuparr — download-queue hygiene for the *arr stack
# (Cleanuparr/cleanuparr). Fills the layer Janitorr does NOT: Janitorr
# prunes the *library* on disk pressure, Cleanuparr watches the live
# download *queue* — removing stalled/failed/metadata-stuck grabs,
# blocking known malware/junk torrents, and triggering searches for
# missing + cutoff-unmet items. It is the maintained successor to
# Decluttarr and Huntarr (both retired/abandoned), so it replaces two
# dead projects with one.
#
# Traefik handles inbound access on iso-cleanuparr. The separate internal
# gluetun-cleanuparr bridge carries API requests. Both subnets are guarded.
# downloads maps the saved host alias to the VPN owner's private address.
#   Sonarr       http://host.containers.internal:8989
#   Radarr       http://host.containers.internal:7878
#   qBittorrent  http://host.containers.internal:8090
# Poll-based — no inbound webhooks, and nothing on the box calls it: the
# dashboard counts its work out of Loki.
#
# Config lives entirely in the web UI (connection details for the arrs
# + download client, and every cleanup rule), persisted to /config as
# SQLite — there is no dotenv, hence no sops secret here. Its qBittorrent
# client has NO username or password set today, so qBittorrent lets it in
# by its exact address (its gluetun-cleanuparr link, /32): the one entry
# in the subnet whitelist modules/tv/qbittorrent-auth.nix converges. Enter
# `admin` and the WebUI password in Settings › Download Clients, then drop
# that entry.
#
# ── books are out of scope, and only two of three reasons are structural
#
# Shelfmark grabs book torrents through the same qBittorrent (see
# modules/shelfmark), so "does Cleanuparr eat them" is a real question.
# Today it cannot:
#
#   Queue Cleaner    walks the *arr QUEUES. Registered instances are
#                    Sonarr and Radarr only — no Readarr — and a book
#                    torrent is in neither queue, so it is invisible.
#   Content Blocker  same, per-*arr and scoped to those two.
#   Download Cleaner the one feature that sweeps the CLIENT by category,
#                    which WOULD reach them. Currently disabled, with no
#                    seeding rules defined.
#
# The third is a setting, not a structure. If Download Cleaner is ever
# switched on, exclude book torrents by the identity shelfmark gives
# them: qBittorrent category `books`, tag `shelfmark`. Both are declared
# in modules/shelfmark precisely so this exclusion is possible — the UI
# fields are the per-rule category list and `ignored_downloads`.
#
# The flip side: nothing prunes seeding book torrents either. They
# accumulate until Download Cleaner is configured for that category.
#
# Auth: native OIDC against Pocket ID, the one login.
# There is no forward-auth gate: the app cannot run without its own
# account, so a gate would only be a second sign-in. Settings → Account
# holds the OIDC pair and has Exclusive Mode on, which refuses the local
# password; its recovery path is a database edit, so Pocket ID being down
# means no Cleanuparr UI until it is back. Its local-address bypass must
# stay off: traefik's requests would count as local. /health is
# [AllowAnonymous] (200 when healthy), the gatus healthPath.
#
# User: image honours PUID/PGID (default 1000) → host 100999 under the
# rootless subuid map; /config is pre-created with that ownership.
#
# The host brings:
#   fleet.modules.cleanuparr.enable  the switch (default off, as every catalog module)
#   fleet.images.cleanuparr          the digest-pinned image

{
  config,
  appRun,
  lib,
  mkRootlessContainer,
  ...
}:

{
  options.fleet.modules.cleanuparr.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = "Cleanuparr — download-queue hygiene for the *arr stack.";
  };

  config = lib.mkIf config.fleet.modules.cleanuparr.enable {
    fleet.daedalus.metricInputs."media.cleanup.loki" = "MEDIA_CLEANUP";
    # Isolated bridge (traefik-only) comes from webApps.isolated below —
    # do NOT also list "traefik" here.
    # Isolation supplies the private attachment and the run registration.

    # PUID 1000 → host 100999; /config must exist with that ownership or
    # a fresh install fails on first write (holds the SQLite state).
    # Lives in the tv/ group: it janitors the media fleet's download queues.
    fleet.statePaths."${config.fleet.stateRoot}/tv/cleanuparr".uid = 1000;

    # Native OIDC. The app round-trips through /api/auth/oidc/callback
    # (login) and /api/account/oidc/link/callback (linking an account).
    #
    # No `consumers`: 2.10 keeps OIDC settings in its own SQLite, with no
    # env override, so the pair is pasted into Settings → Account once.
    # The client is still declarative — a rebuilt IdP re-converges it.
    # PKCE stays on: the app sends code_challenge S256.
    fleet.ssoClients.cleanuparr-app = {
      displayName = "Cleanuparr";
      description = "Download-queue cleanup & malware blocking";
      launchURL = "https://${config.fleet.webApps.cleanuparr.hostname}";
      callbackURLs = [
        "https://${config.fleet.webApps.cleanuparr.hostname}/api/auth/oidc/callback"
        "https://${config.fleet.webApps.cleanuparr.hostname}/api/account/oidc/link/callback"
      ];
      logoutCallbackURLs = [ "https://${config.fleet.webApps.cleanuparr.hostname}" ];
    };

    # The private bridge's pin (webApps.isolated): the subnet it was made
    # with — an existing bridge keeps its address, so this is what the
    # iso guard's rules name.
    fleet.bridgeSubnets.iso-cleanuparr = lib.mkDefault (
      config.fleet.allocations.subnet "iso-cleanuparr" "10.89.11.0/24"
    );
    fleet.webApps.cleanuparr = {
      serviceName = config.fleet.moduleDefinitions.cleanuparr.native.routes.cleanuparr.run;
      port = config.fleet.moduleDefinitions.cleanuparr.native.routes.cleanuparr.port;
      healthPath = config.fleet.moduleDefinitions.cleanuparr.native.routes.cleanuparr.probe; # AllowAnonymous liveness probe → gatus
      isolated = true;
    };

    virtualisation.oci-containers.containers.cleanuparr = mkRootlessContainer {
      inherit ((appRun "cleanuparr" "cleanuparr")) image;

      inherit ((appRun "cleanuparr" "cleanuparr")) environment;

      inherit ((appRun "cleanuparr" "cleanuparr")) volumes;
    };
  };
}
