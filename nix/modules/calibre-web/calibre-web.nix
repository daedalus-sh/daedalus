# calibre-web — Calibre-Web-Automated (CWA) fronting the ebook library and
# auto-importing new books from an ingest folder.
#
# LAN-only; traefik dials http://calibre-web:8083 over an isolated bridge.
#
# Runs as container root (PUID=0/PGID=0): CWA is a Flask app and, like
# vanilla Calibre-Web (and unlike the PHP-FPM linuxserver images), tolerates
# UID 0. Container root -> the host operator (its uid:gid), which owns /config, the
# library, and the ingest folder.
#
# CWA reuses the vanilla Calibre-Web /config (app.db) verbatim — users and
# settings carry over. It BUNDLES Calibre itself (no DOCKER_MODS mod), so
# ebook-convert/calibredb and format conversion work out of the box; the
# External-Binaries path in the UI points at CWA's own calibre install.
#
# Three SEPARATE bind mounts — CWA errors if one bind nests inside another:
#   /calibre-library <- <books>/library    the library (metadata.db + books).
#     CWA auto-detects the library at this fixed path (ignores the old
#     `/books` value in app.db); the container log names which metadata.db
#     it picked.
#   /cwa-book-ingest <- <books>/ingest     a book downloader drops
#     files here; CWA imports them into the library, then DELETES the ingest
#     copy. A bind the downloader shares.
#   /config          <- selfhost/books/calibre-web
#
# The library lives on the HDD pool (`fleet.data.books`) — its own snapshotted
# dataset (the host's `fleet.zfs.datasets`). library/ + ingest/ are siblings in that ONE
# dataset (no separate ingest dataset); ingest churn is caught by snapshots
# but is negligible for ebooks. The binds auto-emit RequiresMountsFor
# (platform/podman.nix), closing the cold-boot race where the container
# could start before the dataset mounts.

{
  config,
  appRun,
  lib,
  mkRootlessContainer,
  ...
}:

{
  options.fleet.modules.calibre-web.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = "Calibre-Web-Automated fronting the ebook library.";
  };
  options.fleet.modules.calibre-web.authGroups = lib.mkOption {
    type = lib.types.listOf lib.types.str;
    default = [ "admins" ];
    description = "Identity-provider groups allowed through the login gate.";
  };
  options.fleet.modules.calibre-web.libraryUser = lib.mkOption {
    type = lib.types.str;
    default = "admin";
    description = "The Calibre-Web account every gated request signs in as (the trusted Remote-User header).";
  };
  config = lib.mkIf config.fleet.modules.calibre-web.enable {
    fleet.daedalus.metricInputs."media.calibre.storage" = "BOOKS_STORAGE";
    # The read-only credentials the control plane reads this stack with
    # (site/vault/modules/daedalus/service-keys.sops, rendered by its dashboard-keys unit).
    fleet.dashboard.calibre-web.serviceKeys = [
      "CALIBREWEB_USER"
      "CALIBREWEB_PASS"
    ];

    fleet.statePaths = {
      # books/ group, beside the downloader — the two halves of one pipeline.
      "${config.fleet.stateRoot}/books/calibre-web" = { };
      # library/ + ingest/ siblings in the books data root. Ownership is
      # re-enforced NON-recursively, so declaring library/ can't touch its
      # contents; both map to container root (the operator), which CWA
      # and the downloader both run as.
      "${config.fleet.data.books}/library" = { };
      "${config.fleet.data.books}/ingest" = { };
    };

    # The private bridge's pin (webApps.isolated): the subnet it was made
    # with — an existing bridge keeps its address, so this is what the
    # iso guard's rules name.
    fleet.bridgeSubnets.iso-calibre-web = lib.mkDefault (
      config.fleet.allocations.subnet "iso-calibre-web" "10.89.3.0/24"
    );
    fleet.webApps.calibre-web = {
      hostname = lib.mkDefault "calibre.${config.fleet.baseDomain}";
      serviceName = config.fleet.moduleDefinitions.calibre-web.native.routes.calibre-web.run;
      port = config.fleet.moduleDefinitions.calibre-web.native.routes.calibre-web.port;
      # Pocket ID gate + trusted header. Calibre-Web's
      # "Allow Reverse Proxy Authentication" (enabled in its UI, header
      # name = Remote-User) matches the header VALUE to an existing user,
      # so map everyone through the gate to the one library account
      # (single-user library). e-reader clients (OPDS/Kobo) speak HTTP
      # Basic auth and can't follow an OIDC redirect, so bypass those
      # paths — Calibre-Web's own Basic auth guards them, and the strip
      # middleware removes any spoofed Remote-User there. daedalus rides the
      # same /opds bypass through traefik on the public hostname (isolated =
      # it shares no bridge with anything else).
      auth = "oidc";
      inherit (config.fleet.modules.calibre-web) authGroups;
      # Probe /opds, not /login: healthPath is appended to the auth-bypass
      # rule as Path(), which matches POST as well as GET, so aiming it at
      # a credential-accepting route leaves the local password form
      # reachable outside the gate.
      healthPath = config.fleet.moduleDefinitions.calibre-web.native.routes.calibre-web.probe;
      # ...and probe it AUTHENTICATED, for the same reason as every key-gated probe.
      # Unauthenticated, /opds answers 401, which passes `[STATUS] < 500`
      # — so the probe certified traefik rather than Calibre-Web, and would
      # have stayed green over a library that could not be read at all.
      # It also cost a `OPDS Login failed for user ""` warning in
      # Calibre-Web's log every 60 seconds, 1440 a day, from the monitoring
      # that was supposed to be watching it.
      #
      # The value expands from gatus's env.sops at config load, never into
      # the store-rendered YAML. Base64 of `user:pass` rather than the pair,
      # because gatus sends a header, not credentials — same copy-of-a-read-
      # credential arrangement gatus already has for BAZARR_API_KEY.
      healthHeaders.Authorization = "Basic \${CALIBREWEB_OPDS_AUTH}";
      isolated = true;
      authBypassRule = "PathPrefix(`/opds`) || PathPrefix(`/kobo`)";
      authHeaders."Remote-User" = config.fleet.modules.calibre-web.libraryUser;
    };

    # Consent screen and Pocket ID's My Apps page.
    fleet.ssoClients.calibre-web = {
      displayName = "Calibre-Web";
      description = "Ebook library";
    };

    virtualisation.oci-containers.containers.calibre-web = mkRootlessContainer {
      inherit ((appRun "calibre-web" "calibre-web")) image;

      inherit ((appRun "calibre-web" "calibre-web")) environment;

      inherit ((appRun "calibre-web" "calibre-web")) volumes;
    };
  };
}
