# The meeting server and relay (agent/meet), alone: a change anywhere else in
# the agent does not build it again.
{ lib, rustPlatform }:
let
  agent = ../../agent;
  lockFile = import ./crate-lock.nix { inherit lib; } "meet";
in
rustPlatform.buildRustPackage {
  pname = "meet";
  inherit ((builtins.fromTOML (builtins.readFile (agent + "/meet/Cargo.toml"))).package) version;
  src = lib.fileset.toSource {
    root = agent;
    fileset = lib.fileset.unions [
      (agent + "/core/Cargo.toml")
      (agent + "/core/src")
      (agent + "/meet/Cargo.toml")
      (agent + "/meet/src")
    ];
  };
  sourceRoot = "source/meet";
  # Writable: cargo rewrites it in its own layout.
  postPatch = "install -m 644 ${lockFile} Cargo.lock";
  cargoLock = { inherit lockFile; };
  env.CARGO_PROFILE_RELEASE_LTO = "true";
  # Its tests run in the workspace's gate and in CI.
  doCheck = false;
  meta.mainProgram = "meet";
}
