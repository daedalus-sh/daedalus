# daedalus's MCP tools, and the game tools it also serves (League, Age of Empires), through the gateway.
#
# The control plane serves them at /mcp behind a scoped token. This puts them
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
# Rotate by deleting the file, then restarting daedalus-mcp-token,
# podman-litellm and podman-app-daedalus: both read env files only at start.

{
  config,
  lib,
  pkgs,
  ...
}:

let
  tokenFile = "${config.fleet.machineState}/litellm/daedalus-mcp.env";
  # 6.9.5 step 1: every MCP route goes through the controller when the host
  # has its private route; otherwise the app still answers.
  door =
    path:
    if config.fleet.daedalus.privateWeb then
      "https://${config.fleet.webApps.daedalus.hostname}${path}"
    else
      "http://app-daedalus:3000${path}";
  containers = [
    "podman-app-daedalus.service"
    "podman-litellm.service"
  ];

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
  config = lib.mkIf (config.fleet.modules.litellm.enable && config.fleet.modules.daedalus.enable) {
    # 6.9.4: the controller accepts this token as `gateway` once it holds the
    # MCP tokens (stacks/daedalus/mcp-tokens.nix).
    fleet.daedalus.mcpTokens.gatewayTokenFile = tokenFile;

    fleet.services.connectors.Daedalus = {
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
    # separate, read-only set of tools (app/src/host/mcp/league.ts in the
    # engine), so the connector that holds it can change nothing on the box.
    fleet.services.connectors.League = {
      url = door "/mcp/league";
      authType = "bearer_token";
      authValue = "os.environ/MCP_GATEWAY_TOKEN";
      description = "League of Legends: the live game, the shop's sums, champion select and past games, read from the player's own client";
      logoUrl = "https://cdn.jsdelivr.net/gh/homarr-labs/dashboard-icons/png/league-of-legends.png";
      exposeRemotely = true;
    };

    # The same for Age of Empires II (app/src/host/mcp/aoe.ts): read from the
    # recording the game writes on the player's own machine.
    fleet.services.connectors.AgeOfEmpires = {
      url = door "/mcp/aoe";
      authType = "bearer_token";
      authValue = "os.environ/MCP_GATEWAY_TOKEN";
      description = "Age of Empires II: the game being played (ages, armies, economy, alerts) and past games, read from the player's own recordings";
      logoUrl = "https://cdn.jsdelivr.net/gh/daedalus-sh/daedalus@main/app/public/icon-age-of-empires.svg";
      exposeRemotely = true;
    };

    fleet.dashboard.litellm.envFiles = [ tokenFile ];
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
