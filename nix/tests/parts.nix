# An app of several parts on a real host (./parts/modules/board: a page, its rows and
# a cache): one unit each, a network of their own that nothing else is on, the
# order, when each is ready, its arguments and its time to stop. And the
# scripts that ask, run in the sandbox (parts.sh).
{
  pkgs,
  host,
  discover,
  checkAppWorkloads,
}:
let
  inherit (pkgs) lib;
  found = discover [ ./parts/modules ];
  board = found.catalog.board.manifest;
  pin = name: "example.org/${name}:1@sha256:${lib.concatStrings (lib.replicate 64 "0")}";
  extended =
    changes:
    host.extendModules {
      modules = found.imports ++ [
        {
          fleet = {
            moduleDefinitions.board = lib.recursiveUpdate board changes;
            modules.board.enable = true;
            images = lib.genAttrs [ "board" "board-rows" "board-quick" ] pin;
          };
        }
      ];
    };
  whole = extended { };
  c = whole.config;
  units = c.systemd.services;
  containers = c.virtualisation.oci-containers.containers;
  on = c: run: map (s: lib.head (lib.splitString ":" s)) c.fleet.networkPlan.${run}.attachments;
  names = [
    "board"
    "board-cache"
    "board-database"
  ];
  net = "podman-network-parts-board-net";
  failures = c: map (a: a.message) (lib.filter (a: !a.assertion) c.assertions);
  # One whose worker reads the box's database, and whose page is told who came.
  kept =
    (extended {
      needs.rows = {
        role = "database";
        version = 1;
        missing = "block";
        reason = "Its rows.";
      };
      runs.cache.environment.ROWS = "@need.rows.url@";
      services.web = {
        isolated = true;
        subnet = "10.89.240.0/24";
      };
    }).config;
  guardOf = unit: lib.last (lib.splitString "/" (lib.head (lib.splitString " " unit)));
  guarded =
    c: name: phase:
    lib.any (
      x: guardOf x == "fleet-iso-guard" && lib.hasSuffix " board" x
    ) c.systemd.services."podman-${name}".serviceConfig.${phase};
in
assert failures c == [ ];
assert checkAppWorkloads whole;
assert lib.all (name: containers ? ${name}) names;
# Every part on the app's own network; the page where the proxy is too; no
# other container on it.
assert
  on c "board" == [
    "traefik"
    "parts-board"
  ];
assert on c "board-cache" == [ "parts-board" ] && on c "board-database" == [ "parts-board" ];
assert
  lib.attrNames (lib.filterAttrs (run: _: lib.elem "parts-board" (on c run)) c.fleet.networkPlan)
  == names;
assert lib.all (name: guarded c name "ExecStartPre" && guarded c name "ExecStartPost") names;
assert lib.hasInfix "network rm parts-board-net" units.${net}.preStop;
# No door but the page's.
assert lib.all (name: containers.${name}.ports == [ ]) names;
assert
  lib.attrNames (lib.filterAttrs (_: w: lib.elem (toString w.serviceName) names) c.fleet.webApps) == [
    "board"
  ];
# The page waits for the two; nothing goes down with another.
assert lib.all (d: lib.elem "podman-${d}.service" units.podman-board.after) [
  "board-cache"
  "board-database"
];
assert !lib.any (d: lib.elem "podman-${d}.service" units.podman-board.requires) names;
assert lib.hasInfix "board-cache 6379 /ready board-database 5432 ''" units.podman-board.preStart;
assert !(lib.hasInfix "parts-ready" units.podman-board-database.preStart);
# One that says when it is ready is asked, and a switch hears it.
assert
  units.board-cache-ready.wantedBy == [
    "podman-board-cache.service"
    "multi-user.target"
  ];
assert units.board-cache-ready.restartTriggers != [ ];
assert lib.hasSuffix " board-database 5432 ''" units.board-database-ready.serviceConfig.ExecStart;
assert !(units ? board-ready);
# Its own words.
assert
  containers.board-cache.cmd == [
    "quick"
    "--save"
    "a b"
  ];
assert lib.elem "--stop-timeout=5" containers.board-cache.extraOptions;
assert lib.elem "--stop-timeout=60" containers.board-database.extraOptions;
assert lib.elem "--stop-timeout=30" containers.board.extraOptions;
assert containers.board.environment.ROWS == "http://board-database:5432";
# The database comes to the app's network, and the part stays off its own. The
# page is with the proxy on a bridge of the two, and with its parts.
assert failures kept == [ ];
assert on kept "board-cache" == [ "parts-board" ];
assert
  on kept "board" == [
    "iso-board"
    "parts-board"
  ];
assert lib.elem "parts-board" (on kept "pg") && !(lib.elem "iso-board" (on kept "pg"));
assert kept.fleet.appDatabases.board.consumers == [ "board-cache" ];
# Two apps at one network are refused.
assert
  failures (extended { }).config == [ ]
  &&
    failures
      (whole.extendModules {
        modules = [ { fleet.bridgeSubnets.parts-board = lib.mkForce c.fleet.bridgeSubnets.traefik; } ];
      }).config != [ ];
# An app of one part has none of this.
assert
  !(units ? podman-network-parts-metube-net) && !lib.any (lib.hasPrefix "parts-") (on c "metube");
pkgs.runCommand "parts" { nativeBuildInputs = [ pkgs.python3 ]; } ''
  # The host's own scripts: shellcheck reads them as they are built.
  : ${lib.head (lib.splitString " " units.podman-board.preStart)} ${lib.head units.podman-board.path}
  bash ${./parts.sh} ${../lib/plan/assets} ${../platform/parts}
  touch $out
''
