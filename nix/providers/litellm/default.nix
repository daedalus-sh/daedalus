# The caller binds model configuration, credentials, publication and grants.
# The same provider can serve a gateway with no sign-in UI or database.
{ pkgs, mkRootlessContainer }:
{
  image,
  settings,
  connectors ? "",
  environmentFiles ? [ ],
  environment ? { },
  port ? 4000,
}:
assert builtins.isInt port && port > 0 && port <= 65535;
let
  configFile = pkgs.writeText "litellm-config.yaml" (settings + connectors);
in
mkRootlessContainer {
  inherit image environmentFiles;
  volumes = [ "${configFile}:/app/config.yaml:ro" ];
  cmd = [
    "--config"
    "/app/config.yaml"
    "--port"
    (toString port)
  ];
  environment = {
    LITELLM_OFFLINE_MODE = "true";
  }
  // environment;
}
