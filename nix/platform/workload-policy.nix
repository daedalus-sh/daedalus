# Explicit local workloads. Existing grouped services and VPN exits already
# have their own policy owners. Never infer "direct" from missing metadata.
{
  config,
  lib,
  pkgs,
  mkRootlessContainer,
  ...
}:
let
  inherit (lib) mkOption types;
  cfg = config.fleet;
  policies = cfg.workloadPolicies;
  peer = types.submodule {
    options = {
      address = mkOption { type = types.str; };
      proto = mkOption {
        type = types.enum [
          "tcp"
          "udp"
        ];
        default = "tcp";
      };
      port = mkOption { type = types.ints.between 1 65535; };
    };
  };
  # Only a reviewed forward-proxy peer can be selected. Environment proxy
  # settings are advisory and never substitute for a namespace policy.
  selected = cfg.allocations.overrides.proxies or { };
  proxyEnv = import ./lib/forward-proxy.nix { inherit cfg selected; };
  restricted = lib.filterAttrs (_: p: p.kind != "direct") policies;
  owner = id: "policy-${id}";
  fences = lib.mapAttrs (
    id: p:
    (import ./lib/fence.nix { inherit pkgs; }).mkOwner {
      name = owner id;
      tenants = [ id ];
      policy = {
        inbound = lib.attrValues p.inbound;
        members = [
          {
            inherit (p) uid;
            peers = lib.attrValues p.destinations;
          }
        ];
      };
    }
  ) restricted;
  workloads = config.virtualisation.oci-containers.containers;
  owners = f: lib.mapAttrs' (id: p: lib.nameValuePair (owner id) (f id p)) restricted;
in
{
  options.fleet.forwardProxyPeers = mkOption {
    type = types.attrsOf (types.listOf types.nonEmptyStr);
    default = { };
    description = "Allowed HTTP forward proxy peer keys per direct workload. Select one in network.json overrides.proxies by run ID.";
  };
  options.fleet.workloadPolicies = mkOption {
    default = { };
    description = "Opt-in independent workloads. Restricted workloads join policy-<id> and keep their own attachments empty. Use exitTenants for VPN placement.";
    type = types.attrsOf (
      types.submodule {
        options = {
          kind = mkOption {
            type = types.enum [
              "direct"
              "none"
              "allow"
            ];
          };
          uid = mkOption {
            type = types.ints.between 0 65535;
            default = 0;
          };
          attachments = mkOption {
            type = types.listOf types.str;
            default = [ ];
          };
          inbound = mkOption {
            type = types.attrsOf peer;
            default = { };
          };
          destinations = mkOption {
            type = types.attrsOf peer;
            default = { };
          };
        };
      }
    );
  };
  config = {
    assertions = lib.mapAttrsToList (
      id: p:
      let
        c = workloads.${id} or null;
      in
      {
        assertion =
          c != null
          && c.namespaceKind == null
          && c.networkVariant == "ordinary"
          && (p.kind == "allow") == (p.destinations != { })
          && (
            if p.kind == "direct" then
              c.join == null && p.attachments == [ ] && p.inbound == { }
            else
              c.join == owner id
              && cfg.networkGroups.${owner id}.tenants == [ id ]
              && c.user == toString p.uid
              && c.ports == [ ]
              && !lib.any (arg: lib.hasPrefix "--cap-add" arg || lib.hasPrefix "--privileged" arg) c.extraOptions
          );
        message = "Invalid workload policy for ${id}: check mode, destinations, UID, privileges and exclusive namespace membership.";
      }
    ) policies;
    fleet.manualPins = owners (
      id: _: {
        version = pkgs.catatonit.version;
        upstream = "openSUSE/catatonit";
        containers = [ (owner id) ];
        note = "Idle policy namespace owner. Catatonit follows the nixpkgs pin.";
      }
    );
    fleet.logStacks = lib.mapAttrs (id: _: [ (owner id) ]) restricted;
    fleet.networkRuns = owners (_: p: { inherit (p) attachments; });
    virtualisation.oci-containers.containers = lib.mkMerge [
      (owners (id: _: mkRootlessContainer (fences.${id}.container // { namespaceKind = "pod"; })))
      (lib.mapAttrs (_: _: { extraOptions = [ "--cap-drop=ALL" ]; }) restricted)
      (lib.mapAttrs (id: key: { environment = proxyEnv id key; }) selected)
    ];
    systemd.services = lib.mkMerge (
      lib.mapAttrsToList (id: f: {
        "podman-${owner id}" = f.ownerService;
        "podman-${id}" = f.tenantService;
      }) fences
    );
  };
}
