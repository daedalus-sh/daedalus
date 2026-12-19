# tv stack — media acquisition + library (TV/movies content).
#
# The shared VPN egress + Cloudflare solver live in stacks/downloads:
# gluetun owns the netns and serves private listeners. This stack
# only declares TV *content* — the downloaders (qbittorrent, nzbget), the
# indexer (prowlarr), the *arrs (radarr, sonarr, bazarr) and subgen — as
# netns tenants (`--net=container:gluetun`, so their egress rides the VPN)
# and contributes their ports/UIs to `fleet.services.exitListeners.gluetun`, which
# the downloads stack turns into private grants and Pocket-ID webApps.
#
# Jellyfin is OUTSIDE the VPN (joins traefik-net) so LAN streaming doesn't
# loop through ProtonVPN exit nodes.

{
  config,
  appRun,
  enginePath,
  lib,
  pkgs,
  mkRootlessContainer,
  ...
}:

let
  inherit
    (import (enginePath + "/providers/vpn") {
      inherit
        config
        lib
        pkgs
        mkRootlessContainer
        ;
    })
    tenant
    ;

  # Servarr reads config.xml by default. Set both values together so
  # existing installations follow the declared endpoint on restart.
  arrPostgres =
    name:
    let
      db = config.fleet.appDatabases.${name};
      prefix = lib.toUpper name;
    in
    {
      "${prefix}__POSTGRES__HOST" = db.dbHost;
      "${prefix}__POSTGRES__PORT" = toString db.dbPort;
    };

  # Shared auth-bypass rule for the *arrs (Servarr apps expose the same
  # API surface): API-key callers, /api, RSS /feed, and /ping skip the
  # Pocket ID gate.
  arrApiBypass = "HeaderRegexp(`X-Api-Key`, `.+`) || PathPrefix(`/api`) || PathPrefix(`/feed`) || PathPrefix(`/ping`)";

  # tv's netns tenants (bodies below) — each gets the `[ ]` bridge
  # membership (Type=oneshot override) and a Loki stack label.
  tvNetnsTenants = [
    "qbittorrent"
    "nzbget"
    "prowlarr"
    "radarr"
    "sonarr"
    "bazarr"
    "subgen"
  ];
  # Readers a host adds to one listener (tv.listenerReaders).
  readers = name: config.fleet.modules.tv.listenerReaders.${name} or [ ];
in
{
  options.fleet.modules.tv.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = "The media fleet: the *arrs, the download clients and Jellyfin.";
  };
  options.fleet.modules.tv.listenerReaders = lib.mkOption {
    type = lib.types.attrsOf (lib.types.listOf lib.types.str);
    default = { };
    example = {
      radarr = [ "my-exporter" ];
    };
    description = "More readers of a listener on the shared exit, by listener name: containers the host runs that dial it (an exporter, a connector). Each gets its own private link.";
  };

  config = lib.mkIf config.fleet.modules.tv.enable {
    fleet.daedalus.metricInputs."media.jellyfin.storage" = "TV_STORAGE";
    # The read-only credentials the control plane reads this stack with
    # (site/vault/modules/daedalus/service-keys.sops, rendered by its dashboard-keys unit).
    fleet.daedalus.indexerComparison = config.fleet.modules.downloads.enable;
    fleet.dashboard.tv.serviceKeys = [
      "JELLYFIN_API_KEY"
      "SONARR_API_KEY"
      "RADARR_API_KEY"
      "BAZARR_API_KEY"
      "PROWLARR_API_KEY"
      "QBT_USER"
      "QBT_PASS"
    ];

    # Publish tv's tenants on the shared gluetun (stacks/downloads owns the
    # netns + assembles the sorted port union). Every app's own
    # login is disabled (arrs: AuthenticationMethod=External; nzbget: no
    # password; bazarr: auth type null) except qBittorrent's, which keeps its
    # own (qbittorrent-auth.nix); otherwise the Pocket ID gate is the sole
    # browser auth. The bypass rule lets machine callers (API keys, RPC
    # paths) through since they can't do an OIDC redirect.
    fleet.services.exitListeners.gluetun = [
      {
        name = "qbittorrent";
        port = config.fleet.allocations.tcp "qbittorrent";
        readers = [
          "app-daedalus"
          "cleanuparr"
          "daedalus-modules"
        ]
        ++ readers "qbittorrent";
        authBypassRule = "PathPrefix(`/api`)";
        healthPath = config.fleet.moduleDefinitions.tv.native.listeners.qbittorrent.probe;
      }
      {
        name = "nzbget";
        port = config.fleet.allocations.tcp "nzbget";
        readers = [
          "app-daedalus"
          "daedalus-modules"
        ]
        ++ readers "nzbget";
        authBypassRule = "PathPrefix(`/jsonrpc`)";
        healthPath = config.fleet.moduleDefinitions.tv.native.listeners.nzbget.probe;
      }
      {
        name = "prowlarr";
        port = config.fleet.allocations.tcp "prowlarr";
        readers = [
          "daedalus-indexer"
          "app-daedalus"
          "daedalus-modules"
        ]
        ++ readers "prowlarr";
        authBypassRule = arrApiBypass;
        healthPath = config.fleet.moduleDefinitions.tv.native.listeners.prowlarr.probe;
      }
      {
        name = "radarr";
        port = config.fleet.allocations.tcp "radarr";
        readers = [
          "app-daedalus"
          "daedalus-modules"
          "janitorr"
          "seerr"
          "cleanuparr"
          "recyclarr"
        ]
        ++ readers "radarr";
        authBypassRule = arrApiBypass;
        healthPath = config.fleet.moduleDefinitions.tv.native.listeners.radarr.probe;
      }
      {
        name = "sonarr";
        port = config.fleet.allocations.tcp "sonarr";
        readers = [
          "app-daedalus"
          "daedalus-modules"
          "janitorr"
          "seerr"
          "cleanuparr"
          "recyclarr"
        ]
        ++ readers "sonarr";
        authBypassRule = arrApiBypass;
        healthPath = config.fleet.moduleDefinitions.tv.native.listeners.sonarr.probe;
      }
      {
        name = "bazarr";
        port = config.fleet.allocations.tcp "bazarr";
        readers = [
          "app-daedalus"
          "janitorr"
          "daedalus-modules"
        ]
        ++ readers "bazarr";
        authBypassRule = arrApiBypass;
        healthPath = config.fleet.moduleDefinitions.tv.native.listeners.bazarr.probe;
        # Authenticated probe: without the key bazarr answers 401, which
        # still passes [STATUS] < 500 — certifying traefik, not bazarr.
        # The value expands from gatus's env.sops at config load.
        healthHeaders."X-API-KEY" = "\${BAZARR_API_KEY}";
      }
      {
        # subgen — dual API on :9000: /asr (Bazarr dials 127.0.0.1:9000
        # in-netns) and /v1/audio/... (OpenAI shape — a gateway reaches it at
        # gluetun:9000, as a host-added reader). No browser UI.
        name = "subgen";
        port = config.fleet.allocations.tcp "subgen";
        readers = [
          "app-daedalus"
          "daedalus-modules"
        ]
        ++ readers "subgen";
        ui = false;
      }
    ];

    # Consent screen and Pocket ID's My Apps page, per gated UI.
    fleet.ssoClients = {
      qbittorrent = {
        displayName = "qBittorrent";
        description = "BitTorrent (via gluetun/ProtonVPN)";
      };
      nzbget = {
        displayName = "NZBGet";
        description = "Usenet downloader (via gluetun)";
      };
      prowlarr.description = "Indexer aggregator";
      radarr.description = "Movies";
      sonarr.description = "TV shows";
      bazarr.description = "Subtitles";
    };

    # *arr databases on the shared app-db cluster: one role per app, main +
    # log database each (the *arrs keep logs in a separate db).
    #
    # The VPN owner supplies the private pg name to all its tenants.
    fleet.appDatabases = {
      sonarr = {
        extraDatabases = [ "sonarr_log" ];
        consumers = [ "sonarr" ];
      };
      radarr = {
        extraDatabases = [ "radarr_log" ];
        consumers = [ "radarr" ];
      };
      prowlarr = {
        extraDatabases = [ "prowlarr_log" ];
        consumers = [ "prowlarr" ];
      };
      bazarr = {
        consumers = [ "bazarr" ];
      };
    };

    # Netns tenants have no bridge (`[ ]`, which still earns the Type=oneshot
    # systemd override). Jellyfin is bridge-routed (outside the VPN).
    fleet.networkRuns =
      lib.genAttrs tvNetnsTenants (_: {
        attachments = [ ];
      })
      // {
        jellyfin.attachments = [ "traefik" ];
      };

    # Loki stack label (stacks/logging logStacks): group the tv content
    # tenants + jellyfin. gluetun/flaresolverr live under logStacks.downloads.
    fleet.logStacks.tv = [ "jellyfin" ] ++ tvNetnsTenants;

    # Jellyfin is bridge-routed — outside the VPN.
    fleet.webApps.jellyfin = {
      sitePolicy = {
        ownLogin = true;
        boxLogin = false;
        allowPublic = false;
      };
      serviceName = "jellyfin";
      port = 8096;
    };

    fleet.statePaths = {
      "${config.fleet.stateRoot}/tv/bazarr" = { };
      "${config.fleet.stateRoot}/tv/jellyfin" = { };
      "${config.fleet.stateRoot}/tv/nzbget" = { };
      # nzbget's LogFile points at /config/logs and never creates the dir;
      # missing dir = hundreds of stderr complaints per day.
      "${config.fleet.stateRoot}/tv/nzbget/logs" = { };
      "${config.fleet.stateRoot}/tv/prowlarr" = { };
      "${config.fleet.stateRoot}/tv/qbittorrent" = { };
      "${config.fleet.stateRoot}/tv/radarr" = { };
      "${config.fleet.stateRoot}/tv/sonarr" = { };
      "${config.fleet.stateRoot}/tv/subgen" = { };
      # Content dirs on the bulk pool that containers bind directly — declared
      # so a fresh restore pre-creates them with the operator's ownership.
      "${config.fleet.data.tv}/media" = { };
      "${config.fleet.data.tv}/torrents" = { };
      "${config.fleet.data.tv}/usenet" = { };
    };

    virtualisation.oci-containers.containers.qbittorrent = tenant "qbittorrent" {
      inherit ((appRun "tv" "qbittorrent")) image;

      # No /downloads bind: everything lives under /data/torrents (the
      # atomic-move/hardlink layout radarr+sonarr import from). If
      # "keep incomplete in temp path" is ever enabled in the UI, the
      # temp path must also live under /data/torrents — a second bind
      # would force cross-mount copy+delete instead of rename().
      # Books, and deliberately a SEPARATE mount on a separate dataset. The
      # note above is about keeping the *arrs' hardlink space on one
      # filesystem; a book never takes that path — shelfmark copies it out to
      # the CWA ingest folder — so there is nothing to hardlink and every
      # reason to keep it off the media pool. Shelfmark declares the state
      # path and mounts the same directory read-only at the same container
      # path (stacks/shelfmark).
      inherit ((appRun "tv" "qbittorrent")) volumes;

      environment.WEBUI_PORT = "8090";
    };

    virtualisation.oci-containers.containers.nzbget = tenant "nzbget" {
      inherit ((appRun "tv" "nzbget")) image;

      inherit ((appRun "tv" "nzbget")) volumes;
    };

    virtualisation.oci-containers.containers.prowlarr = tenant "prowlarr" {
      inherit ((appRun "tv" "prowlarr")) image;
      environment = arrPostgres "prowlarr";

      inherit ((appRun "tv" "prowlarr")) volumes;
    };

    # The whole tv root (not its media/ child) because radarr's "import from download
    # client" hardlinks across /downloads, /torrents, /media — all need
    # to be on the same filesystem under one bind mount.
    virtualisation.oci-containers.containers.radarr = tenant "radarr" {
      inherit ((appRun "tv" "radarr")) image;
      environment = arrPostgres "radarr";

      inherit ((appRun "tv" "radarr")) volumes;
    };

    virtualisation.oci-containers.containers.sonarr = tenant "sonarr" {
      inherit ((appRun "tv" "sonarr")) image;
      environment = arrPostgres "sonarr";

      inherit ((appRun "tv" "sonarr")) volumes;
    };

    # bazarr only reads what the *arrs produce, so a narrower bind.
    virtualisation.oci-containers.containers.bazarr = tenant "bazarr" {
      inherit ((appRun "tv" "bazarr")) image;

      inherit ((appRun "tv" "bazarr")) volumes;

      # Database on the shared app-db cluster. bazarr reads POSTGRES_* natively
      # but wants its own spellings (_USERNAME/_DATABASE, not the _USER/_DB the
      # bootstrap file emits), so those two are named here; the password rides
      # the bootstrap env file. Use the same host and port as the registry.
      environment = (appRun "tv" "bazarr").environment // {
        POSTGRES_HOST = config.fleet.appDatabases.bazarr.dbHost;
        POSTGRES_PORT = toString config.fleet.appDatabases.bazarr.dbPort;
        POSTGRES_USERNAME = "bazarr";
      };
      environmentFiles = [ config.fleet.appDatabases.bazarr.envFile ];
    };

    # subgen — speech-to-text subtitle generation (Bazarr's whisperai
    # provider) + OpenAI-compatible STT for the platform. Dual API on
    # :9000: /asr (whisper-asr-webservice shape — Bazarr dials
    # 127.0.0.1:9000 inside the shared netns) and /v1/audio/
    # transcriptions|translations (OpenAI shape via the LiteLLM link).
    #
    # Plex/Jellyfin-webhook + folder-monitor features stay OFF — Bazarr
    # owns the subtitle pipeline (whisper is fallback-only). faster-
    # whisper "small" on CPU; first start downloads into the cache bind.
    virtualisation.oci-containers.containers.subgen = tenant "subgen" {
      inherit ((appRun "tv" "subgen")) image;

      inherit ((appRun "tv" "subgen")) volumes;

      environment = (appRun "tv" "subgen").environment // {
        # 2 workers: Bazarr's multi-minute episode jobs must not starve
        # short gateway calls (the gateway's health probe times out at 60s)
        # keep the model resident (~1GB RAM) — default purges it 30s after
        # idle, making every next call pay a ~25s CPU reload
      };
    };

    # Jellyfin runs outside gluetun: LAN streaming must not ride the VPN
    # exit (slow, paid bandwidth). renderD128 = Intel Alder Lake iGPU
    # render node; mode 0666 on host so no `--group-add=render` needed
    # for rootless. i915 is force-loaded in host/hardware/gpu.nix.
    #
    # If LAN client auto-discovery is ever needed back, SSDP 1900 + 7359
    # have to land on host networking — multicast doesn't cross bridges.
    virtualisation.oci-containers.containers.jellyfin = mkRootlessContainer {
      inherit ((appRun "tv" "jellyfin")) image;

      inherit ((appRun "tv" "jellyfin")) volumes;

      inherit ((appRun "tv" "jellyfin")) environment;

      extraOptions = [
        "--device=/dev/dri/renderD128"
      ];
    };
  };
}
