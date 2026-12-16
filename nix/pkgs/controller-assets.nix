{ pkgs, root }:
let
  inherit (pkgs) lib pnpm_11 nodejs_24;
  src = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions (
      map (file: root + "/${file}") [
        "app/package.json"
        "app/pnpm-lock.yaml"
        "app/pnpm-workspace.yaml"
        "app/tsconfig.json"
        "app/tsr.config.json"
        "app/public"
        "app/src"
        "controller-web"
      ]
    );
  };
in
pkgs.stdenvNoCC.mkDerivation (final: {
  pname = "daedalus-controller-assets";
  version = "1";
  inherit src;
  pnpmRoot = "app";
  pnpmDeps = pkgs.fetchPnpmDeps {
    pnpm = pnpm_11;
    inherit (final) pname version;
    src = final.src + "/app";
    fetcherVersion = 4;
    hash = "sha256-iaTX3ZneybOVH/1nxL9QLz7PaIppc4hTCoEvGOn7GrY=";
  };
  nativeBuildInputs = [
    nodejs_24
    pnpm_11
    pkgs.pnpmConfigHook
  ];
  buildPhase = "node controller-web/build.mjs";
  installPhase = "mv app/dist/controller $out";
})
