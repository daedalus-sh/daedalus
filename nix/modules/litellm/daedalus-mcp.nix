# daedalus's MCP tools, League's, and those of each integration that is on,
# through the gateway.
#
# The controller serves them at /mcp, /mcp/league and /mcp/<id> behind a
# scoped token (the app stopped serving MCP in 6.9.5). This puts them
# on the gateway as well, so a claude.ai connector reaches them the way it
# reaches every other published server: a sign-in at the edge
# (`fleet.modules.litellm.edge`), then the `claude` virtual key, then this
# token, which neither of those two ever shows a client.
#
# The token is write-scoped, so a signed-in connector can do what the MCP
# write tools do, recorded as `mcp:gateway`. A virtual key reaches no MCP server
# unless granted (mcp.nix), so Open WebUI and the apps' keys do not get it.
#
# The box's own Claude Code sessions keep using /mcp directly, on the LAN.
#
# Rotate by deleting the file, then restarting daedalus-mcp-token and
# podman-litellm: the gateway reads env files only at start, and the
# controller reads the file on each call.

{
  config,
  lib,
  pkgs,
  ...
}:

let
  tokenFile = "${config.fleet.machineState}/litellm/daedalus-mcp.env";
  containers = [ "podman-litellm.service" ];
  # MCP reaches the gateway only through the controller's route on the
  # daedalus hostname (6.9.5).
  on = config.fleet.modules.litellm.enable && config.fleet.modules.daedalus.enable;
  door = path: "https://${config.fleet.webApps.daedalus.hostname}${path}";

  # The tools an integration declares (`tools` in its module.json), while it is
  # on: read-only but for what its own folder writes, and nothing of the box.
  declared = lib.filterAttrs (
    id: m: m ? tools && config.fleet.modules.${id}.enable
  ) config.fleet.moduleDefinitions;
  integrations = lib.mapAttrs' (
    id: m:
    lib.nameValuePair m.tools.connector {
      url = door "/mcp/${id}";
      authType = "bearer_token";
      authValue = "os.environ/MCP_GATEWAY_TOKEN";
      inherit (m.tools) description;
      logoUrl = "https://cdn.jsdelivr.net/gh/daedalus-sh/daedalus@main/ui/public/${m.icon}";
      exposeRemotely = true;
    }
  ) declared;

  mint = pkgs.writeShellApplication {
    name = "daedalus-mcp-token";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.openssl
    ];
    text = ''
      FILE=${lib.escapeShellArg tokenFile}
      OWNER=${lib.escapeShellArg config.fleet.operator.user}
      GROUP=${lib.escapeShellArg config.fleet.operator.group}
      VAR=MCP_GATEWAY_TOKEN
      PREFIX=dmcp
      ${builtins.readFile ./assets/mcp-token.sh}
    '';
  };
in
{
  config = lib.mkIf on {
    # The controller accepts this token as `gateway`
    # (stacks/daedalus/mcp-tokens.nix).
    fleet.daedalus.mcpTokens.gatewayTokenFile = tokenFile;

    fleet.services.connectors = integrations // {
      Daedalus = {
        # The private controller route, so the gateway and LAN callers share
        # the same request checks.
        url = door "/mcp";
        authType = "bearer_token";
        authValue = "os.environ/MCP_GATEWAY_TOKEN";
        description = "daedalus: this box's apps, builds, deploys, image pins and health";
        logoUrl = "https://daedalus.${config.fleet.baseDomain}/favicon.png";
        exposeRemotely = true;
      };

      # The game assistant's server: the same app and the same token, but a
      # separate, read-only set of tools (agent/src/service/web/mcp/league.rs in
      # the engine), so the connector that holds it can change nothing on the box.
      League = {
        url = door "/mcp/league";
        authType = "bearer_token";
        authValue = "os.environ/MCP_GATEWAY_TOKEN";
        description = "League of Legends: the live game, the shop's sums, champion select and past games, read from the player's own client";
        logoUrl = "https://cdn.jsdelivr.net/gh/homarr-labs/dashboard-icons/png/league-of-legends.png";
        exposeRemotely = true;
      };
    };

    # The app no longer reads this token (6.9.5): only the gateway and the
    # controller do.
    virtualisation.oci-containers.containers.litellm.environmentFiles = [ tokenFile ];

    systemd.services.daedalus-mcp-token = {
      description = "Generate the token the gateway presents at daedalus's /mcp";
      before = containers;
      wantedBy = containers ++ [ "multi-user.target" ];
      after = [ "local-fs.target" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = lib.getExe mint;
      };
    };
  };
}
