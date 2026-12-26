# The daedalus agent (agent/), as the box runs it: the controller and the root
# helper (stacks/daedalus/controller.nix, root-helper.nix). Built from the crate's own files
# (Cargo.toml, Cargo.lock, build.rs, src/) and the integrations' in the
# catalog (modules/<id>/ with a mod.rs), so a commit that touches anything
# else in the repository does not rebuild it; its version names that source
# (`+src.<hash>`, agent/README.md "Versions"). With the controller, and
# without the desktop app. The tests run in the crate's own gate
# (agent/gate.sh) and in CI, not here.
{
  lib,
  rustPlatform,
  pkg-config,
  sqlite,
  # The home's built pages, carried in the binary (agent/build.rs `pages`): what
  # a computer without nix needs to keep a home. A server's are served beside it.
  pages ? null,
}:

let
  crate = ../../agent;
  cargoToml = builtins.fromTOML (builtins.readFile (crate + "/Cargo.toml"));

  # An integration's Rust and the files it compiles in (two JSON, a
  # certificate); its page and its tests' fixtures build nothing here.
  catalog = ../modules;
  integrations = lib.filter (id: builtins.pathExists (catalog + "/${id}/mod.rs")) (
    lib.attrNames (builtins.readDir catalog)
  );
  ofIntegration =
    id:
    lib.fileset.fileFilter (
      f: f.hasExt "rs" || f.hasExt "pem" || f.name == "module.json" || f.name == "door.json"
    ) (catalog + "/${id}");

  src = lib.fileset.toSource {
    root = ../../.;
    fileset = lib.fileset.unions (
      map ofIntegration integrations
      ++ import ./workspace-manifests.nix
      ++ [
        (crate + "/build.rs")
        (crate + "/src")
        (crate + "/core/src")
        (crate + "/plan/src")
        ../lib/manifest/schema.json
        # The first apps of a home without nix (src/controller/home/apps.rs).
        (catalog + "/metube/module.json")
        (catalog + "/myspeed/module.json")
        (catalog + "/stirling-pdf/module.json")
        ../lib/plan/assets
        ../tested/images.json
        (crate + "/controller-core")
        (crate + "/queries")
        (crate + "/names")
        (crate + "/tools")
        (crate + "/redact")
        (crate + "/store")
        (crate + "/people")
        (crate + "/updates/src")
        (crate + "/edge-protocol")
        # Area 6.8: the passive copy (wave 6.8.2) is the controller's.
        (crate + "/deploy/src")
      ]
    );
  };
  # That source's store path is content-addressed: its hash names the source
  # exactly and moves only when one of those files does.
  srcId = builtins.substring 0 12 (baseNameOf (builtins.unsafeDiscardStringContext (toString src)));
in
rustPlatform.buildRustPackage {
  pname = "daedalus-agent";
  inherit (cargoToml.package) version;
  inherit src;
  sourceRoot = "source/agent";
  # Nixpkgs directs libsqlite3-sys to the system library.
  nativeBuildInputs = [ pkg-config ];
  buildInputs = [ sqlite ];
  cargoLock.lockFile = crate + "/Cargo.lock";
  # The controller (src/controller/): what keeps a home.
  buildFeatures = [ "controller" ];
  # The build's identity in its version (agent/build.rs): not a release.
  env = {
    DAEDALUS_BUILD_ID = "src.${srcId}";
  }
  // lib.optionalAttrs (pages != null) { DAEDALUS_PAGES = "${pages}"; };
  cargoBuildFlags = [
    "--bin"
    "daedalus-agent"
  ];
  doCheck = false;
  meta.mainProgram = "daedalus-agent";
}
