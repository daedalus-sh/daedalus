{ pkgs }:
let
  ingress = import ../modules/cloudflared/ingress.nix;
  service = "http://traefik:8888";
  direct = {
    hostname = "direct.example.org";
    service = "https://origin";
  };
  one = {
    a = {
      hostname = "a.example.org";
      inherit service;
    };
  };
  two = one // {
    b = {
      hostname = "b.example.org";
      inherit service;
    };
  };
  render =
    routes:
    ingress {
      inherit routes;
      proxyIngress = true;
      traefikEnabled = true;
    };
  deny = {
    service = "http_status:404";
  };
in
assert render one == [ { inherit service; } ];
assert render two == render one && render { } == render one;
assert !(builtins.tryEval (render (one // { inherit direct; }))).success;
assert
  !(builtins.tryEval (ingress {
    routes = one;
    proxyIngress = true;
    traefikEnabled = false;
  })).success;
assert
  ingress {
    routes = one // {
      inherit direct;
    };
    proxyIngress = false;
    traefikEnabled = false;
  } == [
    one.a
    direct
    deny
  ];
pkgs.runCommand "tunnel-ingress" { } "touch $out"
