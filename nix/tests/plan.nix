# The plan (nix/lib/plan): what a runner does not support is refused by path,
# and a built host follows its plan alone. The document is the one the
# resolver writes for the catalog and the Rust reader takes (agent/plan).
{ pkgs, host }:
let
  inherit (pkgs) lib;
  check = import ../lib/plan/check.nix { inherit lib; };
  nixos = import ../lib/plan/nixos.nix { inherit lib; };
  document = lib.importJSON ./plan.json;
  # The cases the other computers' reader takes too (agent/plan/src/places.rs).
  places = lib.importJSON ./places.json;
  placeOf = import ../lib/plan/places.nix { inherit lib; } { inherit (places) root places; };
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
        clientLogo = _: null;
        placeOf = _: name: _: { path = "/srv/${name}"; };
        peer = _: to: {
          host = to.run;
          inherit (to) port;
        };
        proxy = bridge: "the network of ${bridge}";
        vault = "/vault";
        asset = _: /no/such/icon;
        subnet = _: wanted: wanted;
        front = { };
      }
      "metube"
      (
        lib.recursiveUpdate document.apps.metube {
          secrets.env = {
            source = "entered";
            variable = "KEY";
          };
          runs.metube = {
            environment = {
              AT = [
                "a "
                {
                  peer = {
                    run = "radarr";
                    port = 7878;
                    gives = "url";
                  };
                }
                "/x"
              ];
              FROM = [ { home = "proxy"; } ];
              KEYED = [
                "x"
                { secret = "env"; }
              ];
            };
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
  # A real host, with one more module.
  changed = module: (host.extendModules { modules = [ module ]; }).config;
  image = c: c.virtualisation.oci-containers.containers.metube.image;
  # MeTube's folder: another app's, a person's, on a disk of its own.
  lent = changed {
    fleet.places.metube.downloads = {
      owner = "tv";
      at = "/tank/films/videos";
    };
  };
  persons = changed {
    fleet.places.metube.downloads = {
      owner = "person:alice";
      at = "/mnt/films";
      disk = "0b1c-22";
    };
  };
  whoOf = c: c.fleet.plans.${c.networking.hostName}.apps.metube.route.who or "devices";
  rows = import ../lib/plan/rows.nix { inherit lib; } host.config;
  volumes = c: c.virtualisation.oci-containers.containers.metube.volumes;
  start = c: c.systemd.services.podman-metube;
  stops = module: fails (changed module).system.build.toplevel.drvPath;
  other = "example.org/other:1@sha256:${lib.concatStrings (lib.replicate 64 "0")}";
in
assert check nixos document == document;
assert fails (check nixos (document // { version = 1; }));
assert fails (check nixos (document // { version = 4; }));
assert fails (check nixos (document // { extra = true; }));
assert lib.all (c: fails (check nixos (with' c))) [
  { devices = [ ]; }
  { runs.metube.devices = [ "/dev/dri" ]; }
  { runs.metube.limits.gpus = 1; }
  { addresses.web.udp = true; }
  { addresses.web.metrics.token = "x"; }
  { folders.downloads.quota = 1; }
  { native.unknown = "x"; }
  # A value: a text, or pieces it knows, each one thing.
  { runs.metube.environment.A = [ { person = "x"; } ]; }
  {
    runs.metube.environment.A = [
      {
        secret = "x";
        home = "proxy";
      }
    ];
  }
  { runs.metube.environment.A = [ { peer.path = "/x"; } ]; }
  { files.x.text = [ [ "x" ] ]; }
];
assert fails (check plain document);
assert check plain (document // { apps = { inherit (document.apps) metube; }; }) != null;
assert
  container.environmentFiles.content == [
    "/run/secrets/metube-env"
    "/run/metube/values/env"
  ];
# Each piece is what it is here; one with a secret in it is not in the store.
assert
  removeAttrs container.environment (lib.attrNames document.apps.metube.runs.metube.environment) == {
    AT = "a http://radarr:7878/x";
    FROM = "the network of traefik";
  };
# A sealed file that a value is made of starts the app again when it changes.
assert rendered.sops.secrets.metube-env.restartUnits == [ "podman-metube.service" ];
assert rendered.sops.secrets.metube-env.file == "/vault/metube/env.sops";
assert
  container.extraOptions == [
    "--memory=512m"
    "--memory-swap=512m"
    "--cpus=2"
    "--pids-limit=256"
    "--shm-size=1g"
    "--stop-timeout=30"
  ];
# NixOS builds what the plan says, and stops where there is none or where the
# app would answer at another address than the plan's.
assert !stops { };
assert
  image (changed {
    fleet.images.metube = lib.mkForce other;
  }) == other;
assert stops {
  fleet.planned.metube = lib.mkForce {
    settings.colour = "red";
    entered = [ ];
  };
};
# A folder is where it was recorded or in the Daedalus folder.
assert lib.all (
  c:
  let
    found = builtins.tryEval (
      builtins.deepSeq (placeOf c.app c.name c.folder) (placeOf c.app c.name c.folder)
    );
  in
  if c ? path then
    found.value == {
      inherit (c) path;
      disk = c.disk or null;
    }
  else
    !found.success
) places.cases;
assert
  lib.head (volumes host.config) == "${host.config.fleet.stateRoot}/apps/metube/downloads:/downloads";
assert host.config.fleet.statePaths ? "${host.config.fleet.stateRoot}/apps/metube/downloads";
assert lib.head (volumes lent) == "/tank/films/videos:/downloads";
assert !(lent.fleet.statePaths ? "/tank/films/videos");
# A person's folder is mounted, never made; its disk is looked for first, for
# as long as it takes, and nothing else waits for it.
assert lib.head (volumes persons) == "/mnt/films:/downloads";
assert !(persons.fleet.statePaths ? "/mnt/films");
assert lib.hasInfix "metube-disks-are-here" (start persons).preStart;
assert (start persons).unitConfig.WantsMountsFor == [ "/mnt/films" ];
assert !(lib.elem "/mnt/films" (lib.toList ((start persons).unitConfig.RequiresMountsFor or [ ])));
assert (start persons).unitConfig.StartLimitIntervalSec == 0;
assert !((start lent).unitConfig ? WantsMountsFor);
assert stops { fleet.places.metube.films.at = "/tank/films"; };
assert stops { fleet.places.metube.downloads.owner = "person:alice"; };
# Required or not: without mail Ryot runs and says so, without its database it
# is not built.
assert
  let
    c = changed { fleet.mail.smtpHost = lib.mkForce ""; };
    ryot = c.virtualisation.oci-containers.containers.ryot.environment;
  in
  lib.elem "Ryot runs without mail. It cannot send reminders by mail." c.warnings
  && !(ryot ? SERVER_SMTP_SERVER)
  && ryot ? FRONTEND_URL
  && !(c.systemd.services ? ryot-smtp-env)
  && !lib.any (lib.hasInfix "runs without") host.config.warnings;
assert stops { fleet.modules.app-db.enable = lib.mkForce false; };
assert stops { fleet.webApps.metube.hostname = lib.mkForce "elsewhere.example.org"; };
# Who can open an app is what the site chose, and starts as its own devices.
# Two apps at one name are no plan.
assert whoOf host.config == "devices";
assert
  whoOf (changed {
    fleet.networkLedger = lib.mkForce (
      builtins.toFile "network.json" (
        builtins.toJSON (
          lib.recursiveUpdate (lib.importJSON host.config.fleet.networkLedger) {
            overrides.http.metube.reach = "public";
          }
        )
      )
    );
  }) == "invited";
assert fails (
  rows.addresses (
    map rows.toAddress [
      {
        name = "films.example.org";
        app = "metube";
      }
      {
        name = "films.example.org";
        app = "ryot";
      }
    ]
  )
);
# The rows the control plane reads: every name leads to something with a home.
assert
  let
    homes = host.config.fleet.export.domains.homes.data;
  in
  homes.homes.metube == {
    home = host.config.networking.hostName;
    number = 1;
  }
  && homes.addresses."metube.${host.config.fleet.baseDomain}".app == "metube"
  && lib.all (a: homes.homes ? ${a.app} && homes.homes ? "door/${a.door}") (
    lib.attrValues homes.addresses
  );
# What puts an app on another computer: its files, its settings and where its
# data is here. One that is not data alone has no settings, and says why.
assert
  let
    inherit (host.config.fleet.export.domains.placing.data) apps computer images;
  in
  computer == host.config.networking.hostName
  && images ? memos-database
  && apps.memos.enabled
  && lib.length apps.memos.folders == 2
  && apps.memos.settings.authGroups == [ "admins" ]
  && apps.memos.manifest.secrets.database.source == "generated"
  && !(apps.immich ? settings);
pkgs.writeText "plan" "ok"
