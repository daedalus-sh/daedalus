# `init` (agent/init): asks for a first site's few facts, writes it and sets a
# fresh NixOS up with it. Built alone, with only the crates it needs: a new
# machine compiles this before it asks its first question.
{
  lib,
  rustPlatform,
  makeWrapper,
  age,
  curl,
  git,
  iproute2,
  sops,
}:
let
  crate = ../../agent/init;
  lockFile = import ./crate-lock.nix { inherit lib; } "daedalus-init";
in
rustPlatform.buildRustPackage {
  pname = "daedalus-init";
  inherit ((builtins.fromTOML (builtins.readFile (crate + "/Cargo.toml"))).package) version;
  src = lib.fileset.toSource {
    root = ../../.;
    fileset = lib.fileset.unions [
      (crate + "/Cargo.toml")
      (crate + "/src")
      ../../agent/controller-core
      ../../agent/names
      ../../agent/src/controller/home/starters.json
      # The modules whose operations it names.
      (lib.fileset.fileFilter (f: f.name == "actions.rs") ../modules)
      # What its tests need, named by its manifest: they run in the crate's gate.
      ../../agent/plan/Cargo.toml
      ../../agent/plan/src
    ];
  };
  sourceRoot = "source/agent/init";
  postPatch = "install -m 644 ${lockFile} Cargo.lock";
  cargoLock = { inherit lockFile; };
  nativeBuildInputs = [ makeWrapper ];
  doCheck = false;
  # nix and nixos-rebuild are the machine's own.
  postFixup = ''
    wrapProgram $out/bin/daedalus-init --prefix PATH : ${
      lib.makeBinPath [
        age
        curl
        git
        iproute2
        sops
      ]
    }
  '';
  meta.mainProgram = "daedalus-init";
}
