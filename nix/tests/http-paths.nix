{ pkgs }:
let
  render = import ../platform/lib/http-paths.nix { inherit (pkgs) lib; } "fixture";
  route = {
    path = "/hook";
    prefixes = [ ];
    method = "POST";
    service = "app";
    url = null;
    middlewares = [
      "first"
      "second"
    ];
  };
  spec = {
    hostname = "app.example.org";
    reach = "publicOnly";
    middlewareDefinitions = { };
    routes.test = route;
  };
  read = s: (builtins.fromJSON (render s)).http;
  public = read spec;
  home = read (
    spec
    // {
      reach = "home";
      routes.test = route // {
        path = null;
        prefixes = [
          "/a/"
          "/b/"
        ];
        method = null;
        url = "http://app:8000";
      };
    }
  );
  rejects = r: !(builtins.tryEval (render (spec // { routes.test = r; }))).success;
in
assert
  public.routers.test == {
    entryPoints = [ "cfweb" ];
    rule = "Host(`app.example.org`) && Path(`/hook`) && Method(`POST`)";
    inherit (route) middlewares service;
  };
assert !(public ? services);
assert
  home.routers.test.rule == "Host(`app.example.org`) && (PathPrefix(`/a/`) || PathPrefix(`/b/`))";
assert home.routers.test.entryPoints == [ "websecure" ];
assert home.routers.test.tls.options == "tls-opts@file" && home.routers.test.priority == 10000;
assert home.services.app.loadBalancer.servers == [ { url = "http://app:8000"; } ];
assert rejects (route // { path = null; });
assert rejects (route // { prefixes = [ "/also/" ]; });
pkgs.runCommand "http-paths" { } "touch $out"
