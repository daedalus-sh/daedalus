# One app at a time leaves the proxy for the agent's own front
# (platform/front/), on a real host with the app of three parts: nothing of it
# is left at the proxy, it answers on this computer alone, the controller is
# told where, and nothing else of the host changes. Put back, the host is
# word for word what it was. And which apps may not move.
# `front-vm.nix` runs it.
{
  pkgs,
  host,
  discover,
}:
let
  inherit (pkgs) lib;
  found = discover [ ./parts/modules ];
  board = found.catalog.board.manifest;
  pin = name: "example.org/${name}:1@sha256:${lib.concatStrings (lib.replicate 64 "0")}";
  hostWith =
    front: changes:
    (host.extendModules {
      modules = found.imports ++ [
        {
          fleet = {
            moduleDefinitions.board = lib.recursiveUpdate board changes;
            modules.board.enable = true;
            images = lib.genAttrs [ "board" "board-rows" "board-quick" ] pin;
            front.apps = front;
          };
        }
      ];
    }).config;
  before = hostWith { } { };
  moved = hostWith { board = 18100; } { };
  failures = c: map (a: a.message) (lib.filter (a: !a.assertion) c.assertions);
  refused =
    front: changes: word:
    lib.any (lib.hasInfix word) (failures (hostWith front changes));
  on = c: run: map (s: lib.head (lib.splitString ":" s)) c.fleet.networkPlan.${run}.attachments;
  containers = c: c.virtualisation.oci-containers.containers;
  without = c: removeAttrs (containers c) [ "board" ];
  units = moved.systemd.services;
  guard = "daedalus-front-guard.service";
  told = c: lib.head c.systemd.services.daedalus-controller.restartTriggers;
in
# Nothing is moved unless someone says so, and nothing is there then.
assert before.fleet.front.apps == { } && !(before.systemd.services ? daedalus-front-guard);
assert failures moved == [ ];
# At the proxy, in the DNS, the tunnel, the probes and the sign-in: gone.
assert before.fleet.webApps ? board && !(moved.fleet.webApps ? board);
assert before.fleet.ssoClients ? board && !(moved.fleet.ssoClients ? board);
assert
  lib.attrNames (removeAttrs before.fleet.traefikRoutes [ "board" ])
  == lib.attrNames moved.fleet.traefikRoutes;
assert lib.elem "traefik" (on before "board") && on moved "board" == [ "parts-board" ];
# On this computer alone, behind the guard; the other parts have no door.
assert (containers before).board.ports == [ ];
assert (containers moved).board.ports == [ "127.0.0.1:18100:8080" ];
assert lib.elem guard units.podman-board.requires && lib.elem guard units.podman-board.after;
assert lib.hasSuffix " 18100" units.daedalus-front-guard.serviceConfig.ExecStart;
# Its data, its secrets and every other container are the same.
assert (containers before).board-database.volumes == (containers moved).board-database.volumes;
assert
  lib.filter (n: (without before).${n} != (without moved).${n}) (lib.attrNames (without before)) == [
    # They count and ask the addresses at the proxy.
    "daedalus-metrics"
    "gatus"
  ];
# Which ones may not.
assert refused { nothing = 18100; } { } "not an app of this computer";
assert refused { board = 18100; } {
  settings.open = {
    type = "boolean";
    scope = "box";
    label = "Open to all";
    default = true;
  };
  services.web = {
    remote = "open";
    allowPublic = true;
  };
} "only the proxy can do that";
assert refused { board = 18100; } {
  services.web = {
    isolated = true;
    subnet = "10.89.240.0/24";
    signedInAs = {
      header = "X-Who";
      claim = "email";
    };
  };
} "told by the proxy who came";
pkgs.runCommand "front"
  {
    nativeBuildInputs = [
      pkgs.remarshal
      pkgs.jq
    ];
  }
  ''
    # shellcheck reads the guard as it is built.
    : ${units.daedalus-front-guard.serviceConfig.ExecStart}
    # What the controller reads, before and after.
    remarshal -if toml -of json ${told before} >before.json
    remarshal -if toml -of json ${told moved} >moved.json
    jq -e ".controller.front == null" before.json
    jq -e ".controller.front == [{id: \"board\", name: \"Board\", at: \"127.0.0.1:18100\"}]" moved.json
    jq -e --slurpfile was before.json "del(.controller.front) == \$was[0]" moved.json
    touch $out
  ''
