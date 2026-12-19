{ lib }:
let
  eval =
    modules:
    (lib.evalModules {
      modules = [
        ../platform/service-contracts.nix
        {
          options.fleet.stateRoot = lib.mkOption {
            type = lib.types.str;
            default = "/state";
          };
        }
      ]
      ++ modules;
    }).config.fleet.services;
  one = alias: {
    fleet.services = {
      connectors.${alias} = {
        url = "http://${alias}:8080/mcp";
        description = "sample";
      };
      gatewayClients.${alias}.mcpServers = [ alias ];
      exitListeners.first = [
        {
          name = alias;
          port = if alias == "first" then 80 else 81;
        }
      ];
    };
  };
  both = eval [
    (one "first")
    (one "other")
  ];
  removed = eval [ (one "first") ];
in
assert (eval [ ]).connectors == { };
assert
  builtins.attrNames both.connectors == [
    "first"
    "other"
  ];
assert !both.connectors.other.exposeRemotely;
assert both.gatewayClients.first.models == [ ];
assert both.gatewayClients.other.mcpServers == [ "other" ];
assert both.gatewayClients.first.allowedRoutes == [ ];
assert
  (eval [ { fleet.services.gatewayClients.reader.allowedRoutes = [ "/model/info" ]; } ])
  .gatewayClients.reader.allowedRoutes == [ "/model/info" ];
assert
  (eval [ { fleet.services.gatewayClients.reader.allowedRoutes = [ "info_routes" ]; } ])
  .gatewayClients.reader.allowedRoutes == [ "info_routes" ];
assert
  !(builtins.tryEval (
    builtins.deepSeq
      (eval [
        { fleet.services.gatewayClients.reader.allowedRoutes = [ "model/info" ]; }
      ]).gatewayClients.reader.allowedRoutes
      true
  )).success;
assert builtins.length both.exitListeners.first == 2;
assert !(removed.connectors ? other) && !(removed.gatewayClients ? other);
assert builtins.length removed.exitListeners.first == 1;
assert
  !(builtins.tryEval (
    builtins.deepSeq (eval [
      (one "first")
      { fleet.services.connectors.first.url = "conflict"; }
    ]) true
  )).success;
true
