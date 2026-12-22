# Commit site/nodes.json as the controller rendered it (wave 6.3.3): the root
# helper's `nodes-file` verb, asked only by the controller's
# `nodes.write_file` (agent src/controller/api/), which renders the bytes from
# the app's nodes table with controller-core and refuses this verb to
# `root.run`. No rebuild: what nix reads from the file takes the next Apply,
# which rebuilds when the file moved since the running generation (the Apply, agent controller/apply_run.rs).
#
# The payload is `{actor, summary, base, sha256, file}`: the bytes, their
# digest, and `base`, the digest of the committed file the app read before it
# read the rows (`absent` for no file). Everything happens under the rebuild
# lock every committer and rebuilder of the configuration repository holds,
# and the site lock, and in this order:
#
#   1. the checkout: a git work tree on a branch, no merge, rebase,
#      cherry-pick or index lock in progress, nothing staged or modified under
#      site/ but nodes.json;
#   2. nodes.json itself: clean, or this verb's own interrupted write (the
#      marker in $PREV_DIR names its digest), which is finished when it is
#      these bytes and put back when it is not; any other change is a hand
#      edit, and refused;
#   3. the base: HEAD's nodes.json is still the one the rows were read
#      after, or the run is refused `stale:` and the app reads both again;
#   4. the write: previous bytes kept, the new written and staged, and ONE
#      path committed (`git commit -- site/nodes.json`), whatever else the
#      index holds; HEAD's blob checked against the digest. A failure puts
#      the previous bytes back.
#
# Then the locks go, and the push is best-effort. The last word is
# `committed <commit>` or `unchanged` (`done`), or a refusal; agent
# controller/api/mod.rs `nodes_file_outcome` reads it.

set -euo pipefail

REQ_ID="$(run_id)" || exit 1
PAYLOAD="$(mktemp)"
NEW="$(mktemp)"
trap 'rm -f "$PAYLOAD" "$NEW"' EXIT
run_payload >"$PAYLOAD"
echo "nodes-file: run $REQ_ID"

# The marker of a write this verb started and has not committed: the digest
# of the bytes it wrote. Operator-owned in $PREV_DIR, which no container
# reaches (host/site-lib.sh).
PENDING="$PREV_DIR/nodes-file.pending"

digest() { sha256sum | cut -d' ' -f1; }

exec 9>"$LOCKFILE"
flock -w 1200 9 || refuse "the rebuild lock was held for 20 minutes (an Apply, an update or a rebuild by hand); nothing was written"
site_lock 120 || refuse "a site write held $SITE_LOCK for 2 minutes; nothing was written"

# --- the request ------------------------------------------------------------
INVALID="$(jq -r '
  if (.file | type) != "string" then "no file"
  elif (.sha256 | type) != "string" or (.sha256 | test("^[0-9a-f]{64}$") | not) then "no sha256"
  elif (.base | type) != "string" or (.base | test("^([0-9a-f]{64}|absent)$") | not) then "no base"
  elif (.actor | type) != "string" or (.actor | length) == 0 then "no actor"
  else "" end' "$PAYLOAD" 2>/dev/null || echo "not JSON")"
[ -z "$INVALID" ] || refuse "the request is not one: $INVALID"
jq -j '.file' "$PAYLOAD" >"$NEW"
SHA="$(jq -r .sha256 "$PAYLOAD")"
BASE="$(jq -r .base "$PAYLOAD")"
ACTOR="$(jq -r .actor "$PAYLOAD")"
SUMMARY="$(jq -r '.summary // "" | if . == "" then "update" else . end' "$PAYLOAD" | head -c 400)"
[ "$(digest <"$NEW")" = "$SHA" ] || refuse "the file is not the digest it was planned with"
# Schema 1, the machines; schema 2 (Daedalus 1.0 wave 6.6.6), the same and the
# model bindings. What a binding holds is the controller's to check.
jq -e '(.nodes | type) == "array" and ((.schemaVersion == 1 and has("bindings") == false) or (.schemaVersion == 2 and (.bindings | type) == "object"))' "$NEW" >/dev/null 2>&1 ||
  refuse "the file is not a v1 or v2 nodes document"

# --- 1. the checkout --------------------------------------------------------
TOP="$(site_toplevel)"
[ -n "$TOP" ] || refuse "$SITE_DIR is not in a git work tree"
git_op "$TOP" symbolic-ref -q HEAD >/dev/null || refuse "the checkout's HEAD is detached"
GIT_DIR_ABS="$(git_op "$TOP" rev-parse --absolute-git-dir)"
for m in MERGE_HEAD CHERRY_PICK_HEAD REVERT_HEAD rebase-merge rebase-apply index.lock; do
  [ ! -e "$GIT_DIR_ABS/$m" ] || refuse "a git operation is in progress in the checkout ($m); nothing was written"
done
REL="$(git_op "$SITE_DIR" rev-parse --show-prefix)nodes.json"
OTHER="$(git_op "$TOP" status --porcelain=v1 --untracked-files=no -- "$SITE_DIR" |
  cut -c4- | grep -vxF "$REL" | head -5 | tr '\n' ' ' || true)"
[ -z "$OTHER" ] || refuse "unexpected changes under site/ (${OTHER% }); commit or restore them first"

# --- 2. nodes.json itself ---------------------------------------------------
if [ -n "$(git_op "$TOP" status --porcelain=v1 -- "$REL")" ]; then
  WORK=""
  [ ! -f "$SITE_DIR/nodes.json" ] || WORK="$(read_as_operator "$SITE_DIR/nodes.json" | digest)"
  MINE=""
  [ ! -f "$PENDING" ] || MINE="$(read_as_operator "$PENDING")"
  if [ -n "$MINE" ] && [ "$WORK" = "$MINE" ]; then
    if [ "$WORK" = "$SHA" ]; then
      echo "nodes-file: finishing an interrupted write of these bytes"
      RESUME=yes
    else
      echo "nodes-file: putting back an interrupted write of other bytes"
      site_restore nodes.json
      as_operator rm -f -- "$PENDING"
      [ -z "$(git_op "$TOP" status --porcelain=v1 -- "$REL")" ] ||
        refuse "an interrupted write of site/nodes.json could not be put back; restore it by hand"
    fi
  else
    refuse "site/nodes.json has changes no writer committed (a hand edit?); commit or restore them first"
  fi
else
  as_operator rm -f -- "$PENDING"
fi

# --- 3. the base ------------------------------------------------------------
if git_op "$TOP" cat-file -e "HEAD:$REL" 2>/dev/null; then
  COMMITTED="$(git_op "$TOP" cat-file blob "HEAD:$REL" | digest)"
else
  COMMITTED=absent
fi
[ "$COMMITTED" = "$BASE" ] || refuse "stale: site/nodes.json at HEAD is not the base the rows were read after"
if [ "$COMMITTED" = "$SHA" ] && [ "${RESUME-}" != yes ]; then
  verb_done unchanged
  exit 0
fi

# --- 4. the write -----------------------------------------------------------
if [ "${RESUME-}" != yes ]; then
  site_backup nodes.json || refuse "could not keep the previous bytes of nodes.json; nothing was written"
  printf '%s' "$SHA" | as_operator_fn op_publish "$PENDING" 0600 bytes ||
    refuse "could not mark the write; nothing was written"
  if ! site_put nodes.json "$NEW"; then
    site_restore nodes.json
    as_operator rm -f -- "$PENDING"
    refuse "could not write nodes.json into $SITE_DIR; the previous bytes are back"
  fi
fi
undo() {
  site_restore nodes.json
  as_operator rm -f -- "$PENDING"
}
if ! git_op "$TOP" add -- "$REL"; then
  undo
  exit 1
fi
if ! git_op "$TOP" -c "user.name=$(commit_name)" -c "user.email=$(commit_email)" \
  commit -q -m "nodes: $SUMMARY" -m "Written by daedalus for $(commit_actor "$ACTOR")." -- "$REL"; then
  undo
  echo "nodes-file: git commit failed; the previous bytes are back" >&2
  exit 1
fi
COMMIT="$(git_op "$TOP" rev-parse HEAD)"
as_operator rm -f -- "$PENDING"
[ "$(git_op "$TOP" cat-file blob "HEAD:$REL" | digest)" = "$SHA" ] || {
  echo "nodes-file: $COMMIT does not hold the planned bytes; check it by hand" >&2
  exit 1
}

# --- the push, after the locks ----------------------------------------------
exec 7>&- 9>&-
if git_op "$TOP" rev-parse --abbrev-ref --symbolic-full-name '@{upstream}' >/dev/null 2>&1; then
  git_op "$TOP" push -q >/dev/null 2>&1 || echo "nodes-file: push failed (the commit is local only)"
fi
verb_done "committed $COMMIT"
