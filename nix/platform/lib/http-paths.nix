# Only trusted modules declare path exceptions. Site reach switches must
# not copy a home exception to the tunnel or publish a whole hostname.
{ lib }:
name: spec:
let
  home = spec.reach == "home";
  router =
    id: r:
    let
      prefixRules = map (p: "PathPrefix(`${p}`)") r.prefixes;
      matcher =
        if (r.path != null) == (r.prefixes != [ ]) then
          throw "httpPaths.${name}.${id}: choose one exact path or nonempty prefix list"
        else if r.path != null then
          "Path(`${r.path}`)"
        else if lib.length prefixRules == 1 then
          builtins.head prefixRules
        else
          "(" + lib.concatStringsSep " || " prefixRules + ")";
    in
    {
      inherit (r) service;
      entryPoints = [ (if home then "websecure" else "cfweb") ];
      rule =
        "Host(`${spec.hostname}`) && "
        + matcher
        + lib.optionalString (r.method != null) " && Method(`${r.method}`)";
    }
    // lib.optionalAttrs home {
      priority = 10000;
      tls.options = "tls-opts@file";
    }
    // lib.optionalAttrs (r.middlewares != [ ]) { inherit (r) middlewares; };
  local = lib.filter (r: r.url != null) (lib.attrValues spec.routes);
  services = builtins.listToAttrs (
    map (
      r:
      lib.nameValuePair r.service {
        loadBalancer.servers = [ { inherit (r) url; } ];
      }
    ) local
  );
in
if spec.routes == { } || lib.length local != lib.length (lib.attrNames services) then
  throw "httpPaths.${name}: empty routes or duplicate service definition"
else
  builtins.toJSON {
    http = {
      routers = lib.mapAttrs router spec.routes;
    }
    // lib.optionalAttrs (services != { }) { inherit services; }
    // lib.optionalAttrs (spec.middlewareDefinitions != { }) {
      middlewares = spec.middlewareDefinitions;
    };
  }
