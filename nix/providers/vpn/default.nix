# One profile binds a private link plan to its namespace owner. Keep
# credentials, tunnel selection and listener policy in the host module.
{
  config,
  lib,
  pkgs,
  mkRootlessContainer,
}@args:
let
  implementation = import ../../platform/lib/gluetun-lib.nix args;
  links = import ../../platform/lib/exit-links.nix { inherit config lib pkgs; };
in
{
  tenant = implementation.mkSiteTenant;
  exit =
    name:
    {
      network ? { },
      profile,
      contributions ? { },
    }:
    assert lib.assertMsg (!(network ? name || profile ? name)) "the exit ID is assigned once";
    assert lib.assertMsg ((profile.ports or [ ]) == [ ]) "private exits cannot publish host ports";
    lib.mkMerge [
      (links (network // { inherit name; }))
      contributions
      (implementation.mkSiteExit name (profile // { ports = [ ]; }))
    ];
}
