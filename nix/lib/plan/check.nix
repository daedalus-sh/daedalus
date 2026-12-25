# A machine's document, refused whole when its runner cannot carry out a
# field in it. `runner.supports` lists the fields per record. A field no
# record knows is on no list, so it is refused too.
{ lib }:
runner: document:
let
  version = 3;
  # The fields that hold records, by record.
  records = {
    document.apps = "map:app";
    app = {
      folders = "map:folder";
      files = "map:file";
      secrets = "map:secret";
      dashboards = "map:dashboard";
      runs = "map:run";
      addresses = "map:address";
      signIn = "signIn";
      clients = "map:client";
      route = "route";
      native = "native";
    };
    file.text = "value";
    piece.peer = "peer";
    run = {
      environment = "map:value";
      mounts = "list:mount";
      limits = "limits";
      waitsFor = "wait";
      ready = "ready";
    };
    client.credentials = "credentials";
    address = {
      metrics = "metrics";
      healthKey = "healthKey";
    };
    signIn = {
      open = "open";
      as = "as";
    };
  };
  supports = runner.supports // {
    document = [
      "version"
      "machine"
      "homes"
      "timezone"
      "apps"
    ];
  };
  refused =
    path: kind: record:
    lib.concatLists (
      lib.mapAttrsToList (
        name: value:
        let
          at = path ++ [ name ];
          child = records.${kind}.${name} or null;
          each = lib.removePrefix "map:" (lib.removePrefix "list:" child);
          into =
            at: kind: v:
            if kind == "value" then unfilled at v else refused at kind v;
        in
        if !(lib.elem name (supports.${kind} or [ ])) then
          [ (lib.concatStringsSep "." at) ]
        else if child == null then
          [ ]
        else if lib.hasPrefix "map:" child then
          lib.concatLists (lib.mapAttrsToList (k: into (at ++ [ k ]) each) value)
        else if lib.hasPrefix "list:" child then
          lib.concatLists (lib.imap0 (i: refused (at ++ [ (toString i) ]) each) value)
        else
          into at child value
      ) record
    );
  # A text, or the pieces the runner fills in, each of one kind.
  unfilled =
    at: value:
    if lib.isString value then
      [ ]
    else
      lib.concatLists (
        lib.imap0 (
          i: p:
          let
            here = at ++ [ (toString i) ];
          in
          if lib.isString p then
            [ ]
          else if lib.isAttrs p && lib.length (lib.attrNames p) == 1 then
            refused here "piece" p
          else
            [ (lib.concatStringsSep "." here) ]
        ) value
      );
  fields = refused [ ] "document" document;
in
if document.version > version then
  throw "the plan for ${document.machine} is version ${toString document.version}, and this Daedalus reads ${toString version}. Update Daedalus first. Nothing was changed."
else if document.version != version then
  throw "plan for ${document.machine}: version ${toString document.version}, expected ${toString version}"
else if fields != [ ] then
  throw "plan for ${document.machine}: its runner (${runner.name}) cannot carry out ${lib.concatStringsSep ", " fields}. Nothing was started."
else
  document
