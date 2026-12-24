# The agent workspace's lock, cut to what one of its crates reaches, so that
# crate builds alone.
{ lib }:
crate:
let
  lock = builtins.fromTOML (builtins.readFile ../../agent/Cargo.lock);
  packages = lib.groupBy (p: p.name) lock.package;
  # A dependency is `name`, or `name version` where the lock holds several.
  find =
    dependency:
    let
      words = lib.splitString " " dependency;
      named = packages.${lib.head words};
    in
    if lib.length words == 1 then
      lib.head named
    else
      lib.findFirst (p: p.version == lib.elemAt words 1) null named;
  reached = builtins.genericClosure {
    startSet = [
      {
        key = crate;
        package = find crate;
      }
    ];
    operator =
      { package, ... }:
      map (dependency: {
        key = dependency;
        package = find dependency;
      }) (package.dependencies or [ ]);
  };
in
builtins.toFile "Cargo.lock" (
  lib.concatStringsSep "\n" (
    [ "version = ${toString lock.version}" ]
    ++ map (
      { package, ... }:
      "[[package]]\n"
      + lib.concatStrings (lib.mapAttrsToList (k: v: "${k} = ${builtins.toJSON v}\n") package)
    ) reached
  )
)
