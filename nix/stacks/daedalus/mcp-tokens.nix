# mcp-tokens — the /mcp door's tokens and documents (waves 6.9.4, 6.9.5).
# Part of the daedalus stack; never imports its siblings.
#
# The controller alone answers /mcp, /mcp/league and /mcp/aoe (6.9.5): the
# app serves no MCP and holds no token table. It reaches them only through
# `privateWeb`; without it the three paths go to the app, which answers them
# 404.
#
# `fleet.daedalus.mcpTokens.epoch` names the token family in the
# controller's store (agent/store/src/ownership/mcp.rs). Set, the controller
# checks a presented token against the store; Settings › MCP tokens mint and
# revoke there. Null, no table token is known and only the gateway's token
# (`gatewayTokenFile`) passes. A host that never ran 6.9.4's handoff gives
# the epoch an empty family with `daedalus-mcp-handoff init`; `reseal`
# rewrites the revocation witness from the store. The witness sits outside
# every snapshotted tree, so a token revoked after the last snapshot stays
# refused when the store is restored from it.
#
# `/mcp`'s two resources are ARCHITECTURE.md and BUILDS.md from this engine
# revision, handed to the controller as a store directory.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; }) mkAgent;
  cfg = config.fleet.daedalus.mcpTokens;
  on = cfg.epoch != null;
  door = config.fleet.modules.daedalus.enable && config.fleet.daedalus.privateWeb;
  store = "${config.fleet.machineState}/controller/core.sqlite";
  witnessDir = "/var/lib/daedalus-mcp";
  witness = "${witnessDir}/revoked";
  docs = lib.fileset.toSource {
    root = ../../..;
    fileset = lib.fileset.unions [
      ../../../ARCHITECTURE.md
      ../../../BUILDS.md
    ];
  };
  handoff = mkAgent {
    name = "daedalus-mcp-handoff";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.util-linux # setpriv
    ];
    vars = {
      STORE = store;
      WITNESS = witness;
      EPOCH = cfg.epoch;
      OPERATOR = config.fleet.operator.user;
    };
    files = [ ./host/mcp-handoff.sh ];
  };
in

{
  options.fleet.daedalus.mcpTokens = {
    epoch = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[A-Za-z0-9-]{1,256}");
      default = null;
      description = ''
        The MCP token family's epoch in the controller's store. Set, the
        controller checks /mcp tokens against the family under it and
        Settings › MCP tokens mint and revoke there; a new host gives it an
        empty family with `daedalus-mcp-handoff init`. Null, only the
        gateway's token passes. Needs `privateWeb`.
      '';
    };
    gatewayTokenFile = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = ''
        The env file holding `MCP_GATEWAY_TOKEN`, the gateway's token. The
        controller accepts it as the `gateway` identity with the write scope,
        reading the file on each call. Null: the gateway's token is refused.
      '';
    };
  };

  config = lib.mkMerge [
    (lib.mkIf (config.fleet.modules.daedalus.enable && on) {
      assertions = [
        {
          assertion = config.fleet.daedalus.privateWeb;
          message = "fleet.daedalus.mcpTokens.epoch needs fleet.daedalus.privateWeb: the controller sees /mcp only there.";
        }
      ];
    })
    (lib.mkIf door {
      systemd.services.daedalus-controller.environment = {
        DAEDALUS_MCP_DOCS = "${docs}";
      }
      // lib.optionalAttrs (cfg.gatewayTokenFile != null) {
        DAEDALUS_MCP_GATEWAY_TOKEN_FILE = cfg.gatewayTokenFile;
      };
    })
    (lib.mkIf (door && on) {
      systemd.tmpfiles.rules = [
        "d ${witnessDir} 0700 ${config.fleet.operator.user} ${config.fleet.operator.group} -"
      ];
      systemd.services.daedalus-controller = {
        environment = {
          DAEDALUS_MCP_TOKEN_EPOCH = cfg.epoch;
          DAEDALUS_MCP_TOKEN_WITNESS = witness;
        };
        serviceConfig.ReadWritePaths = [ witnessDir ];
      };
      environment.systemPackages = [ handoff ];
    })
  ];
}
