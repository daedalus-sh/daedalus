{ pkgs }:
let
  inherit (pkgs) lib;
  parse =
    source:
    import ../platform/lib/modules-lib.nix { inherit lib; } {
      inherit source;
      declarations.demo = {
        enable = lib.mkEnableOption "demo";
        console.enable = lib.mkEnableOption "console";
        label = lib.mkOption { type = lib.types.str; };
      };
    };
  doc = {
    managedBy = "daedalus";
    version = 1;
  };
  read = modules: parse (builtins.toJSON (doc // { inherit modules; }));
  off.enabled = false;
  on.enabled = true;
  valid = read {
    demo = on // {
      settings.label = "a:\"b";
      parts.console = true;
    };
    absent = off;
  };
  fails = value: !(builtins.tryEval (builtins.deepSeq value true)).success;
in
assert
  valid.modules == {
    demo = {
      enable = true;
      label = "a:\"b";
      console.enable = true;
    };
  };
assert lib.length valid.warnings == 1;
assert fails (parse ''{"managedBy":"daedalus","version":1,"modules":{},"modules":{}}'');
assert fails (
  parse (
    builtins.toJSON (
      doc
      // {
        version = 2;
        modules = { };
      }
    )
  )
);
assert fails (read {
  absent = on;
});
assert lib.all
  (
    entry:
    fails (read {
      demo = on // entry;
    })
  )
  [
    { enabled = 1; }
    { typo = true; }
    { settings.enable = false; }
    {
      settings.console.enable = true;
      parts.console = false;
    }
    { settings.envSopsFile = "file"; }
    { settings.label._type = "override"; }
    { settings.typo = true; }
    { parts.console = 1; }
    { parts.typo = true; }
  ];
pkgs.runCommand "module-policy" { } "touch $out"
