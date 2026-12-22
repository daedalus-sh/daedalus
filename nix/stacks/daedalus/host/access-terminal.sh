# shellcheck shell=bash
# daedalus-access-invite, daedalus-access-grants (enrollment.nix): an
# invitation, or the list of grants and their withdrawal, in the operator's own
# SSH terminal. The agent checks the terminal again
# (agent/src/controller/enrollment/issuance/terminal.rs).
#
# Parameters: STORE, DATA_DIR and BINDING as in access-agent.sh; VERB,
# OPERATOR_UID, and VPN (the broker's settings, for grants).

if [[ $# != 0 || $EUID != "$OPERATOR_UID" || ! -t 0 || ! -t 1 || ! -t 2 ]]; then
  echo "Run daedalus-access-$VERB without arguments in the operator's SSH terminal." >&2
  exit 1
fi
umask 077
ulimit -c 0
agent=$(command -v daedalus-agent)
exec env -i \
  "SSH_TTY=${SSH_TTY:-}" \
  "SSH_CONNECTION=${SSH_CONNECTION:-}" \
  "DAEDALUS_AGENT_DATA_DIR=$DATA_DIR" \
  "DAEDALUS_CONTROLLER_STORE=$STORE" \
  "${BINDING[@]}" \
  "${VPN[@]}" \
  "$agent" access "$VERB"
