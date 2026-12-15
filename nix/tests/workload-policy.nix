{ pkgs, host }:
let
  inherit (pkgs) lib;
  proxy =
    kind: selected:
    import ../platform/lib/forward-proxy.nix {
      inherit selected;
      cfg = {
        workloadPolicies.public = { inherit kind; };
        forwardProxyPeers.public = [ "relay" ];
        networkPlan.public.peers.relay.address = {
          host = "proxy";
          port = 3128;
          protocol = "tcp";
        };
      };
    } "public";
  rejected = env: !(builtins.tryEval env.HTTP_PROXY).success;
  fixture =
    (host.extendModules {
      modules = [
        ({ mkRootlessContainer, ... }: {
          fleet.workloadPolicies = {
            offline = {
              kind = "none";
              uid = 101;
            };
            client = {
              kind = "allow";
              uid = 102;
              destinations.api = {
                address = "192.0.2.1";
                port = 443;
              };
            };
            public.kind = "direct";
          };
          fleet.networkRuns = lib.genAttrs [ "offline" "client" "public" ] (_: {
            attachments = [ ];
          });
          virtualisation.oci-containers.containers =
            lib.mapAttrs (_: args: mkRootlessContainer ({ image = "example.org/test:fixture"; } // args))
              {
                offline = {
                  user = "101";
                  join = "policy-offline";
                };
                client = {
                  user = "102";
                  join = "policy-client";
                };
                public = { };
              };
        })
      ];
    }).config;
  check =
    id:
    let
      svc = fixture.systemd.services;
      owner = "podman-policy-${id}";
    in
    builtins.elem "${owner}.service" svc."podman-${id}".bindsTo
    && svc.${owner}.serviceConfig.ExecStartPost != [ ]
    &&
      builtins.elem "--cap-drop=ALL"
        fixture.virtualisation.oci-containers.containers.${id}.extraOptions;
in
assert lib.all (x: x.assertion || throw x.message) fixture.assertions;
assert (proxy "direct" { } "relay").HTTPS_PROXY == "http://proxy:3128";
assert rejected (proxy "direct" { } "unknown");
assert rejected (proxy "allow" { } "relay");
assert rejected (proxy "direct" { proxy = "relay"; } "relay");
assert check "offline" && check "client";
assert
  map (id: fixture.fleet.networkPlan.${id}.outbound.kind) [
    "public"
    "client"
    "offline"
  ] == [
    "direct"
    "allow"
    "none"
  ];
pkgs.runCommand "workload-policy" { } "touch $out"
