# Every catalog module the example host does not switch on, switched on with
# placeholder inputs. Documentation values only; a pin of all zeros evaluates
# and pulls nothing; the `*.sops` files under example-host/site/vault/modules/ are placeholders too
# (sops-nix takes a path at evaluation and reads it only when it builds).
{ config, ... }:
{
  fleet = {
    # Not a catalog module but the control plane's opt-in part: evaluated here
    # beside wg-easy, whose tunnel it joins.
    daedalus.sessionHost.enable = true;
    # The control plane built on the box, through the npm mirror switched on
    # below: the source that adds a build, a pre-switch check and build flags.
    daedalus.source = "local";
    daedalus.privateWeb = true;
    daedalus.rustInputs = [
      "database.postgres.metrics"
      "database.garage.metrics"
      "system.memory.metrics"
      "system.disks.metrics"
      "communications.matrix.metrics"
      "communications.proton.metrics"
      "communications.proton.loki"
      "builds.builder.loki"
      "settings.mail.loki"
      "system.remote.loki"
      "communications.relay.loki"
      "monitoring.alerts.loki"
      "monitoring.metrics.tsdb"
      "monitoring.probes.metrics"
      "monitoring.logs.metrics"
      "monitoring.logs.loki"
      "home.photos.storage"
      "media.calibre.storage"
      "gaming.minecraft.metrics"
      "gaming.activity.loki"
      "media.cleanup.loki"
      "media.wanted.loki"
      "gaming.factorio.metrics"
      "actions.runners.host"
      "media.downloaders.metrics"
      "ai.gateway.metrics"
      "ai.hermes-agent.metrics"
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
      "media.jellyfin.storage"
      "system.host.metrics"
      "system.build.metrics"
      "network.proxy.daily"
      "network.proxy.summary"
      "network.general.history"
      "network.general.current"
      "network.wireguard.metrics"
      "network.wireguard.loki"
      "network.outbound.metrics"
      "network.intercept.metrics"
    ];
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
