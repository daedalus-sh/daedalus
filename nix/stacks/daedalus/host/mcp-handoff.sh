# shellcheck shell=bash
# daedalus-mcp-handoff: the operator's door to the MCP token handoff (wave
# 6.9.4, mcp-tokens.nix): `daedalus-agent access mcp <action>` with the
# store, the witness, the epoch and a login to the app's database. The
# actions, in order: enroll, stage (prints the review fingerprint), activate
# (REVIEW=<fingerprint>), and for the way back return; abort undoes a stage,
# reseal rewrites the witness from the store. The runbook is the wave's card.
#
# Parameters: STORE, WITNESS, EPOCH, OPERATOR, PSQL, DSN, ENVFILE (the app's
# database env file; its POSTGRES_PASSWORD becomes a pgpass for this run
# alone, never printed).

action=${1:-}
case "$action" in
enroll | stage | activate | abort | return | reseal) ;;
*)
  echo "usage: daedalus-mcp-handoff enroll|stage|activate|abort|return|reseal" >&2
  exit 2
  ;;
esac
if [ -z "$EPOCH" ]; then
  echo "fleet.daedalus.mcpTokens.epoch is unset: the handoff is dormant" >&2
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
dir=$(mktemp -d)
trap 'rm -rf -- "$dir"' EXIT
# pgpass escapes ':' and '\' in a field.
pass=$(grep -m1 '^POSTGRES_PASSWORD=' "$ENVFILE" | cut -d= -f2- | sed -e 's/\\/\\\\/g' -e 's/:/\\:/g')
if [ -z "$pass" ]; then
  echo "no database login in $ENVFILE" >&2
  exit 1
fi
printf '*:*:*:*:%s\n' "$pass" >"$dir/pgpass"
unset pass

env DAEDALUS_CONTROLLER_STORE="$STORE" \
  DAEDALUS_MCP_TOKEN_EPOCH="$EPOCH" \
  DAEDALUS_MCP_TOKEN_WITNESS="$WITNESS" \
  DAEDALUS_MCP_HANDOFF_PSQL="$PSQL" \
  DAEDALUS_MCP_HANDOFF_DSN="$DSN" \
  DAEDALUS_MCP_HANDOFF_PASSFILE="$dir/pgpass" \
  ${REVIEW:+DAEDALUS_MCP_HANDOFF_REVIEW="$REVIEW"} \
  daedalus-agent access mcp "$action"
