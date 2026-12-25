# A machine's document, refused whole when its runner cannot carry out a
# field in it. `runner.supports` lists the fields per record. A field no
# record knows is on no list, so it is refused too.
{ lib }:
runner: document:
let
  version = 1;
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
    file.peers = "map:peer";
    run = {
      mounts = "list:mount";
      limits = "limits";
      waitsFor = "wait";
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
        in
        if !(lib.elem name (supports.${kind} or [ ])) then
          [ (lib.concatStringsSep "." at) ]
        else if child == null then
          [ ]
        else if lib.hasPrefix "map:" child then
          lib.concatLists (lib.mapAttrsToList (k: refused (at ++ [ k ]) each) value)
        else if lib.hasPrefix "list:" child then
          lib.concatLists (lib.imap0 (i: refused (at ++ [ (toString i) ]) each) value)
        else
          refused at child value
      ) record
    );
  fields = refused [ ] "document" document;
in
if document.version != version then
  throw "plan for ${document.machine}: version ${toString document.version}, expected ${toString version}"
else if fields != [ ] then
  throw "plan for ${document.machine}: its runner (${runner.name}) cannot carry out ${lib.concatStringsSep ", " fields}. Nothing was started."
else
  document
