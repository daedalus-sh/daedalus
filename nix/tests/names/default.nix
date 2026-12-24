# The files that cannot read agent/names/names.json agree with it (check.sh).
{ pkgs, engine }:
pkgs.runCommand "names" { nativeBuildInputs = [ pkgs.jq ]; } ''
  bash ${./check.sh} ${engine}
  touch $out
''
