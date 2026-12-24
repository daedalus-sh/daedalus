# Each integration's tools have a key of their own on the gateway: the
# server's, which may change the box, reaches `/mcp` alone.
{ host }:
let
  inherit (host) lib;
  c = host.config;
  connectors = c.fleet.services.connectors;
  games = lib.filterAttrs (_: m: lib.hasInfix "/mcp/" m.url) (
    lib.filterAttrs (_: m: lib.hasInfix c.fleet.webApps.daedalus.hostname m.url) connectors
  );
  keys = lib.mapAttrsToList (_: m: m.authValue) games;
  files = c.fleet.daedalus.mcpTokens.groupTokenFiles;
  given = c.virtualisation.oci-containers.containers.litellm.environmentFiles;
in
assert games != { } || throw "no integration's tools are on the gateway";
assert
  !(lib.elem connectors.Daedalus.authValue keys)
  || throw "an integration's tools use the server's key";
assert lib.allUnique keys || throw "two integrations share a key";
assert lib.length (lib.attrNames files) == lib.length keys || throw "a key without its file";
assert lib.all (f: lib.elem f given) (lib.attrValues files) || throw "the gateway lacks a key";
assert
  builtins.fromJSON c.systemd.services.daedalus-controller.environment.DAEDALUS_MCP_GROUP_TOKEN_FILES
  == files
  || throw "the controller reads other files";
true
