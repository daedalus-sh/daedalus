# Every catalog module the example host does not switch on, switched on with
# placeholder inputs. Documentation values only; a pin of all zeros evaluates
# and pulls nothing; the `*.sops` files under example-host/site/vault/modules/ are placeholders too
# (sops-nix takes a path at evaluation and reads it only when it builds).
{ config, lib, ... }:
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
    modules = {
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
      intel-gpu-exporter.enable = true;
      metube = {
        enable = true;
        downloadsDir = "${config.fleet.stateRoot}/metube/downloads";
      };
      myspeed.enable = true;
      verdaccio.enable = true;
      wg-easy = {
        enable = true;
      };
    };
    images = {
      factorio = "docker.io/ofsm/ofsm:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      garage = "docker.io/dxflrs/garage:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      garage-ui = "docker.io/noooste/garage-ui:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      grocy = "docker.io/linuxserver/grocy:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      intel-gpu-exporter = "ghcr.io/clambin/intel-gpu-exporter:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      metube = "ghcr.io/alexta69/metube:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      myspeed = "docker.io/germannewsmaker/myspeed:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      verdaccio-openid = "docker.io/verdaccio/verdaccio:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      verdaccio-openid-builder = "docker.io/library/node:0-alpine@sha256:0000000000000000000000000000000000000000000000000000000000000000";
      wg-easy = "ghcr.io/wg-easy/wg-easy:0.0.0@sha256:0000000000000000000000000000000000000000000000000000000000000000";
    };
  };
}
