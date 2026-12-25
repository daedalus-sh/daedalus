# downloads stack — the shared VPN egress + Cloudflare solver that the
# content stacks (tv, shelfmark) hang their download tenants off of.
#
# Architecture:
#   - gluetun owns the network namespace. Each content stack declares
#     its listeners and readers once. UI entries get a private Traefik
#     route. Source address and TCP port restrict each client.
#   - flaresolverr is the shared Cloudflare-challenge solver in the same
#     netns: prowlarr dials 127.0.0.1:8191, and the shelfmark book
#     downloader reuses it via EXT_BYPASSER_URL (no second headless
#     browser).
#
# On-disk gluetun state stays at <stateRoot>/tv/gluetun
# (historical): the module moved here but moving a live tunnel's state
# dir buys nothing and risks the running VPN.
#
# WireGuard key: sops-encrypted (downloads-wg0), bind-mounted over
# wg0.conf inside the /gluetun mount. ProtonVPN shows the private key
# ONCE at export — a lost key means a fresh export, not recovery. The
# current key EXPIRES 2027-04-03 (reminder emails fire 30/7 days ahead).
# Renewal: re-export from https://account.protonvpn.com/downloads, then
#   sops -e --input-type binary --output-type binary wg0.conf \
#     > site/vault/modules/downloads/wg0.conf.sops
# and update expiry and reminders in site/network.json.

{
  config,
  enginePath,
  lib,
  pkgs,
  mkRootlessContainer,
  ...
}:

let
  inherit (config.fleet) offers;
  inherit (import (enginePath + "/lib/plan/values.nix") { inherit lib; }) asksForAnother;
  planned = config.fleet.plans.${config.networking.hostName}.apps;
  inherit
    (import (enginePath + "/providers/vpn") {
      inherit
        config
        lib
        pkgs
        mkRootlessContainer
        ;
    })
    exit
    tenant
    ;

  # The netns tenants that content stacks contribute. Sort by port so the
  # firewall input list (hence gluetun's ExecStart) is deterministic
  # regardless of module contribution order — a reorder would recreate
  # gluetun and bounce every tenant.
  tenants = config.fleet.services.exitListeners.gluetun or [ ];
  sortedTenants = lib.sort (a: b: a.port < b.port) tenants;
  # Each client has a link and a source address of its own, so granting one
  # service never grants the entire group.
  readers =
    lib.mapAttrs
      (id: ts: {
        bridge = "gluetun-${id}";
        services = lib.listToAttrs (map (t: lib.nameValuePair t.name t.port) ts);
      })
      (
        lib.filterAttrs (_: ts: ts != [ ]) (
          lib.genAttrs
            (lib.filter (
              id:
              config.fleet.modules.${
                (
                  {
                    daedalus-modules = "daedalus";
                  }
                  // config.fleet.modules.downloads.readerModules
                ).${id} or id
              }.enable
            ) (lib.unique (lib.concatMap (t: t.readers) tenants)))
            (id: lib.filter (t: builtins.elem id t.readers) tenants)
        )
      );

  # UI tenants become Pocket-ID-gated webApps (serviceUrl uses the
  # dedicated proxy link). A non-UI service may be namespace-local.
  webUis = map (
    t:
    {
      inherit (t)
        name
        port
        healthPath
        ;
    }
    // lib.optionalAttrs (t.authBypassRule != null) { inherit (t) authBypassRule; }
    // lib.optionalAttrs (t.healthHeaders != null) { inherit (t) healthHeaders; }
    // lib.optionalAttrs (t.authGroups != null) { inherit (t) authGroups; }
  ) (lib.filter (t: t.ui) sortedTenants);
in
{
  options.fleet.modules.downloads.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = "The shared VPN egress (gluetun) and Cloudflare solver the content stacks hang their download tenants off of.";
  };
  options.fleet.modules.downloads.readerModules = lib.mkOption {
    type = lib.types.attrsOf lib.types.str;
    default = { };
    description = "A listener reader whose module id is not its container name: container name → the module whose switch decides whether it gets a link. The control plane's own readers are built in.";
  };
  options.fleet.modules.downloads.priorityReaders = lib.mkOption {
    type = lib.types.listOf lib.types.str;
    default = [ ];
    description = "Readers whose link to the exit goes first in their bridge order: a host keeps the order its running containers have.";
  };
  options.fleet.modules.downloads.authConfig = lib.mkOption {
    type = lib.types.path;
    default = ./assets/config.toml;
    description = "Gluetun's control-server auth policy (read-only routes for the control plane and the exporter).";
  };

  config = lib.mkMerge [
    {
      # The gluetun family's image pins (declared in platform/podman.nix, read
      # by the gluetun library for EVERY instance — this stack's and
      # Both tunnels share the same lock entry even when only one runs.
      # Keep these definitions outside the enable switch.
      #
      # `:latest` is gluetun's master branch, digest-pinned here so it never
      # moves on its own. It is NOT a stale pin waiting to be "fixed" to the
      # `:v3` stable tag: master and the v3.41.x line have diverged. v3.41.3
      # fixed the port-forwarding deadlock VPN_PORT_FORWARDING_UP_COMMAND
      # triggered, but it is ~270 commits behind master, so moving to it would
      # drop master-only fixes (the WireGuard IP-rule leak among them). Revisit
      # the stable line once v3.42.0, a stable cut from master, is released.
      fleet.gluetun.image = config.fleet.images.gluetun;
      fleet.gluetun.exporterImage = config.fleet.images.gluetun-exporter;
    }
    (lib.mkIf config.fleet.modules.downloads.enable (
      lib.mkMerge [
        # The VPN netns kit — sops wg key + expiry reminder, kernel modules,
        # gluetun + exporter containers and scrape — comes from
        # platform/lib/gluetun-lib.nix. Ports + webApps are derived from the
        # merged tenant registry above.
        (exit "gluetun" {
          network = {
            inherit readers;
            proxyPorts = map (ui: ui.port) webUis;
            database = true;
          };
          contributions = {
            fleet.internalBridges = map (r: r.bridge) (lib.attrValues readers);
            fleet.bridgeSubnets = lib.mapAttrs' (
              _: r: lib.nameValuePair r.bridge config.fleet.allocations.subnets.${r.bridge}
            ) readers;
            fleet.networkRuns = lib.mapAttrs (id: r: {
              attachments = lib.mkOrder 1700 [
                "${r.bridge}:ip=${config.fleet.allocations.peer r.bridge "reader"}"
              ];
              priority = lib.mkIf (builtins.elem id config.fleet.modules.downloads.priorityReaders) (
                lib.mkOrder 1700 [ r.bridge ]
              );
            }) readers;
            # An app whose own file does not name the ones it calls was told by a
            # person, as a port of the host: that saved address keeps working.
            virtualisation.oci-containers.containers =
              lib.mapAttrs
                (id: r: {
                  extraOptions = [
                    "--add-host=host.containers.internal:${config.fleet.allocations.peer r.bridge "exit"}"
                  ];
                })
                (
                  lib.filterAttrs (
                    id: _:
                    let
                      m = config.fleet.moduleDefinitions.${id} or { };
                    in
                    lib.any (
                      n: n ? role && offers ? ${n.role} && lib.any (t: t.name == offers.${n.role}.run or null) tenants
                    ) (lib.attrValues (m.needs or { }))
                    && !asksForAnother (planned.${id} or { runs = { }; })
                  ) readers
                );
          };
          profile = {
            secretName = "downloads-wg0";
            inherit (config.fleet.modules.downloads) authConfig;
            stateRoot = "${config.fleet.stateRoot}/tv";
            reminderPrefix = "downloads";
            subject = "Downloads VPN (gluetun)";
            inherit webUis;
            # The renewal runbook is this file's header, in the engine.
            runbookPath = "nix/modules/downloads/downloads.nix";

            # All ingress uses private, named dependencies or the UI link.

            environment = {
              # gluetun's DNS-over-TLS blocklist (BLOCK_MALICIOUS) flags shadow-
              # library domains (Anna's Archive) as "malicious" and NXDOMAINs
              # them, breaking shelfmark's release search. AA rotates domains
              # constantly (.org/.se went dark, .li got parked, .gs is live),
              # so an unblock allow-list is unmaintainable — turn the blocklist
              # off for this download-only netns instead. The VPN egress is the
              # protection here, not a DNS filter.
              BLOCK_MALICIOUS = "off";
            }
            // lib.optionalAttrs config.fleet.modules.tv.enable {
              VPN_PORT_FORWARDING = "on";
              VPN_PORT_FORWARDING_PROVIDER = "protonvpn";
              # When ProtonVPN hands out a new forwarded port, push it to
              # qBittorrent so qBT listens there. Requires "Bypass auth for
              # localhost clients" in qBT, which stacks/tv/qbittorrent-auth.nix
              # keeps on: this wget cannot log in. {{PORTS}} is gluetun's template.
              VPN_PORT_FORWARDING_UP_COMMAND = "/bin/sh -c 'wget -O- --retry-connrefused --post-data \"json={\\\"listen_port\\\":{{PORTS}}}\" http://127.0.0.1:8090/api/v2/app/setPreferences 2>&1'";
            };
          };
        })
        {
          # Shared Cloudflare-challenge solver in gluetun's netns. prowlarr
          # dials 127.0.0.1:8191; shelfmark reuses it (EXT_BYPASSER_URL).
          # Internal only — not in the ports registry.
          assertions = [
            {
              assertion = lib.length tenants == lib.length (lib.unique (map (t: t.name) tenants));
              message = "Each media tenant must declare its listener once.";
            }
          ];
          fleet.exitTenants =
            lib.listToAttrs (
              map (
                t:
                lib.nameValuePair t.name {
                  exit = "gluetun";
                  tcpListeners = [ t.port ];
                }
              ) tenants
            )
            // {
              flaresolverr = {
                exit = "gluetun";
                tcpListeners = [ 8191 ];
              };
            };
          virtualisation.oci-containers.containers.flaresolverr = tenant "flaresolverr" {
            image = config.fleet.images.flaresolverr;

            environment = {
              LOG_LEVEL = "info";
              LOG_HTML = "false";
              CAPTCHA_SOLVER = "none";
            };
          };

          # netns tenant → no bridge (still earns the Type=oneshot override).
          fleet.networkRuns.flaresolverr.attachments = [ ];

          fleet.daedalus.metricInputs = {
            "media.downloaders.metrics" = "DOWNLOADS_METRICS";
            # The tunnel's country and forwarded port, from its exit's control
            # server through the services reader (daily/inputs/exits.rs).
            "media.downloaders.vpn" = "DOWNLOADS_VPN";
            "media.wanted.loki" = "MEDIA_WANTED";
          };

          # Loki stack label for the shared plumbing.
          fleet.logStacks.downloads = [
            "gluetun"
            "gluetun-exporter"
            "flaresolverr"
          ];
        }
      ]
    ))
  ];
}
