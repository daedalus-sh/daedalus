# daedalus's MCP tools, and those of each integration that is on, through the
# gateway.
#
# The controller serves them at /mcp and /mcp/<id>, each behind its own
# scoped token (the app stopped serving MCP in 6.9.5). This puts them
# on the gateway as well, so a claude.ai connector reaches them the way it
# reaches every other published server: a sign-in at the edge
# (`fleet.modules.litellm.edge`), then the `claude` virtual key, then this
# token, which neither of those two ever shows a client.
#
# The server's token is write-scoped, so a signed-in connector can do what the
# MCP write tools do, recorded as `mcp:gateway`. An integration's token opens
# that integration's tools and nothing else: one whose tools only read changes
# nothing, and one that saves something of its own is recorded as
# `mcp/<id>:gateway`. A virtual key reaches no MCP server
# unless granted (mcp.nix), so Open WebUI and the apps' keys do not get it.
#
# The box's own Claude Code sessions keep using /mcp directly, on the LAN.
#
# Rotate by deleting a file, then restarting daedalus-mcp-token and
# podman-litellm: the gateway reads env files only at start, and the
# controller reads the file on each call.

{
  config,
  lib,
  pkgs,
  ...
}:

let
  names = import ../../lib/names.nix;
  tokenFile = "${config.fleet.machineState}/litellm/daedalus-mcp.env";
  groupFile = id: "${config.fleet.machineState}/litellm/daedalus-mcp-${id}.env";
  # As the controller spells it (agent/src/service/web/mcp/gate.rs).
  groupVar = id: "MCP_${lib.toUpper (lib.replaceStrings [ "-" ] [ "_" ] id)}_TOKEN";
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
      authValue = "os.environ/${groupVar id}";
      inherit (m.tools) description;
      logoUrl = "https://cdn.jsdelivr.net/gh/${names.repo}@main/ui/public/${m.icon}";
      exposeRemotely = true;
    }
  ) declared;

  groupFiles = lib.mapAttrs (id: _: groupFile id) declared;

  mint =
    { file, var }:
    pkgs.writeShellApplication {
      name = "daedalus-mcp-token";
      runtimeInputs = [
        pkgs.coreutils
        pkgs.openssl
      ];
      text = ''
        FILE=${lib.escapeShellArg file}
        OWNER=${lib.escapeShellArg config.fleet.appsUser.user}
        GROUP=${lib.escapeShellArg config.fleet.appsUser.group}
        MODE=${config.fleet.appsUser.shared.mode}
        VAR=${var}
        PREFIX=dmcp
        ${builtins.readFile ./assets/mcp-token.sh}
      '';
    };
in
{
  config = lib.mkIf on {
    # The controller accepts these tokens as `gateway`, each at its own address
    # (stacks/daedalus/mcp-tokens.nix).
    fleet.daedalus.mcpTokens = {
      gatewayTokenFile = tokenFile;
      groupTokenFiles = groupFiles;
    };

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
    };

    # Only the gateway and the controller read them: the apps' files, which the
    # controller reads through their group.
    fleet.statePaths = lib.mkIf config.fleet.appsUser.separate {
      ${dirOf tokenFile}.mode = config.fleet.appsUser.shared.dirMode;
    };
    virtualisation.oci-containers.containers.litellm.environmentFiles = [
      tokenFile
    ]
    ++ lib.attrValues groupFiles;

    systemd.services.daedalus-mcp-token = {
      description = "Generate the tokens the gateway presents at daedalus's /mcp";
      before = containers;
      wantedBy = containers ++ [ "multi-user.target" ];
      after = [ "local-fs.target" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = map (t: lib.getExe (mint t)) (
          [
            {
              file = tokenFile;
              var = "MCP_GATEWAY_TOKEN";
            }
          ]
          ++ lib.mapAttrsToList (id: file: {
            inherit file;
            var = groupVar id;
          }) groupFiles
        );
      };
    };
  };
}
