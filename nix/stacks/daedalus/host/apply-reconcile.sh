# What became of an Apply the controller started and nobody saw end
# (Daedalus 1.0 wave 6.5.4): the root helper's `apply-reconcile`, asked only
# by the controller's `apply.run` (agent controller/api/apply.rs) before it
# plans the next one. Reads only.
#
# The payload is `{operation, base}`: the operation's sixteen-hex id, which
# the Apply (agent controller/apply_run.rs) writes into its commit as a `Daedalus-Operation:` trailer,
# and the base the plan was read against (`{head, files}`). Under the rebuild
# lock, so no Apply is half-way through its commit, the commits after the
# base are searched for the trailer:
#
#   none             `absent`: the run wrote nothing that stayed (it never
#                    began, was refused, or ran with the commit switch off)
#   one              `committed <commit> built|unbuilt`: the commit landed;
#                    `built` when the running generation's configuration
#                    revision holds it
#   two or more      `absent`: the run committed and its rollback committed
#                    the restore (agent controller/apply_run.rs, its rollback)
#
# The last word is the controller's to read (apply.rs `reconciled`).

set -euo pipefail

REQ_ID="$(run_id)" || exit 1
PAYLOAD="$(mktemp)"
trap 'rm -f "$PAYLOAD"' EXIT
run_payload >"$PAYLOAD"
echo "apply-reconcile: run $REQ_ID"

OPERATION="$(jq -r 'if (.operation | type) == "string" then .operation else "" end' "$PAYLOAD")"
[[ "$OPERATION" =~ ^[0-9a-f]{16}$ ]] || refuse "the payload names no operation"
BASE="$(jq -r 'if (.base.head | type) == "string" then .base.head else "" end' "$PAYLOAD")"

exec 9>"$LOCKFILE"
flock -w 60 9 || refuse "busy: another rebuild has held $LOCKFILE for a minute"

TOP="$(site_toplevel)"
if [ -z "$TOP" ]; then
  verb_done absent
  exit 0
fi

RANGE=HEAD
if [[ "$BASE" =~ ^([0-9a-f]{40}|[0-9a-f]{64})$ ]] &&
  git_op "$TOP" merge-base --is-ancestor "$BASE" HEAD 2>/dev/null; then
  RANGE="$BASE..HEAD"
fi
mapfile -t HITS < <(git_op "$TOP" log -n 3 --format=%H --fixed-strings \
  --grep="Daedalus-Operation: $OPERATION" "$RANGE")

if [ "${#HITS[@]}" -ne 1 ]; then
  verb_done absent
  exit 0
fi
COMMIT="${HITS[0]}"
REV="$(/run/current-system/sw/bin/nixos-version --configuration-revision 2>/dev/null || true)"
REV="${REV%-dirty}"
if [ -n "$REV" ] && git_op "$TOP" merge-base --is-ancestor "$COMMIT" "$REV" 2>/dev/null; then
  verb_done "committed $COMMIT built"
else
  verb_done "committed $COMMIT unbuilt"
fi
