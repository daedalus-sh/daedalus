# shellcheck shell=bash
# The console code's mint (wave 6.4.4, recovery.nix), shared by the SSH verb
# and the root unit that prints it on the box's screen. `mint` prints the
# code, the page and the owners' names on stdout, and nothing else learns
# the code: the controller's store keeps its digest.
#
# Parameters: STORE (the controller's store), DATA_DIR (its data dir, where
# its identity is), OPERATOR (who owns both), SITE (the control plane's
# origin), MODE (fleet.daedalus.browserSignIn), BINDING (the controller's
# own DAEDALUS_ENROLLMENT_* settings: the store is guarded once enrollment
# is Rust's, and opens only with them).

mint() {
  local agent run
  agent=$(command -v daedalus-agent)
  run=(env -i
    "DAEDALUS_WEB_SIGNIN=$MODE"
    "DAEDALUS_CONTROLLER_STORE=$STORE"
    "DAEDALUS_AGENT_DATA_DIR=$DATA_DIR"
    "DAEDALUS_SITE=$SITE"
    "${BINDING[@]}"
    "$agent" access console)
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
