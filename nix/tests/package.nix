{ lib }:
let
  preview = import ../lib/manifest/package.nix { inherit lib; };
  base = {
    current = {
      player = true;
      transfer = true;
      cleanup = true;
      library = true;
    };
    members = [
      "player"
      "transfer"
      "cleanup"
    ];
    enable = false;
    requiredBy.transfer = [ "library" ];
  };
  off = preview base;
  on = preview (
    base
    // {
      current = off.selected;
      enable = true;
      explicit.cleanup = false;
    }
  );
in
assert
  off.changes == {
    player = false;
    cleanup = false;
  };
assert off.retained.transfer == [ "library" ] && off.selected.library;
assert on.changes == { player = true; };
assert (preview (base // { requiredBy = { }; })).changes.transfer == false;
assert !(builtins.tryEval (preview (base // { explicit.transfer = false; }))).success;
assert !(builtins.tryEval (preview (base // { explicit.library = false; }))).success;
true
