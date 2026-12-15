# gluetun-lib — shared plumbing for the box's gluetun (VPN netns owner)
# instances, as a PLAIN LIBRARY (`*-lib.nix` files are never listed in a
# module import list; consumers import this by path).
#
# Why not a module exporting _module.args: the consumers build their
# whole `config` with `lib.mkMerge [ (mkGluetunInstance {...}) {...} ]`,
# and forcing a custom module arg inside a top-level mkMerge recurses
# through the `_module.args` option evaluation. A by-path import has no
# such round-trip.
#
# Each instance is a deliberately separate tunnel with its own key (the
# reference host runs two, from its own stacks): one WireGuard key cannot
# run two live sessions, and their traffic must not mix.
#
# The host allocates control and exporter ports by stable instance ID.
#
# Usage (in a stack module):
#   inherit (import (enginePath + "/platform/lib/gluetun-lib.nix") {
#     inherit config lib pkgs mkRootlessContainer;
#   }) mkGluetunInstance;
#   ...
#   config = lib.mkMerge [ (mkGluetunInstance { ... }) { ... } ];

{
  config,
  lib,
  pkgs,
  mkRootlessContainer,
}:

let
  # pasta's host alias, as seen from inside a rootless network namespace —
  # what `host.containers.internal` resolves to. Both the kill-switch hole
  # below and the app-db `reach = "hostPort"` tenants talk to this address.
  pastaHostAlias = config.fleet.podman.hostAlias;
in
rec {
  # The pin itself (and why it is `:latest` by digest) is the host's:
  # `fleet.gluetun.image`, defined beside the first tunnel. An image pin the
  # Updates page rewrites cannot live in a read-only engine input.
  gluetunImage = config.fleet.gluetun.image;

  # One exporter shape for every instance: polls the netns owner's
  # control API (localhost:8000 inside the shared netns) and serves
  # metrics on :8001, host-published by the owner.
  mkGluetunExporter =
    netnsOwner:
    mkRootlessContainer {
      image = config.fleet.gluetun.exporterImage;
      join = netnsOwner;
      environment = {
        GLUETUN_URL = "http://localhost:8000";
        EXPORTER_PORT = "8001";
        EXPORTER_INTERVAL = "30";
      };
    };

  # Netns-tenant decorator: a container that shares a gluetun instance's
  # netns (`--network=container:<owner>`) instead of a bridge. Rootless
  # podman maps container root -> the host operator, so PUID/PGID=0 means "run
  # as the user that owns the data" (non-linuxserver images ignore the
  # vars). Orders after the netns owner. Used by the host's own stacks
  # that ride a tunnel (on the reference host: its downloaders and *arrs).
  mkNetnsTenant =
    netnsOwner: args:
    mkRootlessContainer (
      args
      // {
        join = netnsOwner;
        environment = {
          PUID = "0";
          PGID = "0";
        }
        // (args.environment or { });
      }
    );

  mkSiteTenant = id: mkNetnsTenant config.fleet.exitPlacement.${id}.exit;

  # Keep code, auth policy and legacy state locations in trusted profiles.
  # The site names a vault module, never a path or an environment fragment.
  mkSiteExit =
    name: profile:
    let
      ledger = config.fleet.allocations;
      row = ledger.exits.${name} or (throw "missing site VPN exit ${name}");
    in
    mkGluetunInstance (
      profile
      // {
        inherit name;
        inherit (row) keyExpiry reminderDates;
        wgConfSops = config.fleet.site.moduleVault + "/${row.vault}/wg0.conf.sops";
        controlPort = ledger.tcp "${name}.control";
        exporterPort = ledger.tcp "${name}.exporter";
      }
    );

  # Everything a gluetun instance needs, as one config fragment: the
  # sops-encrypted WireGuard key + its expiry-reminder timer, the
  # kernel modules, statePaths (wireguard/ 0700, auth/ for the tracked
  # control-API policy), the fail-closed gluetun container + its
  # exporter sibling and the prometheus scrape.
  # A third VPN netns is one call plus a wg0.conf.sops + auth asset.
  mkGluetunInstance =
    {
      name, # netns-owner container name ("gluetun", "gluetun-argus")
      exporterName ? "${name}-exporter", # exporter container name
      secretName ? "${name}-wg0", # sops secret key for the wg config
      wgConfSops, # ./wg0.conf.sops (sops-encrypted binary, IN the rebuild trail)
      authConfig, # ./assets/config.toml — control-server auth policy (tracked)
      stateRoot, # host dir that holds <stateRoot>/gluetun
      keyExpiry, # "YYYY-MM-DD" — ProtonVPN key expiry
      reminderDates, # OnCalendar list for the expiry reminder (30/7 days out)
      reminderPrefix ? name, # unit name: <prefix>-wg-expiry-reminder
      subject, # what the tunnel serves, for the reminder mail
      runbookPath, # file whose header holds the renewal runbook
      ports, # host-publish list — ALL netns tenants' ports live here
      environment ? { }, # instance-specific gluetun env (kill-switch holes, port forwarding)
      # Punch the kill switch open for the HOST ONLY, so tenants in this
      # netns can dial a host-published port — in practice the shared
      # postgres cluster on :5433, which no netns tenant can reach over
      # a bridge (`fleet.appDatabases.<name>.reach = "hostPort"`).
      #
      # The address is pasta's host alias, not the LAN IP: pasta copies
      # the host's address into the namespace, so the LAN address from in
      # here is the namespace itself. A /32 so opening this reaches the
      # host and nothing else on the network.
      hostEgress ? false,
      provider ? "ProtonVPN", # whose network this exits on — see fleet.vpnEgress
      scrapeJob ? name, # prometheus job_name for the exporter
      controlPort,
      exporterPort,
      # In-netns web UIs published on this gluetun, each
      # { name, port, healthPath, authBypassRule?, healthHeaders? }.
      # Use the private proxy link when present. Keep legacy host
      # publications while other consumers migrate. The bypass
      # rule lets machine callers (API keys, RPC paths) through, since
      # they can't do an OIDC redirect. The instance still lists each
      # UI's port in `ports` — order there is load-bearing (it fixes
      # the container's ExecStart).
      webUis ? [ ],
    }:
    let
      # Preserve historical series across the move. The original instance
      # label is the series identity, not the address to dial.
      instance = "host.containers.internal:${toString exporterPort}";
      bridged = config.fleet.vpnEgress.${name}.bridged or false;
    in
    {
      # Registered from the call that creates the instance, so a third
      # tunnel appears on the dashboard by existing rather than by being
      # added to a list somewhere else. See fleet.vpnEgress.
      fleet.vpnEgress.${name} = {
        container = name;
        exporter = exporterName;
        job = scrapeJob;
        inherit
          controlPort
          subject
          provider
          keyExpiry
          ;
        runbook = runbookPath;
        portForwarding = (environment.VPN_PORT_FORWARDING or "off") == "on";
      };

      # Updating this pin is never just this container. It owns a network
      # namespace every tenant rides, so the restart takes all of them with
      # it and the VPN drops for the length of the switch — and because every
      # instance reads the same `fleet.gluetun.image` pin, moving one pin moves
      # the other tunnel in the same commit whether or not anyone meant to.
      # Both facts are invisible from the container's name, which is exactly
      # what `ceremony` is for.
      fleet.imageUpdates.${name}.ceremony =
        "owns the netns its tenants ride — all of them restart, and every gluetun instance shares this pin";

      # ProtonVPN shows the private key ONCE at export — the sops copy
      # IS the recovery path. Renewal: re-export from
      # account.protonvpn.com/downloads, `sops -e --input-type binary
      # --output-type binary wg0.conf > <wgConfSops>`, bump keyExpiry +
      # reminderDates.
      sops.secrets.${secretName} = {
        sopsFile = wgConfSops;
        format = "binary";
        owner = config.fleet.operator.user;
      };

      # Key expiry kills the tunnel silently (gluetun is fail-closed:
      # egress stops, nothing leaks).
      systemd.services."${reminderPrefix}-wg-expiry-reminder" = {
        description = "Reminder: ${subject} WireGuard key expires ${keyExpiry}";
        serviceConfig.Type = "oneshot";
        script = ''
          {
            echo "From: ${config.fleet.mail.sender}"
            echo "To: ${config.fleet.mail.alertTo}"
            echo "Subject: [${config.networking.hostName}] ${subject} WireGuard key expires ${keyExpiry}"
            echo
            echo "The ProtonVPN WireGuard key for ${subject} expires ${keyExpiry}."
            echo "Renewal runbook: header of ${runbookPath}."
          } | ${pkgs.msmtp}/bin/msmtp --account=default -t
        '';
      };
      systemd.timers."${reminderPrefix}-wg-expiry-reminder" = {
        wantedBy = [ "timers.target" ];
        timerConfig = {
          OnCalendar = reminderDates;
          Persistent = true; # fire on next boot if the box was off
        };
      };

      # The default is pasta. Private exit links add ordered attachments.
      # Even an empty list earns the mandatory
      # Type=oneshot systemd override from platform/podman.nix. The
      # exporter shares the owner's netns and needs the same.
      fleet.networkRuns.${name}.attachments = [ ];
      fleet.networkRuns.${exporterName}.attachments = [ ];

      # Host-loaded kernel modules gluetun needs (rootless can't load
      # them). Instances merge to the same set. gluetun writes its firewall
      # with iptables-nft; the legacy iptable_* modules are gone from 6.18.
      boot.kernelModules = [
        "wireguard"
        "nf_tables"
        "nft_compat"
        "nft_chain_nat"
        "tun"
      ];

      fleet.statePaths = {
        "${stateRoot}/gluetun" = { };
        "${stateRoot}/gluetun/auth" = { };
        "${stateRoot}/gluetun/wireguard".mode = "0700";
      };

      fleet.prometheusScrapes = [
        {
          job_name = scrapeJob;
          static_configs = [
            (
              if bridged then
                {
                  targets = [ "${name}:8001" ];
                  labels = { inherit instance; };
                }
              else
                { targets = [ instance ]; }
            )
          ];
        }
      ];

      fleet.webApps = lib.listToAttrs (
        map (
          u:
          lib.nameValuePair u.name (
            {
              inherit (u) healthPath;
              serviceUrl =
                let
                  host =
                    if config.fleet.vpnEgress.${name}.bridged then
                      config.fleet.allocations.peer "${name}-proxy" "exit"
                    else
                      "host.containers.internal";
                in
                "http://${host}:${toString u.port}";
              auth = "oidc";
            }
            // lib.optionalAttrs (u ? authBypassRule) { inherit (u) authBypassRule; }
            // lib.optionalAttrs (u ? healthHeaders) { inherit (u) healthHeaders; }
            # Pocket ID groups allowed on the derived client. Omitted =
            # admins only, which is right for the whole TV stack.
            // lib.optionalAttrs (u ? authGroups) { inherit (u) authGroups; }
          )
        ) webUis
      );

      virtualisation.oci-containers.containers.${name} = mkRootlessContainer {
        namespaceKind = "vpn";
        image = gluetunImage;
        ports = ports ++ [
          "${toString controlPort}:8000"
          "${toString exporterPort}:8001"
        ];

        volumes = [
          "${stateRoot}/gluetun:/gluetun"
          "${config.sops.secrets.${secretName}.path}:/gluetun/wireguard/wg0.conf:ro"
          # Control-server auth policy is config, not state — tracked in
          # the repo so a fresh restore keeps the exporter (and the VPN
          # alerts behind it) working.
          "${authConfig}:/gluetun/auth/config.toml:ro"
        ];

        environment = {
          VPN_SERVICE_PROVIDER = "custom";
          VPN_TYPE = "wireguard";
        }
        // (lib.optionalAttrs hostEgress { FIREWALL_OUTBOUND_SUBNETS = "${pastaHostAlias}/32"; })
        // environment;

        extraOptions = [
          "--cap-add=NET_ADMIN"
          "--device=/dev/net/tun"
        ];
      };

      virtualisation.oci-containers.containers.${exporterName} = mkGluetunExporter name;
    };
}
