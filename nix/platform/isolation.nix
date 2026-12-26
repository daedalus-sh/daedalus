# platform/isolation.nix — the routed half of `fleet.webApps.<n>.isolated`:
# each isolated app's private bridge (traefik joins it), the iptables guard
# that keeps every other bridge from dialing into it, and the assertions that
# keep isolation honest. The options are platform/publishing-options.nix;
# the rest of the publish layer is platform/publishing.nix.

{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.fleet;

  inherit (import ./lib/fleet-lib.nix { inherit lib; }) bridgeOf;

  # Private ingress bridges for `webApps.<n>.isolated` (bridge short
  # name per app; traefik joins each as an extra membership).
  # serviceName != null guard: a null name would crash the
  # networkRuns materialization below before the friendly
  # "`isolated` needs `serviceName`" assertion could fire.
  isolatedWebApps = lib.filterAttrs (
    _: w: w.isolated && w.serviceName != null && w.port != null
  ) cfg.webApps;
  # An ingress backend can share an existing hostname without owning
  # a DNS entry, callback or second browser route.
  isolatedApps =
    isolatedWebApps
    // lib.mapAttrs (
      _: backend:
      backend
      // {
        isolated = true;
        proxyProof = false;
      }
    ) cfg.isolatedBackends;
  isoBridge = n: "iso-${n}";

  # The routed half of `isolated`. Every bridge lives in ONE rootless network
  # namespace, and that namespace forwards between them: without this, a
  # container on traefik-net (or a WireGuard peer, masqueraded onto it) dials
  # an isolated app's address on its private bridge and the kernel routes the
  # packet there — traefik's gate never sees it. Netavark's own `isolate`
  # option does not close that, `isolate=strict` included: both only drop
  # what LEAVES an isolated bridge (`-i <bridge> ! -o <bridge>`), so a plain
  # bridge still reaches it.
  #
  # So one chain, FLEET_ISO, jumped to from the namespace's FORWARD chain,
  # holds one rule per isolated app: a NEW connection whose destination is the
  # private subnet and whose source is not is dropped. Traefik and the app
  # share the bridge, so their traffic is switched on it and never forwarded;
  # the app's own outbound connections, and the replies to them, are
  # ESTABLISHED and pass.
  #
  # Except a connection that was DNATed there, i.e. addressed to a published
  # port: netavark points traefik's 80/443 at whichever of its addresses it
  # likes, an iso bridge's included, and every container reaching a published
  # hostname (LAN IP → DNAT → traefik) crosses this chain to get there.
  # Dropping those would break hairpin ingress for the whole box. An
  # isolated app publishes no port of its own, so a DNATed connection into
  # its subnet can only be one to traefik — the gate itself.
  #
  # The subnets are PINNED (`fleet.bridgeSubnets.iso-<name>`, asserted), so
  # the rules are the store file below, whole: loaded with `iptables-restore
  # --noflush`, which replaces the chain's contents in one transaction —
  # idempotent, and an app no longer isolated leaves no rule behind. The guard
  # checks each bridge really has its pin first (an existing bridge keeps the
  # subnet it was made with: `podman network create --ignore`) and fails the
  # container's start if not. Every isolated container loads it before it
  # starts (ExecStartPre: no window in which it serves unguarded) and again
  # once it runs (ExecStartPost): the namespace goes when its last container
  # stops, and one created by the start itself only exists after it.
  # (`or`: an unpinned bridge is the assertion's to report, by name.)
  # An isolated client may consume a VPN service over a dedicated
  # internal link. Guard both subnets, including the client-facing end.
  # Every such bridge must have exactly the declared two participants.
  links = cfg.privateExitLinks;
  forClient = id: lib.attrNames (lib.filterAttrs (_: link: link.reader == id) links);
  # A fixed-code reader's own bridge to an isolated app (`isolatedReaders`):
  # guarded with the app's subnets, and the one other bridge it may sit on.
  readersOf = id: lib.attrNames (lib.filterAttrs (_: link: link.service == id) cfg.isolatedReaders);
  guarded =
    lib.concatLists (
      lib.mapAttrsToList (
        n: w:
        map (bridge: {
          app = n;
          inherit bridge;
          subnet = cfg.bridgeSubnets.${bridge} or "unpinned";
        }) ([ (isoBridge n) ] ++ forClient w.serviceName ++ readersOf w.serviceName)
      ) isolatedApps
    )
    # The network of an app's own parts, by the same rule: nothing outside it
    # opens a connection into it.
    ++ lib.mapAttrsToList (app: _: {
      inherit app;
      bridge = "parts-${app}";
      subnet = cfg.bridgeSubnets."parts-${app}";
    }) inParts;
  inParts = lib.filterAttrs (_: a: lib.length (lib.attrNames a.parts) > 1) cfg.appParts;
  members =
    bridge:
    lib.attrNames (
      lib.filterAttrs (_: run: builtins.elem bridge (map bridgeOf run.attachments)) cfg.networkPlan
    );
  isoRules = pkgs.writeText "fleet-iso.rules" ''
    *filter
    :FLEET_ISO - [0:0]
    ${
      lib.concatMapStrings (
        { bridge, subnet, ... }:
        ''
          -A FLEET_ISO -d ${subnet} ! -s ${subnet} -m conntrack --ctstate NEW -m conntrack ! --ctstate DNAT -m comment --comment "fleet isolated: ${bridge}-net" -j DROP
        ''
      ) guarded
    }COMMIT
  '';

  # The guard: isolation-guard.sh checks the pins, then enters the namespace
  # once to run isolation-load.sh (the chain and its jump).
  isoPins = pkgs.writeText "fleet-iso.pins" (
    lib.concatMapStrings (
      {
        app,
        bridge,
        subnet,
      }:
      "${app} ${bridge}-net ${subnet}\n"
    ) guarded
  );
  isoLoad = pkgs.writeShellApplication {
    name = "fleet-iso-load";
    runtimeInputs = [
      pkgs.iptables
      pkgs.gnused
    ];
    text = ''
      RULES=${isoRules}
      ${builtins.readFile ./isolation-load.sh}
    '';
  };
  guards = app: container: {
    "podman-${container}".serviceConfig = {
      ExecStartPre = [ "${lib.getExe isoGuard} ${app}" ];
      ExecStartPost = [ "${lib.getExe isoGuard} ${app}" ];
    };
  };
  isoGuard = pkgs.writeShellApplication {
    name = "fleet-iso-guard";
    runtimeInputs = [
      pkgs.podman
      pkgs.util-linux
    ];
    text = ''
      PINS=${isoPins}
      LOAD=${lib.getExe isoLoad}
      LOCK=${lib.escapeShellArg "${cfg.appsUser.runtimeDir}/fleet-iso-guard.lock"}
      ${builtins.readFile ./isolation-guard.sh}
    '';
  };
in
{
  options.fleet.isolatedBackends = lib.mkOption {
    type = lib.types.attrsOf (
      lib.types.submodule {
        options = {
          serviceName = lib.mkOption { type = lib.types.str; };
          port = lib.mkOption { type = lib.types.port; };
        };
      }
    );
    default = { };
    description = "Isolated Traefik upstreams without a separate web app or hostname.";
  };
  options.fleet.privateExitLinks = lib.mkOption {
    type = lib.types.attrsOf (
      lib.types.submodule {
        options = {
          reader = lib.mkOption { type = lib.types.str; };
          owner = lib.mkOption { type = lib.types.str; };
        };
      }
    );
    default = { };
    description = "Pairwise internal bridges contributed by exit-links.";
  };
  options.fleet.vpnControlReader = lib.mkOption {
    type = lib.types.nullOr (lib.types.enum [ "daedalus-services" ]);
    default = null;
    description = ''
      The one run besides the owner that sits on every VPN exit's control link (`<exit>-control`), at its `controllerReader`
      ledger address, and is admitted to gluetun's control port there: the
      control plane's services reader, fixed code that reads the exit's
      address and forwarded port. A fixed, named choice; exit-links asserts
      the link's members.
    '';
  };
  options.fleet.isolatedReaders = lib.mkOption {
    type = lib.types.attrsOf (
      lib.types.submodule {
        options = {
          reader = lib.mkOption {
            type = lib.types.str;
            description = "The reader's run: fixed code that never sends an identity header.";
          };
          service = lib.mkOption {
            type = lib.types.str;
            description = "The isolated app's `serviceName`.";
          };
        };
      }
    );
    default = { };
    description = ''
      Pairwise internal bridges (by name) on which one fixed-code reader
      reads an isolated app directly, with that app's own key: pinned,
      internal, exactly the two members, and guarded with the app's subnets.
      The app trusts an identity header on its bridges, so the reader is
      only ever code whose requests carry none (the control plane's services
      reader, whose tests assert it).
    '';
  };
  config = {
    assertions =
      lib.mapAttrsToList (name: backend: {
        assertion =
          !(cfg.webApps ? ${name})
          && builtins.elem (isoBridge name) cfg.internalBridges
          &&
            members (isoBridge name) == lib.sort builtins.lessThan [
              "traefik"
              backend.serviceName
            ];
        message = "Isolated backend ${name} requires a unique name and an exclusive internal bridge to Traefik.";
      }) cfg.isolatedBackends
      ++ lib.mapAttrsToList (bridge: link: {
        assertion =
          cfg.bridgeSubnets ? ${bridge}
          && builtins.elem bridge cfg.internalBridges
          && (cfg.networkGroups.${link.owner}.kind or null) == "vpn"
          && cfg.vpnEgress.${link.owner}.bridged
          &&
            members bridge == lib.sort builtins.lessThan [
              link.reader
              link.owner
            ]
          && lib.any (p: p.run == link.owner && p.address != null && p.address.bridge == bridge) (
            lib.attrValues cfg.networkPlan.${link.reader}.peers
          );
        message = "Private VPN link ${bridge} requires an exclusive pinned internal reader/owner pair with a named service.";
      }) links
      ++ lib.mapAttrsToList (bridge: link: {
        assertion =
          cfg.bridgeSubnets ? ${bridge}
          && builtins.elem bridge cfg.internalBridges
          && lib.any (w: w.serviceName == link.service) (lib.attrValues isolatedApps)
          &&
            members bridge == lib.sort builtins.lessThan [
              link.reader
              link.service
            ];
        message = "Isolated reader link ${bridge} requires a pinned internal bridge holding ${link.reader} and the isolated ${link.service} alone.";
      }) cfg.isolatedReaders
      ++ (lib.mapAttrsToList (n: _: {
        assertion = cfg.bridgeSubnets ? ${isoBridge n};
        message = ''
          fleet.webApps.${n}: an `isolated` app's private bridge must be pinned —
          fleet.bridgeSubnets.${isoBridge n} = "<a /24 no other bridge uses>"; — so
          its routed guard is a fixed rule set (isoRules). A bridge that
          already exists keeps its subnet, so pin the one it has
          (`podman network inspect ${isoBridge n}-net`).
        '';
      }) isolatedApps)
      ++ (lib.mapAttrsToList (n: w: {
        assertion =
          (w.isolated && w.serviceName != null)
          -> !(lib.elem "traefik" (map bridgeOf (cfg.networkPlan.${w.serviceName}.attachments or [ ])));
        message = ''
          fleet.webApps.${n}: `isolated` is defeated by also listing
          "traefik" in networkRuns.${toString w.serviceName}.attachments — the
          shared bridge reopens the direct path isolation exists to close.
        '';
      }) (cfg.webApps // isolatedApps))
      ++ (lib.mapAttrsToList (
        n: w:
        let
          others = lib.subtractLists (
            [
              (isoBridge n)
              # The app's own other parts (parts/parts.nix).
              "parts-${n}"
            ]
            ++ forClient w.serviceName
            ++ readersOf w.serviceName
          ) (map bridgeOf (cfg.networkPlan.${w.serviceName}.attachments or [ ]));
        in
        {
          assertion = (w.isolated && w.serviceName != null && !w.proxyProof) -> others == [ ];
          message = ''
            fleet.webApps.${n}: `isolated` but ${toString w.serviceName} also
            sits on ${lib.concatStringsSep ", " others} — every peer on a
            shared bridge can dial it and forge the identity header. Join the
            backends it needs to iso-${n}-net instead (e.g.
            `fleet.networkRuns.pg.attachments = [ "iso-${n}" ]`), or make the app
            verify `proxyProof`.
          '';
        }
      ) (cfg.webApps // isolatedApps));

    # Isolated apps: the upstream lives on its private bridge and
    # traefik joins it as an extra membership (lists merge with the
    # traefik stack's own entry).
    fleet.networkRuns = lib.mkMerge (
      lib.mapAttrsToList (n: w: {
        ${w.serviceName} = {
          attachments = [ (isoBridge n) ];
          endpoints."http-${n}" = {
            bridge = isoBridge n;
            protocol = "tcp";
            inherit (w) port;
          };
        };
        traefik.peers."http-${n}" = {
          run = w.serviceName;
          endpoint = "http-${n}";
        };
      }) isolatedApps
      ++ lib.optional (isolatedApps != { }) {
        traefik.attachments = lib.mkAfter (map isoBridge (lib.attrNames isolatedApps));
      }
    );

    # Keep every guard if a run offers multiple isolated endpoints.
    systemd.services = lib.mkMerge (
      lib.mapAttrsToList (n: w: guards n w.serviceName) isolatedApps
      ++ lib.concatLists (lib.mapAttrsToList (app: a: map (guards app) (lib.attrNames a.parts)) inParts)
    );
  };
}
