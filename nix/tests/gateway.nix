{ lib }:
let
  render = import ../providers/litellm {
    pkgs.writeText = _: text: builtins.hashString "sha256" text;
    mkRootlessContainer = lib.id;
  };
  base = {
    image = "example";
    settings = "model_list: []\n";
  };
  make =
    n:
    render (
      base // { connectors = lib.concatStrings (lib.genList (i: "connector-${toString i}\n") n); }
    );
  zero = make 0;
  one = make 1;
  two = make 2;
in
assert zero.environmentFiles == [ ] && zero.environment == { LITELLM_OFFLINE_MODE = "true"; };
assert zero.volumes != one.volumes && one.volumes != two.volumes;
assert removeAttrs zero [ "volumes" ] == removeAttrs two [ "volumes" ];
assert !(builtins.tryEval (render (base // { port = 65536; }))).success;
true
