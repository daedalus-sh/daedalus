# The plan (nix/lib/plan): the resolver's document is the one the Rust reader
# is tested on (plan.json, agent/plan/src/document.rs), what a runner does not
# support is refused by path, and a built host follows its plan alone.
{ pkgs, host }:
let
  inherit (pkgs) lib;
  reader = import ../lib/manifest { inherit lib; };
  check = import ../lib/plan/check.nix { inherit lib; };
  nixos = import ../lib/plan/nixos.nix { inherit lib; };
  entry =
    id:
    let
      m = reader.load (../modules + "/${id}");
    in
    import ../lib/plan/resolve.nix { inherit lib; } m {
      image =
        run:
        "${
          m.components.${m.runs.${run}.component}.repository
        }:1.0@sha256:${lib.concatStrings (lib.replicate 64 "0")}";
      folder = name: "/srv/${id}/${name}";
      setting = name: m.settings.${name}.default;
      entered = _: true;
      commit = _: {
        rev = lib.concatStrings (lib.replicate 40 "0");
        hash = lib.fakeHash;
      };
      fact = name: "a ${name}";
      service = other: (reader.load (../modules + "/${other}")).services.web;
      url = path: "https://${id}.example.org${lib.optionalString (path != "/") path}";
    };
  document = {
    version = 1;
    machine = "box";
    apps = lib.genAttrs [
      "calibre-web"
      "cleanuparr"
      "grocy"
      "healthchecks"
      "janitorr"
      "metube"
      "myspeed"
      "n8n"
      "recyclarr"
      "ryot"
      "seerr"
      "stirling-pdf"
    ] entry;
  };
  fails = value: !(builtins.tryEval (builtins.deepSeq value true)).success;
  with' = change: lib.recursiveUpdate document { apps.metube = change; };
  # What no manifest word asks for yet, rendered.
  rendered =
    nixos.render
      {
        mkRootlessContainer = x: x;
        mkDotenvSecret = file: { inherit file; };
        inherit pkgs;
        mkSecretRender = x: x;
        database = "/state/db.env";
        mailPassword = "/run/secrets/mail";
        attached = _: [ ];
        secretPath = name: "/run/secrets/${name}";
        machineState = "/state";
        baseDomain = "example.org";
        clientLogo = _: null;
        operator = {
          user = "op";
          group = "op";
        };
        peer = _: _: "http://10.0.0.2:80";
        vault = "/vault";
        asset = _: /no/such/icon;
        subnet = _: wanted: wanted;
      }
      "metube"
      (
        lib.recursiveUpdate document.apps.metube {
          secrets.env.source = "entered";
          runs.metube = {
            secrets = [ "env" ];
            limits = {
              memoryMb = 512;
              swapMb = 512;
              cpus = 2;
              pids = 256;
            };
          };
        }
      );
  container = rendered.virtualisation.oci-containers.containers.metube;
  # A runner that cannot tell an app who passed the gate: it refuses Grocy
  # and takes the others.
  plain = {
    name = "plain";
    supports = nixos.supports // {
      signIn = lib.remove "as" nixos.supports.signIn;
    };
  };
  # A real host, with one entry of its plan changed.
  changed =
    change:
    (host.extendModules {
      modules = [
        (
          { config, ... }:
          {
            fleet.planned.metube = lib.mkForce (lib.recursiveUpdate (entry "metube") change);
          }
        )
      ];
    }).config;
  image = c: c.virtualisation.oci-containers.containers.metube.image;
in
assert
  document == lib.importJSON ./plan.json
  || throw "nix/tests/plan.json is not what the resolver writes: ${builtins.toJSON document}";
assert check nixos document == document;
assert fails (check nixos (document // { version = 2; }));
assert fails (check nixos (document // { extra = true; }));
assert lib.all (c: fails (check nixos (with' c))) [
  { devices = [ ]; }
  { runs.metube.devices = [ "/dev/dri" ]; }
  { runs.metube.limits.gpus = 1; }
  { addresses.web.udp = true; }
  { addresses.web.metrics.token = "x"; }
  { folders.downloads.quota = 1; }
  { native.unknown = "x"; }
];
assert fails (check plain document);
assert check plain (document // { apps = { inherit (document.apps) metube; }; }) != null;
assert container.environmentFiles.content == [ "/run/secrets/metube-env" ];
assert rendered.sops.secrets.metube-env.file == "/vault/metube/env.sops";
assert
  container.extraOptions == [
    "--memory=512m"
    "--memory-swap=512m"
    "--cpus=2"
    "--pids-limit=256"
  ];
# NixOS builds from the document, and stops at one it cannot carry out.
assert
  image (changed {
    runs.metube.image = "example.org/other:1";
  }) == "example.org/other:1";
assert fails (
  image (changed {
    runs.metube.devices = [ "/dev/dri" ];
  })
);
assert fails (changed { runs.metube.devices = [ "/dev/dri" ]; }).system.build.toplevel.drvPath;
pkgs.writeText "plan" "ok"
