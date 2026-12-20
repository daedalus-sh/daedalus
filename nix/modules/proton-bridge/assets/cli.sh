# shellcheck shell=bash
# proton-bridge-cli — Bridge's interactive shell, for the one-time login and
# the settings only the shell can change. The body of the wrapper in
# stacks/proton-bridge/proton-bridge.nix (which prepends `set -euo pipefail`).
#
# Parameters (from the wrapper): UNIT, OPERATOR, RUNTIME_DIR, IMAGE,
# IMAGE_STREAM, and RUN_ARGS — an array: the service's own user, mount, env
# file and hardening, so the shell sees exactly the state the service does.
#
# Bridge allows one instance per state directory, so the service stops for
# the session and starts again on the way out, however the session ends.
# The network is podman's default (pasta), unfenced: the session is attended,
# and it needs nothing but Proton's API.

[ "$(id -u)" = 0 ] || {
  echo "proton-bridge-cli: run it with sudo" >&2
  exit 1
}
[ -t 0 ] || {
  echo "proton-bridge-cli: needs a terminal" >&2
  exit 1
}

cd /
as_operator() { runuser -u "$OPERATOR" -- env XDG_RUNTIME_DIR="$RUNTIME_DIR" "$@"; }

systemctl stop "$UNIT"
trap 'systemctl start "$UNIT"' EXIT

# The image may have been pruned while the service was down. Streaming it
# prints a line per layer, so only when it is missing, and quietly.
as_operator podman image exists "$IMAGE" ||
  "$IMAGE_STREAM" 2>/dev/null | as_operator podman load -q >/dev/null
as_operator podman run --rm -it --name proton-bridge-cli "${RUN_ARGS[@]}" "$IMAGE" cli
