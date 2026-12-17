# Reader and storage links are private. Only the uplink supplies a default route.
{
  config,
  lib,
  pkgs,
}:
{
  name,
  proxyPorts ? [ ],
  readers ? { },
  database ? false,
  bucket ? false,
}:
let
  cfg = config.fleet;
  ledger = cfg.allocations;
  storage =
    lib.optional database {
      role = "pg";
      port = 5432;
    }
    ++ lib.optional bucket {
      role = "garage";
      port = 3900;
    };
  roles = [
    "uplink"
  ]
  ++ lib.optional (proxyPorts != [ ]) "proxy"
  ++ [
    "control"
    "metrics"
  ]
  ++ map (s: s.role) storage;
  bridge = role: "${name}-${role}";
  address = role: ledger.peer (bridge role) "exit";
  reader = role: port: {
    address = ledger.peer (bridge role) "reader";
    inherit port;
  };
  # A second named reader of the control server (`fleet.vpnControlReader`),
  # on the same link at its own ledger address.
  controlReader = cfg.vpnControlReader;
  controlReaderAddress = ledger.peer (bridge "control") "controllerReader";
  inbound =
    map (reader "proxy") proxyPorts
    ++ [
      (reader "control" 8000)
      (reader "metrics" 8001)
    ]
    ++ lib.optional (controlReader != null) {
      address = controlReaderAddress;
      port = 8000;
    };
  members =
    link:
    lib.sort builtins.lessThan (
      lib.attrNames (
        lib.filterAttrs (
          _: run: builtins.elem link (map (a: lib.head (lib.splitString ":" a)) (run.attachments or [ ]))
        ) cfg.networkPlan
      )
    );
  extra = lib.filterAttrs (_: r: r.bridge != bridge "control") readers;
  grants = lib.concatLists (
    lib.mapAttrsToList (
      id: r:
      lib.mapAttrsToList (service: port: {
        inherit id service port;
        inherit (r) bridge;
        endpoint = "${id}-${service}";
        address = ledger.peer r.bridge "reader";
      }) r.services
    ) readers
  );
  provider = role: ledger.peer (bridge role) role;
  outbound = map (s: {
    address = provider s.role;
    inherit (s) port;
  }) storage;
  networks =
    lib.listToAttrs (map (role: lib.nameValuePair "${bridge role}-net" (address role)) roles)
    // lib.mapAttrs' (_: r: lib.nameValuePair "${r.bridge}-net" (ledger.peer r.bridge "exit")) extra;
  inherit (cfg.networkGroups.${name}) tenants;
  policy = import ./exit-policy.nix { inherit pkgs; } {
    runtimeDrain = cfg.vpnEgress.${name}.runtimeDrain;
    inbound = inbound ++ map (g: { inherit (g) address port; }) grants;
    inherit
      name
      networks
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
  assertions =
    lib.optional (proxyPorts != [ ]) (checkReader "proxy" "traefik")
    ++ [
      (checkReader "control" "app-daedalus")
      (checkReader "metrics" "prometheus")
      {
        # The control link holds a fixed, named list: the owner, the app and
        # (when one is named) the control plane's second reader at its own
        # address.
        assertion =
          members (bridge "control") == lib.sort builtins.lessThan (
            [
              name
              "app-daedalus"
            ]
            ++ lib.optional (controlReader != null) controlReader
          )
          && (
            controlReader != null
            -> builtins.elem "${bridge "control"}:ip=${controlReaderAddress}" (
              cfg.networkPlan.${controlReader}.attachments or [ ]
            )
          );
        message = "VPN ${name}: its control link holds ${name}, app-daedalus and fleet.vpnControlReader (at its controllerReader address) alone";
      }
      {
        assertion = !(builtins.elem (bridge "uplink") cfg.internalBridges);
        message = "VPN ${name} requires a routed uplink";
      }
    ]
    ++ map ({ role, ... }: {
      assertion =
        builtins.elem (bridge role) cfg.internalBridges
        && builtins.elem "${bridge role}:ip=${provider role}" (cfg.networkPlan.${role}.attachments or [ ]);
      message = "VPN ${name} requires a private link to ${role}";
    }) storage
    ++ map (g: {
      assertion =
        builtins.elem g.service tenants
        && builtins.elem g.port cfg.exitTenants.${g.service}.tcpListeners
        && builtins.elem g.bridge cfg.internalBridges
        && builtins.elem "${g.bridge}:ip=${g.address}" cfg.networkPlan.${g.id}.attachments;
      message = "VPN ${name}: invalid private reader ${g.id} for ${g.service}";
    }) grants;
  fleet.privateExitLinks = lib.mapAttrs' (
    id: r:
    lib.nameValuePair r.bridge {
      reader = id;
      owner = name;
    }
  ) extra;
  fleet.bridgeSubnets.${bridge "uplink"} = ledger.subnets.${bridge "uplink"};
  fleet.networkRuns = lib.mkMerge (
    [
      {
        ${name}.attachments =
          map (role: "${bridge role}:ip=${address role}") roles
          ++ map (r: "${r.bridge}:ip=${ledger.peer r.bridge "exit"}") (lib.attrValues extra);
      }
    ]
    ++ map (g: {
      ${name}.endpoints.${g.endpoint} = {
        inherit (g) bridge port;
        protocol = "tcp";
      };
      ${g.id}.peers.${g.service} = {
        run = name;
        inherit (g) endpoint;
      };
    }) grants
  );
  fleet.vpnEgress.${name} = {
    inherit proxyPorts;
    bridged = true;
    runtimeDrain = true;
    databaseLink = database;
    bucketLink = bucket;
  };
  virtualisation.oci-containers.containers.${name} = {
    extraOptions = map (s: "--add-host=${s.role}:${provider s.role}") storage;
    environment = {
      FIREWALL_INPUT_PORTS = lib.concatStringsSep "," (
        lib.unique (map (p: toString p.port) (inbound ++ grants))
      );
    }
    // lib.optionalAttrs (outbound != [ ]) {
      FIREWALL_OUTBOUND_SUBNETS = lib.concatStringsSep "," (
        lib.unique (map (p: "${p.address}/32") outbound)
      );
    };
  };
  systemd.services = {
    "podman-${name}" = policy.ownerService;
    # Run as the owner's ExecStartPost runs: the operator's rootless podman.
    "${name}-fence" = lib.recursiveUpdate policy.fenceService {
      serviceConfig = {
        User = cfg.operator.user;
        Group = cfg.operator.group;
        Environment = [
          "HOME=${cfg.operator.home}"
          "XDG_RUNTIME_DIR=${cfg.operator.runtimeDir}"
        ];
      };
    };
  }
  // lib.genAttrs (map (id: "podman-${id}") tenants) (_: policy.tenantService);
}
