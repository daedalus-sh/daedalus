{ pkgs }:
let
  inherit (pkgs) lib;
  planner = import ../platform/lib/exit-placement.nix { inherit lib; };
  exits = {
    north = { };
    south = { };
  };
  worker = {
    app = "jobs";
    exit = "north";
    eligible = [
      "north"
      "south"
    ];
  };
  runs = {
    a = worker;
    b = worker;
    fixed.exit = "south";
  };
  inherit (planner { inherit exits runs; }) resolve preview;
  all.apps.jobs.exit = "south";
  one = all // {
    runs.a.exit = "north";
  };
  change = preview { } one;
  rejects = x: !(builtins.tryEval x).success;
  invalid = x: rejects (resolve x);
  listeners =
    ports:
    planner {
      inherit exits;
      runs = {
        a = worker // {
          tcpListeners = ports;
        };
        b = worker // {
          exit = "south";
          tcpListeners = [ 3000 ];
        };
      };
    };
  partial = planner {
    inherit exits;
    runs = runs // {
      b = removeAttrs worker [ "eligible" ];
    };
  };
in
assert
  (preview { } all).restart == [
    "a"
    "b"
  ];
assert change.restart == [ "b" ];
assert
  change.old.a.restartByExit == {
    north = [ ];
    south = [ "a" ];
  };
assert
  change.new.b.restartByExit == {
    north = [ "b" ];
    south = [ ];
  };
assert change.new.fixed.restartByExit == { south = [ ]; };
assert ((listeners [ 3000 ]).resolve { }).a.exit == "north";
assert ((listeners [ 3000 ]).resolve { }).a.restartByExit == { north = [ ]; };
assert
  (preview { } all).moves.a == {
    from = "north";
    to = "south";
  };
assert rejects ((listeners [ 3000 ]).preview { } all);
assert rejects ((listeners [ 3000 ]).resolve { runs.a.exit = "south"; });
assert rejects ((listeners [ 8000 ]).resolve { });
assert rejects ((listeners [ 8001 ]).resolve { });
assert rejects (
  (listeners [
    4000
    4000
  ]).resolve
    { }
);
assert ((listeners [ 4000 ]).preview { } all).restart == [ "a" ];
assert change.old.a.source == "module";
assert change.new.a.source == "run" && change.new.a.appOverride == "south";
assert change.new.b.source == "app" && change.new.b.default == "north";
assert (preview all one).restart == [ "a" ];
assert (preview one { }).restart == [ "b" ];
assert (preview one one).restart == [ ];
assert (preview { } { runs.b.exit = "north"; }).restart == [ ];
assert rejects (partial.resolve all).a;
assert invalid { runs.fixed.exit = "north"; };
assert invalid { runs.deleted.exit = "north"; };
assert invalid { apps.deleted.exit = "north"; };
assert invalid { runs.a.exit = null; };
assert invalid { runs.a = { }; };
assert invalid {
  runs.a = {
    exit = "north";
    typo = true;
  };
};
assert invalid { app = { }; };
assert invalid { apps = [ ]; };
assert invalid (one // { apps.jobs.exit = "unknown"; });
assert rejects (preview { runs.b.exit = "unknown"; } { });
assert rejects (
  (planner {
    inherit runs;
    exits.north = { };
  }).resolve
    { }
);
pkgs.runCommand "exit-placement" { } "touch $out"
