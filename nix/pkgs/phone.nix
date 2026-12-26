# A phone without its app, for the tests in virtual machines (ios/core/examples/phone.rs).
{
  lib,
  rustPlatform,
  makeWrapper,
  curl,
}:
let
  root = ../../.;
in
rustPlatform.buildRustPackage {
  pname = "phone";
  version = "0.1.0";
  src = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions [
      (root + "/ios/core/Cargo.toml")
      (root + "/ios/core/Cargo.lock")
      (root + "/ios/core/src")
      (root + "/ios/core/examples")
      (root + "/agent/core/Cargo.toml")
      (root + "/agent/core/src")
    ];
  };
  sourceRoot = "source/ios/core";
  cargoLock.lockFile = root + "/ios/core/Cargo.lock";
  nativeBuildInputs = [ makeWrapper ];
  env = {
    CARGO_PROFILE_RELEASE_LTO = "off";
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "16";
  };
  cargoBuildFlags = [
    "--example"
    "phone"
  ];
  installPhase = ''
    install -Dm755 "$(find target -path '*release/examples/phone')" $out/bin/phone
    wrapProgram $out/bin/phone --prefix PATH : ${lib.makeBinPath [ curl ]}
  '';
  doCheck = false;
  meta.mainProgram = "phone";
}
