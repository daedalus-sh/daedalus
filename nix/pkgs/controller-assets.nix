{
  pkgs,
  root,
  # The module pages the browser bundle carries, by module id
  # (nix/stacks/daedalus/module-pages.nix): the same the app's image has.
  pages ? { },
}:
let
  inherit (pkgs) lib pnpm_11 nodejs_24;
  files = lib.fileset.toSource {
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
  # Each page folder at app/src/module-pages/<id>/, where the UI finds it
  # (app/src/lib/modules/pages.ts), copied the way the image's context is.
  src =
    if pages == { } then
      files
    else
      pkgs.runCommand "daedalus-controller-assets-src" { } ''
        ${pkgs.bash}/bin/bash ${root + "/nix/stacks/daedalus/host/image-context.sh"} ${files} "$out" ${
          lib.escapeShellArgs (
            lib.mapAttrsToList (
              id: dir:
              "${id}=${
                builtins.path {
                  path = dir;
                  name = "daedalus-page-${id}";
                }
              }"
            ) pages
          )
        }
      '';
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
