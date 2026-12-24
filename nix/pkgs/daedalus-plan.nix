# The resolver (agent/plan): Nix runs it while it evaluates
# (platform/runner), so it is built alone, with only the crates it needs, and
# a change anywhere else in the agent does not compile it again.
{ lib, rustPlatform }:
let
  crate = ../../agent/plan;
  lockFile = import ./crate-lock.nix { inherit lib; } "daedalus-plan";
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
