# Pure planning for VPN-to-VPN moves. The module declares the complete
# list of compatible exits for each run. Fixed dependencies, publications
# and unsupported namespaces must never acquire an implicit alternative.
{ lib }:
{ exits, runs }:
let
  fail = reason: throw ("site/network.json overrides: " + reason);
  keys =
    path: allowed: value:
    if builtins.isAttrs value && builtins.removeAttrs value allowed == { } then
      value
    else
      fail ("invalid " + path);
  apps = lib.unique (lib.filter (a: a != null) (map (r: r.app or null) (lib.attrValues runs)));
  validExit = id: builtins.isString id && builtins.hasAttr id exits;
  resolve =
    raw:
    let
      input = keys "fields" [ "apps" "runs" ] raw;
      parse =
        scope: ids:
        lib.mapAttrs (
          id: value:
          let
            row = keys "${scope}.${id}" [ "exit" ] value;
          in
          if validExit (row.exit or null) then row.exit else fail "unknown exit for ${scope}.${id}"
        ) (keys scope ids (input.${scope} or { }));
      byApp = parse "apps" apps;
      byRun = parse "runs" (builtins.attrNames runs);
      plan = lib.mapAttrs (
        id: run:
        let
          app = run.app or null;
          default = run.exit;
          eligible = run.eligible or [ default ];
          assigned = app != null && builtins.hasAttr app byApp;
          source =
            if builtins.hasAttr id byRun then
              "run"
            else if assigned then
              "app"
            else
              "module";
          exit = byRun.${id} or (if assigned then byApp.${app} else default);
        in
        if !lib.all validExit eligible || !builtins.elem default eligible then
          fail "invalid module exit declaration for ${id}"
        else if !builtins.elem exit eligible then
          fail "incompatible exit for ${id}"
        else
          {
            inherit
              app
              default
              eligible
              source
              exit
              ;
            # Simultaneous swaps are validated against the entire proposed
            # plan. Single-run suggestions must account for occupied ports.
            restartByExit = lib.genAttrs (lib.filter (
              owner:
              lib.all (port: lib.all (m: m.id == id) (occupied."${owner}/tcp/${toString port}" or [ ])) (
                run.tcpListeners or [ ]
              )
            ) eligible) (owner: lib.optional (owner != exit) id);
            appOverride = if assigned then byApp.${app} else null;
            runOverride = byRun.${id} or null;
          }
      ) runs;
      # Resolve first so preview and activation reject the same collisions.
      claims = lib.concatLists (
        lib.mapAttrsToList (
          id: run:
          map (port: {
            inherit id port;
            key = "${plan.${id}.exit}/tcp/${toString port}";
          }) (run.tcpListeners or [ ])
        ) runs
      );
      occupied = lib.groupBy (m: m.key) claims;
      checks = lib.mapAttrsToList (
        key: matches:
        let
          ids = map (m: m.id) matches;
        in
        if
          lib.length ids != 1
          || builtins.elem (builtins.head matches).port [
            8000
            8001
          ]
        then
          fail "conflicting or reserved listener ${key} for ${toString ids}"
        else
          true
      ) occupied;
    in
    # Validate even shadowed overrides and siblings outside the requested projection.
    builtins.deepSeq [ byApp byRun plan checks ] plan;
in
{
  inherit resolve;
  preview =
    before: after:
    let
      old = resolve before;
      new = resolve after;
      restart = lib.filter (id: old.${id}.exit != new.${id}.exit) (builtins.attrNames runs);
    in
    builtins.deepSeq [ old new ] {
      inherit old new restart;
      moves = lib.genAttrs restart (id: {
        from = old.${id}.exit;
        to = new.${id}.exit;
      });
    };
}
