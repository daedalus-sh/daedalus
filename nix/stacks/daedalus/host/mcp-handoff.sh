# shellcheck shell=bash
# daedalus-mcp-handoff: the operator's door to the MCP token family's two
# verbs (mcp-tokens.nix): `daedalus-agent access mcp <action>` with the
# store, the witness and the epoch. `init` gives a host that never held the
# tokens an empty family, the controller's; `reseal` rewrites the witness
# from the store. 6.9.4's Postgres steps went with the app's table (6.9.5).
#
# Parameters: STORE, WITNESS, EPOCH, OPERATOR.

action=${1:-}
case "$action" in
init | reseal) ;;
*)
  echo "usage: daedalus-mcp-handoff init|reseal" >&2
  exit 2
  ;;
esac
if [ -z "$EPOCH" ]; then
  echo "fleet.daedalus.mcpTokens.epoch is unset: there is no token family" >&2
  exit 1
fi
if [ "$(id -u)" -eq 0 ]; then
  # The store and the witness are the operator's: run as them, never as
  # root, so the files keep their owner.
  exec setpriv --reuid="$OPERATOR" --regid="$(id -g "$OPERATOR")" --init-groups -- "$0" "$@"
fi
if [ "$(id -un)" != "$OPERATOR" ]; then
  echo "run this as $OPERATOR, or with sudo" >&2
  exit 1
fi

umask 077
env DAEDALUS_CONTROLLER_STORE="$STORE" \
  DAEDALUS_MCP_TOKEN_EPOCH="$EPOCH" \
  DAEDALUS_MCP_TOKEN_WITNESS="$WITNESS" \
  daedalus-agent access mcp "$action"
