# The example host as its own flake.nix builds it: what `daedalus-init` writes
# (agent/init keeps `example-host/` equal to that) plus the parts an example
# adds. No option stubbed.
#
# It is EVALUATED, never built: `checks.<system>.example-host` forces the
# system's drvPath, which instantiates every derivation and so proves that
# every option read resolves and every assertion holds. Its `*.sops` files are
# placeholders: sops-nix takes a path at evaluation and reads it when its
# manifest is built.
#
# When this fails after an engine change, the engine grew a dependency on
# something a host has to bring. Give it an honest default, or let `init`
# write it; never stub an option to get green.
{ engine, ... }:
engine.lib.mkHost {
  hostName = "box";
  site = ../../../example-host/site;
  modules = ../../../example-host/modules;
  custom = ../../../example-host/custom;
  hardware = ../../../example-host/hardware-configuration.nix;
  extraModules = [ ../../../example-host/configuration.nix ];
}
