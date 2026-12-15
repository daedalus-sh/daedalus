# Host publications stay during reader migration. Reader bridges never
# supply a default route. The sole ordinary bridge carries VPN transport.
{
  config,
  lib,
  pkgs,
}:
{
  name,
  proxyPorts,
  hostPorts,
  database ? false,
}:
let
  cfg = config.fleet;
  ledger = cfg.allocations;
  roles = [
    "uplink"
    "proxy"
    "control"
    "metrics"
  ]
  ++ lib.optional database "pg";
  bridge = role: "${name}-${role}";
  address = role: ledger.peer (bridge role) "exit";
  reader = role: port: {
    address = ledger.peer (bridge role) "reader";
    inherit port;
  };
  inbound = map (reader "proxy") proxyPorts ++ [
    (reader "control" 8000)
    (reader "metrics" 8001)
  ];
  pg = ledger.peer (bridge "pg") "pg";
  outbound =
    map (port: {
      address = cfg.podman.hostAlias;
      inherit port;
    }) hostPorts
    ++ lib.optional database {
      address = pg;
      port = 5432;
    };
  networks = lib.listToAttrs (
    map (role: lib.nameValuePair "${bridge role}-net" (address role)) roles
  );
  inherit (cfg.networkGroups.${name}) tenants;
  policy = import ./exit-policy.nix { inherit pkgs; } {
    inherit
      name
      networks
      inbound
      outbound
      tenants
      ;
  };
  checkReader = role: container: {
    assertion =
      builtins.elem (bridge role) cfg.internalBridges
      && builtins.elem "${bridge role}:ip=${ledger.peer (bridge role) "reader"}" (
        cfg.networkPlan.${container}.attachments or [ ]
      );
    message = "VPN ${name} requires its private ${role} link to ${container}";
  };
in
{
  assertions = [
    (checkReader "proxy" "traefik")
    (checkReader "control" "app-daedalus")
    (checkReader "metrics" "prometheus")
    {
      assertion = !(builtins.elem (bridge "uplink") cfg.internalBridges);
      message = "VPN ${name} requires a routed uplink";
    }
  ]
  ++ lib.optional database {
    assertion =
      builtins.elem (bridge "pg") cfg.internalBridges
      && builtins.elem "${bridge "pg"}:ip=${pg}" (cfg.networkPlan.pg.attachments or [ ]);
    message = "VPN ${name} requires a private link to pg";
  };
  fleet.bridgeSubnets.${bridge "uplink"} = ledger.subnets.${bridge "uplink"};
  fleet.networkRuns.${name}.attachments = map (role: "${bridge role}:ip=${address role}") roles;
  fleet.vpnEgress.${name} = {
    bridged = true;
    databaseLink = database;
  };
  virtualisation.oci-containers.containers.${name} = {
    extraOptions = lib.optional database "--add-host=pg:${pg}";
    environment = {
      FIREWALL_INPUT_PORTS = lib.concatMapStringsSep "," (p: toString p.port) inbound;
    }
    // lib.optionalAttrs (outbound != [ ]) {
      FIREWALL_OUTBOUND_SUBNETS = lib.concatStringsSep "," (
        lib.unique (map (p: "${p.address}/32") outbound)
      );
    };
  };
  systemd.services = {
    "podman-${name}" = policy.ownerService;
  }
  // lib.genAttrs (map (id: "podman-${id}") tenants) (_: policy.tenantService);
}
