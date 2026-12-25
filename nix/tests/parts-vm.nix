# An app of three parts (./parts/modules/board) really run, both ways a
# computer runs apps, each in a VM of its own:
#
#   nixos  the host's own units, word for word as the test host has them;
#   agent  the agent's rootless podman (agent/src/node/containers/), on a plan
#          given to it by root.
#
# The same is asked of both: the parts start in order and once each is ready;
# they reach each other by name and no other app reaches them; each one killed
# comes back alone; the power cut while they start leaves a whole app; an
# update whose part never answers goes back whole with the data kept; and the
# app removed leaves nothing but its data.
#
# Not flake checks (no VM builds in CI). Run them by hand, side by side:
# `nix build --no-link .#vmtest-parts-nixos .#vmtest-parts-agent -L`.
{
  pkgs,
  host,
  discover,
  agent,
}:
let
  inherit (pkgs) lib;
  images = import ./parts-vm-image.nix { inherit pkgs; };
  found = discover [ ./parts/modules ];
  board = found.catalog.board.manifest;
  silent.runs.database.arguments = [ "silent" ];

  # ── NixOS ────────────────────────────────────────────────────────────────
  hostWith =
    front: changes:
    (host.extendModules {
      modules = found.imports ++ [
        {
          fleet = {
            moduleDefinitions.board = lib.recursiveUpdate board changes;
            modules.board.enable = true;
            front.apps = front;
            images = {
              board = images.plain.reference;
              board-quick = images.plain.reference;
              board-rows = images.own.reference;
            };
          };
        }
      ];
    }).config;
  good = hostWith { } { };
  moved = hostWith { board = 18100; } { };
  unitsOf =
    c: names:
    lib.genAttrs (map (n: "${n}.service") names) (n: {
      inherit (c.systemd.units.${n}) text wantedBy;
    });
  parts = [
    "podman-board"
    "podman-board-cache"
    "podman-board-database"
    "board-cache-ready"
    "board-database-ready"
    "podman-network-parts-board-net"
  ];
  user = good.fleet.operator.user;
  places = map (v: lib.head (lib.splitString ":" v)) (
    lib.concatMap (n: good.virtualisation.oci-containers.containers.${n}.volumes) [
      "board-cache"
      "board-database"
    ]
  );

  # Whose containers they are, and their folders.
  hostUser = {
    users.users.${user} = {
      isNormalUser = true;
      inherit (good.fleet.operator) uid;
      linger = true;
      autoSubUidGidRange = true;
    };
    systemd.services.state-paths = {
      wantedBy = [ "multi-user.target" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        User = user;
        ExecStart = "${pkgs.coreutils}/bin/mkdir -p ${lib.escapeShellArgs places}";
      };
    };
  };

  # ── NixOS, the page opened through the agent's own front ──────────────────
  movedUnits = [
    "podman-rootless-ready"
    "podman-network-traefik-net"
    "daedalus-front-guard"
  ]
  ++ parts;

  # ── the agent ────────────────────────────────────────────────────────────
  run =
    image: more:
    {
      image = image.reference;
      environment = { };
      mounts = [ ];
    }
    // more;
  app = argument: {
    name = "Board";
    icon = "x";
    folders.rows = {
      kind = "state";
      owner = "board";
      user = 70;
    };
    runs = {
      board = run images.plain {
        environment = {
          ROWS = "http://board-database:5432";
          QUICK = "http://board-cache:6379";
        };
        inherit (board.runs.board) arguments dependsOn;
      };
      cache = run images.plain {
        inherit (board.runs.cache) arguments ready stopSeconds;
      };
      database = run images.own {
        inherit (board.runs.database) ready stopSeconds;
        arguments = [ argument ];
        mounts = [
          {
            folder = "rows";
            target = "/data";
          }
        ];
      };
    };
    addresses.web = {
      run = "board";
      port = 8080;
      health = "/";
    };
    route = {
      address = "web";
      name = "board.localhost";
    };
  };
  other = {
    name = "Other";
    icon = "x";
    folders = { };
    runs.other = run images.plain { arguments = [ "silent" ]; };
    addresses = { };
  };
  plan =
    name: apps:
    pkgs.writeText "${name}.json" (
      builtins.toJSON {
        version = 3;
        machine = "desk";
        timezone = "Europe/Lisbon";
        homes = lib.mapAttrs (_: _: 1) apps;
        inherit apps;
      }
    );

  # Python in files of its own, after its constants.
  script =
    file: constants:
    "import shlex\n"
    + lib.concatStrings (lib.mapAttrsToList (k: v: "${k} = ${builtins.toJSON v}\n") constants)
    + builtins.readFile ./parts-vm.py
    + builtins.readFile file;
in
{
  nixos = pkgs.testers.runNixOSTest {
    name = "parts-nixos";
    skipTypeCheck = true;
    skipLint = true;
    nodes.machine =
      { config, ... }:
      {
        imports = [
          images.machine
          hostUser
        ];
        options.running = lib.mkOption {
          type = lib.types.raw;
          default = good;
          description = "The host whose units these are; null when it has no such app.";
        };
        config = {
          systemd.units =
            unitsOf good [
              "podman-rootless-ready"
              "podman-network-traefik-net"
            ]
            // lib.optionalAttrs (config.running != null) (unitsOf config.running parts);
          specialisation = {
            never.configuration.running = lib.mkForce (hostWith { } silent);
            gone.configuration.running = lib.mkForce null;
          };
        };
      };
    testScript = script ./parts-vm-nixos.py {
      USER = user;
      IMAGE = images.plain.reference;
      ROWS = lib.findFirst (lib.hasSuffix "/rows") (throw "no rows") places;
    };
  };

  front = pkgs.testers.runNixOSTest {
    name = "front";
    skipTypeCheck = true;
    skipLint = true;
    nodes.machine = {
      imports = [
        images.machine
        hostUser
      ];
      systemd.units = unitsOf moved movedUnits;
      environment.systemPackages = [ pkgs.curl ];
    };
    testScript = script ./front-vm.py {
      USER = user;
      IMAGE = images.plain.reference;
    };
  };

  agent = pkgs.testers.runNixOSTest {
    name = "parts-agent";
    skipTypeCheck = true;
    skipLint = true;
    nodes.machine = {
      imports = [ images.machine ];
      environment.systemPackages = [
        agent
        pkgs.curl
      ];
      # The agent finds its tools where a plain Linux has them, and so does
      # what it starts for the apps' user.
      systemd.tmpfiles.rules =
        map (t: "L+ /usr/bin/${t} - - - - /run/current-system/sw/bin/${t}") [
          "bash"
          "chown"
          "mkdir"
          "nsenter"
          "setpriv"
          "test"
          "timeout"
        ]
        # The file its installer writes; empty is every default.
        ++ [
          "d /var/lib/daedalus-agent 0755 root root -"
          "f /var/lib/daedalus-agent/config.toml 0600 root root -"
        ];
      systemd.services.agent = {
        wantedBy = [ "multi-user.target" ];
        path = [
          "/run/wrappers"
          "/run/current-system/sw"
        ];
        serviceConfig = {
          ExecStart = "${lib.getExe' agent "daedalus-agent"} run";
          Restart = "always";
          ProtectHome = "read-only";
          PrivateTmp = true;
        };
      };
    };
    testScript = script ./parts-vm-agent.py {
      HOME = "/var/lib/daedalus-apps/home";
      ROWS = "/var/lib/daedalus-apps/apps/board/rows";
      BOTH = plan "both" {
        inherit other;
        board = app "rows";
      };
      NEVER = plan "never" {
        inherit other;
        board = app "silent";
      };
      ALONE = plan "alone" { inherit other; };
    };
  };
}
