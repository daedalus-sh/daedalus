# The version-update agent's verifier for the T3 Code pin (t3code.nix,
# fleet.versionPins): the switch must have INSTALLED the new build. Run as
# root with NEW_VERSION in the environment.
#
# Installed, not running: the server is deliberately not restarted by a
# switch (its threads are its children), so the running version moves at the
# next restart, which the page offers. Read from the store path the system
# profile links, so nothing is executed as root.
: "${NEW_VERSION:?}"
target="$(readlink -f /run/current-system/sw/bin/t3)"
case "$target" in
*"-t3code-$NEW_VERSION/"*)
  echo "installed: $target"
  ;;
*)
  echo "the system profile's t3 is $target, not $NEW_VERSION" >&2
  exit 1
  ;;
esac
