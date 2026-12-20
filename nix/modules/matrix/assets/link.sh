# shellcheck shell=bash
# matrix-whatsapp-link — link (or unlink) the operator's WhatsApp account to
# the bridge, from a terminal. The body of the wrapper in
# stacks/matrix/matrix.nix (which prepends `set -euo pipefail`).
#
# Parameters (from the wrapper): OPERATOR, RUNTIME_DIR, CONTAINER, STATUS_BIN
# (the helper's store path: the image sets no PATH).
#
#   matrix-whatsapp-link qr
#   matrix-whatsapp-link phone +<international number>
#   matrix-whatsapp-link logout
#
# The login runs inside matrix-status (the only thing that reaches the
# bridge's provisioning API on the namespace's loopback), which prints one
# `<kind> <text>` line per step; this draws them. Runs as the operator, or as
# root (then as the operator).

usage() {
  echo "usage: matrix-whatsapp-link qr | phone +<international number> | logout" >&2
  exit 2
}
[ $# -ge 1 ] || usage
case "$1" in
  qr) cmd=(link whatsapp qr) ;;
  phone)
    [ $# -eq 2 ] || usage
    cmd=(link whatsapp phone "$2")
    ;;
  logout) cmd=(logout whatsapp) ;;
  *) usage ;;
esac

cd /
podman_() {
  if [ "$(id -u)" = 0 ]; then
    runuser -u "$OPERATOR" -- env XDG_RUNTIME_DIR="$RUNTIME_DIR" podman "$@"
  else
    podman "$@"
  fi
}

podman_ exec "$CONTAINER" "$STATUS_BIN" "${cmd[@]}" | while IFS=' ' read -r kind text; do
  case "$kind" in
    qr)
      [ -t 1 ] && clear
      printf '%s' "$text" | qrencode -t ANSIUTF8 -m 2
      echo "WhatsApp on the phone: Settings › Linked devices › Link a device, and scan."
      echo "A new code every 20 seconds; Ctrl-C cancels."
      ;;
    code)
      echo
      echo "  Pairing code:  $text"
      echo
      echo "WhatsApp on the phone: Linked devices › Link a device › Link with phone number instead,"
      echo "then type the code. Ctrl-C cancels."
      ;;
    info) ;;
    done)
      echo "Linked (${text:-done}). The bridge now syncs your chats; Communications › Matrix shows it."
      ;;
    error)
      echo "matrix-whatsapp-link: $text" >&2
      ;;
    *) echo "$kind $text" ;;
  esac
done
