# Every catalog module the example host does not switch on, switched on with
# placeholder inputs. Documentation values only; a pin of all zeros evaluates
# and pulls nothing; the `*.sops` files under example-host/site/vault/modules/ are placeholders too
# (sops-nix takes a path at evaluation and reads it only when it builds).
{
  config,
  lib,
  pkgs,
  ...
}:
let
  inherit (config.fleet) allocations;
  # The shared exit's private links, one per consumer role, wired as a host
  # wires them: the exit module declares its side, the host the readers.
  readers = {
    proxy = "traefik";
    control = "app-daedalus";
    metrics = "prometheus";
  };
  links = map (role: "gluetun-${role}") (lib.attrNames readers ++ [ "pg" ]);
in
{
  fleet = {
    # Not a catalog module but the control plane's opt-in part: evaluated here
    # beside wg-easy, whose tunnel it joins.
    daedalus.sessionHost.enable = true;
    # The control plane built on the box, through the npm mirror switched on
    # below: the source that adds a build, a pre-switch check and build flags.
    daedalus.source = "local";
    daedalus.privateWeb = true;
    # The deploy reader: its sealed container, grants and Vercel render.
    daedalus.deployReader.enable = true;
    # The controller's own browser sign-in beside Pocket ID (access.nix).
    daedalus.browserSignIn = "alongside";
    # The MCP token handoff, armed: the controller checks /mcp tokens against
    # its store (mcp-tokens.nix).
    daedalus.mcpTokens = {
      epoch = "all-modules-1";
    };
    # A module's declared calls (D19): a keyed service read beside the
    # table's own read of it (one pair bridge), and a keyless one.
    daedalus.calls = {
      grocy = {
        services.grocy = {
          pin = "10.89.246.0/24";
          keys = [ "GROCY_API_KEY" ];
          auth = {
            kind = "header";
            name = "grocy-api-key";
          };
        };
        calls = {
          info = {
            service = "grocy";
            path = "/api/system/info";
            fields = [ "/grocy_version/Version" ];
          };
          volatile = {
            service = "grocy";
            path = "/api/stock/volatile?due_soon_days={days}";
            inputs.days.kind = "int";
            fields = [
              "/due_products/*/amount"
              "/expired_products/*/amount"
            ];
          };
        };
      };
      metube = {
        services.metube = { };
        calls.history = {
          service = "metube";
          path = "/history";
          fields = [ "/done/*/status" ];
        };
      };
    };
    # Every input the engine itself provides, given to Rust as site/dispatch.json
    # would; a host stack names its own.
    daedalus.dispatch =
      lib.genAttrs [
        "database.postgres.metrics"
        "database.garage.metrics"
        "system.memory.metrics"
        "system.disks.metrics"
        "builds.builder.loki"
        "settings.mail.loki"
        "system.remote.loki"
        "communications.relay.loki"
        "monitoring.alerts.loki"
        "monitoring.metrics.tsdb"
        "monitoring.probes.metrics"
        "monitoring.logs.metrics"
        "monitoring.logs.loki"
        "gaming.activity.loki"
        "gaming.factorio.metrics"
        "actions.runners.host"
        "registry.images.metrics"
        "registry.packages.metrics"
        "app.overview.metrics"
        "app.overview.loki"
        "app.deployments.loki"
        "viewer.loki"
        "diagnostics.search.loki"
        "diagnostics.errors.loki"
        "app.access.loki"
        "app.database.metrics"
        "app.vpn.metrics"
        "app.status.metrics"
        "machine.cpu.history"
        "shell.status.metrics"
        "system.host.metrics"
        "system.build.metrics"
        "network.proxy.daily"
        "network.proxy.summary"
        "network.general.history"
        "network.general.current"
        "network.wireguard.metrics"
        "network.wireguard.loki"
        "network.outbound.metrics"
        "database.garage.version"
        "database.garage.console"
        "database.postgres.version"
        "network.outbound.gluetun.loki"
        "ai.gateway.searxng.loki"
      ] (_: "rust")
      # Compared inputs and the two status-file reports, beside the app.
      // {
        "monitoring.metrics.targets" = "both";
        "database.postgres.mcp" = "both";
        "network.proxy.routes" = "both";
        "network.outbound.exits" = "both";
        "network.intercept.state" = "both";
        "communications.relay.grafana" = "both";
        "health.pantry.grocy" = "both";
        "home.tools.stirling" = "both";
        "media.downloaders.metube" = "both";
        "communications.matrix.feeds" = "both";
        "communications.proton.feeds" = "both";
        "network.wireguard.feeds" = "both";
        "network.outbound.feeds" = "both";
        "network.intercept.feeds" = "both";
        "network.dns.feeds" = "both";
        "media.ryot.feeds" = "both";
        "media.indexer.feeds" = "both";
        "media.cleanup.feeds" = "both";
        "media.wanted.feeds" = "both";
        "media.downloaders.feeds" = "both";
        "home.finance.feeds" = "both";
        "home.signin.feeds" = "both";
        "health.nutrition.feeds" = "both";
        "health.training.feeds" = "both";
        "health.pantry.feeds" = "both";
        "ai.gateway.feeds" = "both";
        "ai.hermes-agent.feeds" = "both";
        "system.claude.feeds" = "both";
        "system.shotter.feeds" = "both";
        "system.t3code.feeds" = "both";
        "ai.providers.feeds" = "both";
        "api.claude.feeds" = "both";
        "gaming.minecraft.profiles" = "both";
        "media.wanted.bazarr" = "both";
        "media.downloaders.nzbget" = "both";
        "media.downloaders.shelfmark" = "both";
        "media.downloaders.qbittorrent" = "both";
        "media.wanted.seerr" = "both";
        "ai.consumers.n8n" = "both";
        "home.house.assistant" = "both";
        "health.record.rag" = "both";
        "home.photos.immich" = "both";
        "home.files.nextcloud" = "both";
        "media.jellyfin.server" = "both";
        "media.calibre.stats" = "both";
        "ai.consumers.open-webui" = "both";
        "ai.gateway.ledger" = "both";
        "ai.gateway.routes" = "both";
        "ai.providers.routing" = "both";
        "ai.hermes-agent.gateway" = "both";
        "network.dns.records" = "both";
        "network.dns.zone" = "both";
        "network.dns.dnssec" = "both";
        "network.general.wan" = "both";
        "network.wireguard.tunnel" = "both";
        "network.wireguard.ingress" = "both";
        "network.proxy.traefik" = "both";
        "network.general.routers" = "both";
        "network.dns.upstreams" = "both";
        "network.dns.summary" = "both";
        "network.dns.ftl" = "both";
        "network.dns.cache" = "both";
        "network.dns.types" = "both";
        "network.dns.history" = "both";
        "network.dns.store" = "both";
        "network.dns.blocking" = "both";
        "network.general.domains" = "both";
        "network.general.clients" = "both";
        "network.general.router" = "both";
        "network.dhcp.counters" = "both";
        "network.dhcp.devices" = "both";
        "network.wireguard.resolved" = "both";
        "network.dns.served" = "both";
        "monitoring.jobs.version" = "both";
        "monitoring.alerts.mcp" = "both";
        "monitoring.jobs.checks" = "both";
        "monitoring.alerts.grafana" = "both";
        "monitoring.probes.version" = "both";
        "monitoring.logs.alloy" = "both";
        "monitoring.logs.build.loki" = "both";
        "monitoring.metrics.version" = "both";
        "communications.bridge_report" = "both";
        "communications.matrix_report" = "both";
      };
    # A ledger, as site/network.json would be: the VPN exit, its readers
    # and the listeners that exist only in one.
    networkLedger = ./network.json;
    bridgeSubnets = lib.genAttrs links (bridge: allocations.subnets.${bridge});
    internalBridges = links;
    networkRuns =
      lib.recursiveUpdate
        (lib.mapAttrs' (
          role: run:
          lib.nameValuePair run {
            attachments = [ "gluetun-${role}:ip=${allocations.peer "gluetun-${role}" "reader"}" ];
          }
        ) readers)
        {
          pg.attachments = [ "gluetun-pg:ip=${allocations.peer "gluetun-pg" "pg"}" ];
          app-daedalus.priority = [ "gluetun-control" ];
        };
    # Bulk-data roots the media and photo modules read.
    data = {
      books = "/srv/books";
      minecraft = "/srv/minecraft";
      photos = "/srv/photos";
      tv = "/srv/tv";
    };
    # One deployable app, so the per-app units (a deploy screenshot, a
    # post-deploy check) evaluate.
    apps.leaf.deploy.enable = true;
    modules = {
      calibre-web.enable = true;
      cleanuparr.enable = true;
      downloads.enable = true;
      factorio = {
        enable = true;
        version = "0.0.0";
      };
      # The object store: no tenant here, so the store alone evaluates.
      garage = {
        enable = true;
        console.enable = true;
      };
      grocy.enable = true;
      home-assistant = {
        enable = true;
        components = lib.genAttrs [ "auth_oidc" "local_openai" "ember_mug" ] (_: {
          rev = "0.0.0";
          hash = lib.fakeHash;
        });
      };
      immich.enable = true;
      intel-gpu-exporter.enable = true;
      intercept.enable = true;
      janitorr.enable = true;
      metube = {
        enable = true;
        downloadsDir = "${config.fleet.stateRoot}/metube/downloads";
      };
      minecraft.enable = true;
      myspeed.enable = true;
      nextcloud.enable = true;
      recyclarr.enable = true;
      ryot = {
        enable = true;
        hardcoverTokenFile = "/run/secrets/hardcover-env";
      };
      seerr.enable = true;
      shelfmark.enable = true;
      shotter = {
        enable = true;
        checks = ./shot-checks;
      };
      tv.enable = true;
      verdaccio.enable = true;
      # The gateway and what fronts it (B2, 6.6.3). The edge is a host's own
      # container; here a name traefik would dial, nothing more.
      litellm = {
        enable = true;
        configFile = ./litellm/config.yaml;
        proxyAdminId = "admin";
        edge = {
          service = "mcp-auth";
          url = "http://mcp-auth:8080";
        };
      };
      open-webui.enable = true;
      n8n = {
        enable = true;
        oidcHook = {
          rev = "0000000000000000000000000000000000000000";
          hash = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        };
      };
      getbased = {
        enable = true;
        exposeRemotely = true;
        release = {
          app = {
            version = "v0.0.0";
            rev = "0000000000000000000000000000000000000000";
            hash = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
          };
          agents = {
            rev = "0000000000000000000000000000000000000000";
            hash = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
            rag = "0.0.0";
            dashboard = "0.0.0";
            mcp = "0.0.0";
          };
          relay = {
            version = "0.0.0";
            rev = "0000000000000000000000000000000000000000";
            hash = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
          };
        };
      };
      matrix = {
        enable = true;
        whatsapp = {
          version = "26.11";
          rev = "v0.2611.0";
          hash = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
          vendorHash = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        };
        linkedin = {
          version = "0.0.0";
          hash = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
          vendorHash = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        };
        # Placeholders with a main program: never built here.
        statusPackage = pkgs.hello;
        reader.package = pkgs.hello;
      };
      # t3code's route is published (module.json `reach: tunnel`), so its sign-in
      # redirect has to be reachable off the LAN too.
      pocket-id.exposeRemotely = true;
      t3code = {
        enable = true;
        release = {
          t3Version = "0.0.0";
          t3Rev = "0000000000000000000000000000000000000000";
          t3SrcHash = "0000000000000000000000000000000000000000000000000000";
          t3PnpmHash = "0000000000000000000000000000000000000000000000000000";
          t3CargoHash = "0000000000000000000000000000000000000000000000000000";
          chromeVersion = "0.0.0.0";
          chromeHash = "0000000000000000000000000000000000000000000000000000";
        };
      };
      hermes-agent = {
        enable = true;
        soul = ./hermes-agent/SOUL.md;
      };
      proton-bridge = {
        enable = true;
        release = {
          # Above any stock version, so the override warning stays quiet.
          version = "999.0.0";
          hash = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
          vendorHash = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        };
      };
      wg-easy = {
        enable = true;
      };
    };
    # The Updates rows a host keeps beside the release values it pins
    # (matrix's bridges, status program and readers; proton-bridge).
    manualPins = {
      mautrix-whatsapp = {
        version = "0.2611.0";
        upstream = "mautrix/whatsapp";
        containers = [ "matrix-whatsapp" ];
      };
      mautrix-linkedin = {
        version = "0.0.0";
        upstream = "mautrix/linkedin";
        containers = [ "matrix-linkedin" ];
      };
      matrix-status = {
        version = "0";
        upstream = "example/matrix-status";
        containers = [ "matrix-status" ];
      };
      matrix-bridge-mcp = {
        version = "0000000";
        upstream = "daedalus-sh/matrix-bridge-mcp";
        branch = "main";
        containers = [
          "matrix-mcp"
          "matrix-mcp-linkedin"
        ];
      };
      proton-bridge = {
        version = "999.0.0";
        upstream = "ProtonMail/proton-bridge";
        containers = [ "proton-bridge" ];
      };
    };
    images = {
      calibre-web = "docker.io/crocodilestick/calibre-web-automated:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      factorio = "docker.io/ofsm/ofsm:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      garage = "docker.io/dxflrs/garage:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      garage-ui = "docker.io/noooste/garage-ui:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      home-assistant-llm = "ghcr.io/home-assistant/home-assistant:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      immich = "ghcr.io/immich-app/immich-server:v0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      immich-machine-learning = "ghcr.io/immich-app/immich-machine-learning:v0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      immich-postgres = "ghcr.io/immich-app/postgres:0-vectorchord0.0.0-pgvector0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      immich-redis = "docker.io/valkey/valkey:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      intercept = "docker.io/mitmproxy/mitmproxy:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      nextcloud-ffmpeg = "docker.io/library/nextcloud:0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      nextcloud-redis = "docker.io/library/redis:0.0.0-alpine@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      ryot = "ghcr.io/ignisda/ryot:v0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      shotter = "mcr.microsoft.com/playwright:v0.0.0-noble@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      bazarr = "docker.io/linuxserver/bazarr:v1.6.3-ls377@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      cleanuparr = "ghcr.io/cleanuparr/cleanuparr:2.11.3@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      flaresolverr = "docker.io/flaresolverr/flaresolverr:v3.5.2@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      gluetun = "docker.io/qmcgaw/gluetun:latest@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      gluetun-exporter = "ghcr.io/thecfu/gluetun-exporter:latest@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      janitorr = "ghcr.io/schaka/janitorr:jvm-v2.2.2@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      jellyfin = "docker.io/linuxserver/jellyfin:12.4ubu2604-ls64@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      minecraft = "docker.io/itzg/minecraft-server:2026.12.0-java25@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      minecraft-monitor = "docker.io/itzg/mc-monitor:1.22.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      nzbget = "docker.io/linuxserver/nzbget:v26.3-ls276@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      prowlarr = "docker.io/linuxserver/prowlarr:3.1.0.5799-ls173@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      qbittorrent = "docker.io/linuxserver/qbittorrent:5.3.1_v2.1.3-ls494@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      radarr = "docker.io/linuxserver/radarr:7.0.3.10918-ls331@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      recyclarr = "ghcr.io/recyclarr/recyclarr:9.1.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      seerr = "ghcr.io/seerr-team/seerr:v3.5.2@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      shelfmark = "ghcr.io/calibrain/shelfmark:v1.8.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      sonarr = "docker.io/linuxserver/sonarr:4.0.20.3014-ls329@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      subgen = "docker.io/mccloud/subgen:2026.12.14-cpu@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      grocy = "docker.io/linuxserver/grocy:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      intel-gpu-exporter = "ghcr.io/clambin/intel-gpu-exporter:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      metube = "ghcr.io/alexta69/metube:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      myspeed = "docker.io/germannewsmaker/myspeed:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      verdaccio-openid = "docker.io/verdaccio/verdaccio:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      verdaccio-openid-builder = "docker.io/library/node:0-alpine@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      litellm = "ghcr.io/berriai/litellm:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      searxng = "docker.io/searxng/searxng:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      open-webui = "ghcr.io/open-webui/open-webui:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      n8n = "docker.io/n8nio/n8n:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      getbased = "docker.io/library/node:0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      getbased-kb = "docker.io/library/python:0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      matrix-synapse = "ghcr.io/element-hq/synapse:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      hermes-agent = "docker.io/nousresearch/hermes-agent:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      wg-easy = "ghcr.io/wg-easy/wg-easy:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
    };
  };
}
