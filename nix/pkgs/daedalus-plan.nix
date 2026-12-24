# The resolver (agent/plan): Nix runs it while it evaluates
# (platform/runner), so it is built alone, with only the crates it needs, and
# a change anywhere else in the agent does not compile it again.
{ lib, rustPlatform }:
let
  crate = ../../agent/plan;
  # The workspace's lock, cut to what this crate reaches.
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
        key = "daedalus-plan";
        package = find "daedalus-plan";
      }
    ];
    operator =
      { package, ... }:
      map (dependency: {
        key = dependency;
        package = find dependency;
      }) (package.dependencies or [ ]);
  };
  lockFile = builtins.toFile "Cargo.lock" (
    lib.concatStringsSep "\n" (
      [ "version = ${toString lock.version}" ]
      ++ map (
        { package, ... }:
        "[[package]]\n"
        + lib.concatStrings (lib.mapAttrsToList (k: v: "${k} = ${builtins.toJSON v}\n") package)
      ) reached
    )
  );
in
rustPlatform.buildRustPackage {
  pname = "daedalus-plan";
  inherit ((builtins.fromTOML (builtins.readFile (crate + "/Cargo.toml"))).package) version;
  src = lib.fileset.toSource {
    root = ../../.;
    fileset = lib.fileset.unions [
      (crate + "/Cargo.toml")
      (crate + "/src")
      ../lib/manifest/schema.json
    ];
  };
  sourceRoot = "source/agent/plan";
  # Writable: cargo rewrites it in its own layout.
  postPatch = "install -m 644 ${lockFile} Cargo.lock";
  cargoLock = { inherit lockFile; };
  # Its tests run in the crate's gate and in CI.
  doCheck = false;
  meta.mainProgram = "daedalus-plan";
}
