# shellcheck shell=bash
# `access_agent <verb...>`: runs `daedalus-agent access <verb...>` as the
# operator, with the controller's own settings and nothing else, for the
# host's halves of the browser sign-in (access.nix, recovery.nix).
#
# Parameters (daedalus-lib.nix `accessVars`): STORE (the controller's
# store), DATA_DIR (its data dir, where its identity is), OPERATOR (who owns
# both), SITE (the control plane's origin), BINDING (the controller's own
# DAEDALUS_ENROLLMENT_* and DAEDALUS_MCP_TOKEN_* settings: the store opens
# only with the first, the MCP steps need the second).

access_agent() {
  local agent run
  agent=$(command -v daedalus-agent)
  run=(env -i
    "DAEDALUS_CONTROLLER_STORE=$STORE"
    "DAEDALUS_AGENT_DATA_DIR=$DATA_DIR"
    "DAEDALUS_SITE=$SITE"
    "${BINDING[@]}"
    "$agent" access "$@")
  umask 077
  ulimit -c 0
  if [ "$(id -un)" = "$OPERATOR" ]; then
    "${run[@]}"
  elif [ "$(id -u)" -eq 0 ]; then
    # The store and the witness are the operator's: open them as them,
    # never as root, so every file keeps its owner.
    setpriv --reuid="$OPERATOR" --regid="$(id -g "$OPERATOR")" --init-groups -- \
      "${run[@]}"
  else
    echo "run this as $OPERATOR, or with sudo" >&2
    return 1
  fi
}
