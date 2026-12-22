# A host's page or slice never silently takes an engine page's place
# (nix/stacks/daedalus/modules-reader.nix): the build is refused and names
# it. The host's own module may still draw a tab of its own, or join one.
{ pkgs, example }:
let
  inherit (pkgs) lib;
  refused =
    extra:
    lib.concatMapStringsSep " " (a: a.message) (
      lib.filter (a: !a.assertion && lib.hasInfix "silently replace" a.message)
        (example.extendModules { modules = [ extra ]; }).config.assertions
    );
  slice = module: key: { fleet.daedalus.calls.${module}.tabs.${key}.data = { }; };
in
assert refused { } == "";
assert refused (slice "box-only" "media.wanted") == "";
assert refused { fleet.daedalus.modulePages.box-only = ./mk-host; } == "";
assert lib.hasInfix "calls.seerr.tabs.\"media.wanted\"" (refused (slice "seerr" "media.wanted"));
assert lib.hasInfix "modules/seerr/page" (refused {
  fleet.daedalus.modulePages.seerr = ./mk-host;
});
pkgs.runCommand "page-shadows" { } "touch $out"
