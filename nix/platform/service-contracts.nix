# Typed contributions. Providers own rendering and grants remain site policy.
{ lib, config, ... }:
let
  inherit (lib) types mkOption;
  list = mkOption {
    type = types.listOf types.str;
    default = [ ];
  };
  optional =
    type:
    mkOption {
      type = types.nullOr type;
      default = null;
    };
  field = type: mkOption { inherit type; };
  flag =
    default:
    mkOption {
      type = types.bool;
      inherit default;
    };
  output =
    default:
    mkOption {
      type = types.str;
      readOnly = true;
      inherit default;
    };
  registry =
    options:
    mkOption {
      type = types.attrsOf (types.submodule options);
      default = { };
    };
in
{
  options.fleet.services = {
    # A listener belongs to an exit. Only explicitly listed readers get links.
    exitListeners = mkOption {
      default = { };
      type = types.attrsOf (
        types.listOf (
          types.submodule {
            options = {
              name = field types.str;
              port = field types.port;
              readers = mkOption {
                type = types.listOf (types.strMatching "[a-z0-9][a-z0-9-]*");
                default = [ ];
              };
              ui = flag true;
              healthPath = optional types.str;
              authBypassRule = optional types.str;
              healthHeaders = optional (types.attrsOf types.str);
              authGroups = optional (types.listOf types.str);
            };
          }
        )
      );
    };
    gatewayClients = registry (
      { name, ... }: {
        options = {
          models = list;
          mcpServers = list;
          searchTools = list;
          consumers = list;
          consumerEnv = list;
          mcpToolPermissions = mkOption {
            type = types.attrsOf (types.listOf types.str);
            default = { };
          };
          # A role for the key's user: a reader that must see the whole gateway
          # (its ledger, its key list) and change nothing.
          role = optional (types.enum [ "proxy_admin_viewer" ]);
          # The routes the key may call, as LiteLLM's key-level `allowed_routes`:
          # a path (itself and anything under it), a `*` pattern, or a route
          # group (`info_routes`, `llm_api_routes`, …). Enforced for every
          # role, before it. Empty: no route restriction, what the role and
          # `models` allow.
          allowedRoutes = mkOption {
            type = types.listOf (types.strMatching "/[^[:space:]]*|[a-z_]+_routes");
            default = [ ];
          };
          # Existing delivery names are part of the installed provider's ABI.
          secretsFile = output "${config.fleet.stateRoot}/ai/litellm/secrets/virtual-keys.env";
          envVar = output "LITELLM_KEY_${lib.toUpper (lib.replaceStrings [ "-" ] [ "_" ] name)}";
          envFile = output "/run/litellm-keys/${name}-env";
        };
      }
    );
    connectors = registry {
      options = {
        url = field types.str;
        transport = mkOption {
          type = types.str;
          default = "http";
        };
        description = field types.str;
        authType = optional types.str;
        authValue = optional types.str;
        logoUrl = optional types.str;
        exposeRemotely = flag false;
      };
    };
  };
}
