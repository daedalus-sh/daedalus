# Stand in only for nixos-rebuild. Activate genuine VM generations.
set -euo pipefail
test "$#" = 3 && test "$2" = --flake || exit 1
live=/srv/fixture
proof=/run/vm-proof
old=$(readlink -f /run/booted-system)
new=$(readlink -f "$old/specialisation/candidate")
case "$3" in
path:/*#machine)
  test "$1" = build
  stage=${3#path:}
  stage=${stage%#machine}
  jq -e '.version==2 and .annotations=={} and .roles=={}' "$stage/site/infrastructure.json" >/dev/null
  cmp "$stage/site/site.json" "$live/site/site.json"
  jq -e '.version==1' "$live/site/infrastructure.json" >/dev/null
  ! cmp -s "$stage/flake.lock" "$live/flake.lock" || exit 1
  echo staged >>"$proof"
  echo "$new"
  exit 0
  ;;
git+file:///srv/fixture\?rev=*#machine)
  repo=(runuser -u fixture -- git -C "$live")
  rev=$("${repo[@]}" rev-parse HEAD)
  test "$3" = "git+file://$live?rev=$rev#machine"
  test "$("${repo[@]}" diff --name-only HEAD^ HEAD)" = $'flake.lock\nsite/infrastructure.json'
  version=$(jq -r '.version' "$live/site/infrastructure.json")
  case "$version" in
    1) target=$old ;;
    2) target=$new ;;
    *) exit 2 ;;
  esac
  ;;
*) exit 2 ;;
esac
echo "$1:$version" >>"$proof"
case "$1" in
build)
  test "$(< /run/vm-case)" != 4
  echo "$target"
  ;;
switch)
  if [ "$version" = 2 ] && [ "$(grep -cx switch:2 "$proof")" = 1 ]; then
    runuser -u fixture -- engine-vm-session revoke "$(< /run/vm-case)"
  fi
  "$target/bin/switch-to-configuration" test
  test "$(readlink -f /run/current-system)" = "$target"
  ;;
*) exit 3 ;;
esac
