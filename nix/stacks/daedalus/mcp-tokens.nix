# mcp-tokens — the /mcp door's tokens and documents (waves 6.9.4, 6.9.5).
# Part of the daedalus stack; never imports its siblings.
#
# The controller alone answers /mcp, /mcp/league and /mcp/aoe (6.9.5). It
# checks a presented token against the family in its own store
# (agent/store/src/ownership/mcp.rs); Settings › MCP tokens mint and revoke
# there, and the gateway's token (`gatewayTokenFile`) passes beside them. The
# family starts empty with the site (enrollment.nix, first start).
#
# The witness lists every revoked token outside every snapshotted tree, so one
# revoked after the last snapshot stays refused when the store is restored
# from it. `daedalus-mcp-reseal` writes it again from the store when the disk
# under /var/lib is new; until then every token is refused.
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
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    mkAgent
    accessVars
    mcpWitnessDir
    mcpTokenEnv
    ;
  cfg = config.fleet.daedalus.mcpTokens;
  docs = lib.fileset.toSource {
    root = ../../..;
    fileset = lib.fileset.unions [
      ../../../ARCHITECTURE.md
      ../../../BUILDS.md
    ];
  };
  reseal = mkAgent {
    name = "daedalus-mcp-reseal";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.util-linux # setpriv
    ];
    vars = accessVars;
    files = [
      ./host/access-agent.sh
      ./host/mcp-reseal.sh
    ];
  };
in

{
  options.fleet.daedalus.mcpTokens = {
    epoch = lib.mkOption {
      type = lib.types.strMatching "[A-Za-z0-9-]{1,256}";
      default = "initial";
      description = ''
        The MCP token family's epoch in the controller's store. A new site
        keeps the default; one whose tokens moved in from elsewhere names the
        epoch they were moved under. Another value than the store's refuses
        every token.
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

  config = lib.mkIf config.fleet.modules.daedalus.enable {
    systemd.tmpfiles.rules = [
      "d ${mcpWitnessDir} 0700 ${config.fleet.operator.user} ${config.fleet.operator.group} -"
    ];
    systemd.services.daedalus-controller = {
      environment =
        mcpTokenEnv
        // {
          DAEDALUS_MCP_DOCS = "${docs}";
        }
        // lib.optionalAttrs (cfg.gatewayTokenFile != null) {
          DAEDALUS_MCP_GATEWAY_TOKEN_FILE = cfg.gatewayTokenFile;
        };
      serviceConfig.ReadWritePaths = [ mcpWitnessDir ];
    };
    environment.systemPackages = [ reseal ];
  };
}
