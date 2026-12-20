# shellcheck shell=bash
# matrix-linkedin-link — log the operator's LinkedIn account into the bridge
# (or out of it), from a terminal on the box. The body of the wrapper in
# stacks/matrix/matrix.nix (which prepends `set -euo pipefail`).
#
# Parameters (from the wrapper): OPERATOR, RUNTIME_DIR, CONTAINER, STATUS_BIN
# (the helper's store path: the image sets no PATH).
#
#   matrix-linkedin-link password   email or phone, password, then the code
#                                   LinkedIn sends (or approve in its app)
#   matrix-linkedin-link cookies    paste a request copied from Chrome
#   matrix-linkedin-link logout
#
# The login runs inside matrix-status (the only thing that reaches the
# bridge's provisioning API on the namespace's loopback), which asks for what
# the bridge needs on this terminal: the password without echo. Nothing typed
# here is stored or logged by this command; it goes to the bridge. Runs as the
# operator, or as root (then as the operator).

usage() {
  echo "usage: matrix-linkedin-link password | cookies | logout" >&2
  exit 2
}
[ $# -eq 1 ] || usage
case "$1" in
  password | cookies) cmd=(link linkedin "$1") ;;
  logout) cmd=(logout linkedin) ;;
  *) usage ;;
esac
if [ "$1" != logout ] && ! [ -t 0 ]; then
  echo "matrix-linkedin-link: run it in a terminal; it asks for what LinkedIn needs" >&2
  exit 2
fi

cd /
tty=()
[ -t 0 ] && tty=(-it)
if [ "$(id -u)" = 0 ]; then
  exec runuser -u "$OPERATOR" -- env XDG_RUNTIME_DIR="$RUNTIME_DIR" podman exec "${tty[@]}" "$CONTAINER" "$STATUS_BIN" "${cmd[@]}"
fi
exec podman exec "${tty[@]}" "$CONTAINER" "$STATUS_BIN" "${cmd[@]}"
