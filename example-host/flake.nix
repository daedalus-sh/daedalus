# This machine, run by Daedalus. `flake.lock` holds the exact version of
# everything it is built from.
{
  inputs.daedalus.url = "github:daedalus-sh/daedalus";

  outputs =
    { self, daedalus }:
    {
      nixosConfigurations."box" = daedalus.lib.mkHost {
        # What Daedalus writes, from its pages.
        site = ./site;
        # Yours. Daedalus never writes in these.
        modules = ./modules;
        custom = ./custom;
        # What NixOS wrote when it was installed.
        hardware = ./hardware-configuration.nix;
        extraModules = [ ./configuration.nix ];
        hostName = "box";
        revision = self.rev or self.dirtyRev or null;
      };
    };
}
