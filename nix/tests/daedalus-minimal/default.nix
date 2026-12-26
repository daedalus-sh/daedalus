# The host `daedalus-init` writes for a first site, from three answers and
# nothing else: the files come out of the command itself (`init files`,
# agent/init), so what a new machine gets is what is evaluated here. It has
# only the modules the control plane does not start without, so a reference
# from `stacks/daedalus` or the platform to a module a host may leave off
# fails here first.
#
# What the command makes on the machine is stood in for: the hardware, the
# keys, and the locked passwords (placeholders: sops-nix reads them when its
# manifest is built).
{
  engine,
  nixpkgs,
  system ? "x86_64-linux",
  ...
}:
let
  pkgs = nixpkgs.legacyPackages.${system};
  inherit (nixpkgs) lib;
  files = pkgs.runCommand "first-site" { } ''
    ${lib.getExe engine.packages.${system}.init} files $out \
      --name home --address 192.0.2.10 --interface eth0 --owner alice \
      --timezone Etc/UTC --uid 1000 \
      --machine-key age1${lib.fixedWidthString 58 "m" ""} \
      --recovery-key age1${lib.fixedWidthString 58 "r" ""}
    for module in pocket-id registry traefik; do
      install -Dm644 ${../../../example-host/site/vault/modules}/$module/env.sops \
        $out/site/vault/modules/$module/env.sops
    done
  '';
in
engine.lib.mkHost {
  hostName = "home";
  site = "${files}/site";
  modules = "${files}/modules";
  custom = "${files}/custom";
  hardware = ../../../example-host/hardware-configuration.nix;
  extraModules = [
    ../../../example-host/configuration.nix
  ];
}
