# A tool of the list, as a package. Everything about it is data: its file
# (agent/tools/files/<id>.json) says where the maker's build is and how it is
# packed, the site's tools.json says the version and its fingerprint. Adding a
# tool writes no Nix.
#
# The file's own `nix` part, all optional:
#   path       programs it calls, put on its PATH (nixpkgs attributes)
#   libraries  shared libraries its programs name, written into them
#   loads      libraries it opens by itself while it runs, on LD_LIBRARY_PATH
#   env        variables only a Nix copy needs; a person's own wins
{ lib, pkgs }:
let
  system =
    {
      x86_64-linux = "linux-x64";
      aarch64-linux = "linux-arm64";
    }
    .${pkgs.stdenv.hostPlatform.system} or pkgs.stdenv.hostPlatform.system;

  attr = path: lib.getAttrFromPath (lib.splitString "." path) pkgs;
in
{
  files = ../../../agent/tools/files;

  build =
    id: tool: release:
    let
      inherit (release) version;
      fill = lib.replaceStrings [ "{version}" ] [ version ];
      build = tool.builds.${system} or (throw "tools: ${tool.name} has no build for ${system}");
      print =
        release.builds.${system}
          or (throw "tools: site/tools.json has no fingerprint of ${tool.name} ${version} for ${system}");
      nix = tool.nix or { };
      program = fill build.program;
      path = lib.makeBinPath (map attr (nix.path or [ ]));
      loads = map attr (nix.loads or [ ]);
      sets =
        flag: vars:
        lib.concatLists (
          lib.mapAttrsToList (name: value: [
            flag
            name
            value
          ]) vars
        );
      wrap =
        sets "--set" (tool.env or { })
        ++ sets "--set-default" (nix.env or { })
        ++ lib.optionals (path != "") [
          "--prefix"
          "PATH"
          ":"
          path
        ]
        ++ lib.optionals (loads != [ ]) [
          "--prefix"
          "LD_LIBRARY_PATH"
          ":"
          (lib.makeLibraryPath loads)
        ];
    in
    pkgs.stdenv.mkDerivation {
      pname = id;
      inherit version;
      src = pkgs.fetchurl {
        url = fill build.url;
        inherit (print) sha256;
      };
      nativeBuildInputs = [
        pkgs.autoPatchelfHook
        pkgs.makeWrapper
        pkgs.unzip
        pkgs.zstd
      ];
      buildInputs = map attr (nix.libraries or [ ]);
      # The maker's build as it is: only the loader's path is written.
      autoPatchelfIgnoreMissingDeps = true;
      dontUnpack = true;
      dontConfigure = true;
      dontBuild = true;
      dontStrip = true;
      dontPatchShebangs = true;

      inherit program;
      inherit (tool) command;
      inherit (build) packed;
      wrapArgs = lib.escapeShellArgs wrap;
      versionArgs = lib.escapeShellArgs tool.version;
      installPhase = builtins.readFile ../tools/install.sh;
      doInstallCheck = true;
      installCheckPhase = builtins.readFile ../tools/check.sh;

      meta = {
        description = tool.name;
        homepage = tool.notes;
        mainProgram = tool.command;
      };
    };
}
