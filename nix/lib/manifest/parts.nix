# Why an app's parts cannot run together: null when they can. The other
# reader of the same words is agent/plan/src/parts.rs, and
# ../../tests/part-refusals.json holds the two to the same ones.
{ lib }:
let
  inherit (import ./folders.nix { inherit lib; }) folderName;
  first = lib.findFirst (x: x != null) null;
  each = f: attrs: first (lib.mapAttrsToList f attrs);
  # What only version 3 of the words has.
  words = [
    "arguments"
    "dependsOn"
    "ready"
    "stopSeconds"
  ];
  pathOK = v: builtins.match "/[A-Za-z0-9._~/?=&%-]*" v != null;
  and =
    names:
    if lib.length names < 2 then
      lib.concatStrings names
    else
      "${lib.concatStringsSep ", " (lib.init names)} and ${lib.last names}";
in
rec {
  # The name its container has. A module with its own code names its containers
  # itself, and may offer one its `runs` do not tell.
  containerOf =
    app: run: m:
    if !(m ? native) && m ? runs.${run} then partName app run else run;
  # The name a part has beside the others.
  partName = app: run: if run == app then app else "${app}-${run}";

  # The parts that wait for each other: what is left once every part that
  # waits for nothing left, and every part nothing left waits for, is gone.
  circle =
    runs:
    let
      go =
        left:
        let
          waits = name: lib.filter (d: lib.elem d left) (runs.${name}.dependsOn or [ ]);
          awaited = lib.concatMap waits left;
          next = lib.filter (name: waits name != [ ] && lib.elem name awaited) left;
        in
        if next == left then left else go next;
    in
    go (lib.attrNames runs);

  refusal =
    m:
    let
      native = m ? native;
      names = lib.attrNames m.runs;
      said = name: lib.filter (w: m.runs.${name} ? ${w}) words;
      late =
        if m.private or false == true && m.version < 4 then
          "private is version 4 of the words. Say \"version\": 4"
        else if native || m.version > 2 then
          null
        else if lib.length names > 1 then
          "it has several parts (${lib.concatStringsSep ", " names}), and those are version 3 of the words. Say \"version\": 3"
        else
          first (
            map (
              name:
              if said name == [ ] then
                null
              else
                "runs.${name}.${lib.head (said name)} is version 3 of the words. Say \"version\": 3"
            ) names
          );
      one =
        name: r:
        let
          at = "runs.${name}";
          own = lib.filter (w: w != "dependsOn") (said name);
          unknown = lib.findFirst (d: !(m.runs ? ${d})) null (r.dependsOn or [ ]);
        in
        if native then
          if own == [ ] then
            null
          else
            "${at}.${lib.head own} is there, and this app's own code runs its parts"
        else if lib.stringLength (partName m.id name) > 63 then
          "${at}: the name ${partName m.id name} is longer than 63 letters"
        else if unknown != null then
          "${at}.dependsOn names ${unknown}, and the app has no such part"
        else if r ? ready && (r.ready.port < 1 || r.ready.port > 65535) then
          "${at}.ready.port is not a port"
        else if r ? ready.path && !pathOK r.ready.path then
          "${at}.ready.path is not a path"
        else if r.arguments or null == [ ] then
          "${at}.arguments is empty. Leave it out"
        else if r ? stopSeconds && (r.stopSeconds < 1 || r.stopSeconds > 120) then
          "${at}.stopSeconds is not between 1 and 120"
        else
          null;
      waiting = circle m.runs;
      # The `state` folders a part writes.
      writes =
        name:
        lib.concatMap (
          key:
          let
            r = m.resources.${key} or { };
          in
          lib.optional (r.kind or null == "state" && (r.mode or (if r ? owner then "ro" else "rw")) == "rw") (
            folderName key r
          )
        ) m.runs.${name}.mounts;
      image =
        name:
        let
          c = m.runs.${name}.component;
        in
        m.components.${c}.pin or c;
      inside = a: b: a == b || lib.hasPrefix "${b}/" a;
      shared =
        a: b:
        lib.findFirst (x: x != null) null (
          lib.concatMap (
            x: map (y: if inside x y || inside y x then lib.head (lib.splitString "/" x) else null) (writes b)
          ) (writes a)
        );
      both = first (
        lib.concatMap (
          a:
          map (
            b:
            let
              folder = shared a b;
            in
            if a >= b || image a == image b || folder == null then
              null
            else
              "the parts ${a} and ${b} both write the folder ${folder}. Only one may, or two of the same image"
          ) names
        ) names
      );
    in
    if late != null then
      late
    else if each one m.runs != null then
      each one m.runs
    else if lib.length waiting == 1 then
      "the part ${lib.head waiting} waits for itself"
    else if waiting != [ ] then
      "the parts ${and waiting} wait for each other"
    else if native then
      null
    else
      both;
}
