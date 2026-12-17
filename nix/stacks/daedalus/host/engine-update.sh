# Move the engine's pin — the configuration's `daedalus` flake input — and
# rebuild onto it.
#
# The sibling of host/image-update.sh, aimed at flake.lock instead of a `.nix`
# file. An image update rewrites a digest and rebuilds; this one asks nix to
# re-resolve ONE input, and rebuilds. Everything else is the same shape, on
# purpose: build before anything is committed, one retry on the switch, verify
# that the thing being updated actually came back, revert rather than reset
# when it did not, push last and best-effort. The root helper's `engine-update`
# verb (engine-update.nix), one run at a time. The `claude-code-update` verb
# names this unit too: such a run is the pin (host/claude-code-update.sh, its
# own script and status) and then, when it moved the pin, this rebuild.
#
# ── what "latest" means ───────────────────────────────────────────────────
#
# The input is read out of the lock, never assumed. The reference arrangement
# is `git+file://<clone>?ref=main`: the engine's own working clone on this
# box, which the running control plane is bind-mounted from. There "latest"
# is that clone's `main` after a fast-forward from origin, and the clone is
# moved HERE, as the operator, before nix is asked — `nix flake update` reads
# commits, so a fetch that never touched the branch would resolve to what was
# already pinned. A `github:` input (the published engine, tag-pinning
# deferred) needs no clone step: nix resolves the branch head itself.
#
# One branch, `main`, always. A clone whose branch has commits that are not
# on origin is DIVERGED, and this refuses it rather than deciding what to do
# with the operator's unpushed work: push them, then update. A dirty working
# tree is fine — git refuses the fast-forward only if it would touch a dirty
# file, and then this refuses with git's reason.
#
# ── what makes this refuse before it starts ───────────────────────────────
#
# An engine override (site.json `developer.engineOverride`, host/lib.sh's
# site_engine_override). While it is set every Apply builds from a local tree
# with `--override-input` and the lock untouched, so the running system is
# not the pinned engine at all; moving the pin under it would commit a rev
# that nothing is running and that the next Apply would not build. The app
# refuses the request first (host/engine-flow.ts); this is the one that
# holds.
#
# A dirty flake.lock, for the reason platform/autoupgrade gives: the restore
# on a failed build and the commit on a successful one both assume the lock
# was clean when this started.
#
# ── verifying ─────────────────────────────────────────────────────────────
#
# "It came back" means the control plane answers its own health path at its
# published address, through the reverse proxy on the LAN address — the same
# request an operator makes by hand after a rebuild. Polled rather than
# checked once: an engine commit that touches the container's definition
# restarts it, and a dev-server start reinstalls its dependencies first,
# which takes minutes on a cold cache. Past the budget the lock commit is
# reverted and the box switched back onto the previous engine.
#
# Runs as root, because only root can `nixos-rebuild switch`. Every git call —
# in the configuration and in the clone — and `nix flake update` drop to the
# operator with setpriv: both trees are theirs, and one root-owned object
# under .git is the "unable to open loose object" push failure. The status
# and the log are root's, in $VERBS_DIR, which the container reads and cannot
# write.

set -euo pipefail

STATUS="$VERBS_DIR/engine-update-status.json"
LOGFILE="$VERBS_DIR/engine-update-last.log"

# The flake input this agent moves. The lock is read for it by name, so a
# configuration that calls the engine something else fails validating with
# the name rather than moving the wrong input.
INPUT=daedalus

# `from` is what the lock held when the run started, `to` what it moved to —
# published from the moment each is known, so the page can name the move
# while it happens. Equal on a no-op.
FROM_REV=""
TO_REV=""

write_status() {
  write_json_atomic "$STATUS" <<EOF
{"id":"$REQ_ID","state":"$1","phase":"$2","error":$(jq -Rn --arg e "${3-}" '$e'),"from":"$FROM_REV","to":"$TO_REV","startedAt":"$STARTED_AT","finishedAt":"$(date -Is)","commit":"${COMMIT_SHA-}"}
EOF
}

fail() {
  write_status failed "$1" "$2"
  echo "engine update failed at $1: $2" >&2
  exit 1
}

# Captured BEFORE rollback runs, for the reason apply.sh spells out: rollback
# appends its own successful switch to this same log, and a tail taken
# afterwards shows a success with the real error scrolled out of the window.
errtail() {
  log_errtail "$LOGFILE"
}

# The run (host/lib.sh run_id, run_payload).
REQ_ID="$(run_id)" || exit 1
REQ_JSON="$(run_payload)"
STARTED_AT="$(date -Is)"
COMMIT_SHA=""

ACTOR="$(jq -r '.actor // "daedalus"' <<<"$REQ_JSON")"

# The trace's header (host/update-trace.sh), before the pin of a Claude Code
# run: such a run is one plan, the pin and then this rebuild.
if trace_on; then
  if [ "$(run_verb)" = claude-code-update ]; then trace_kind=claude-code; else trace_kind=engine; fi
  trace_header '{kind: $k, id: $id, request: {actor: $a}, site: $s, url: $u}' \
    --arg k "$trace_kind" --arg id "$REQ_ID" --arg a "$ACTOR" \
    --argjson s "$(trace_site "$(site_engine_override)")" --arg u "https://${CONTROL_PLANE_HOST-}${HEALTH_PATH-}"
fi

# A Claude Code pin: the pin first, and the rebuild only when it moved it.
# One unit for both halves, so the helper's one lock and one busy check cover
# the pair — an engine update asked meanwhile is refused — and the run is one
# run to follow. The pin's refusal or failure is the run's.
if [ "$(run_verb)" = claude-code-update ]; then
  "$CLAUDE_CODE_PIN" || exit
  pinned="$(jq -r --arg id "$REQ_ID" 'select(.id == $id) | "\(.state)/\(.phase)"' \
    "$VERBS_DIR/claude-code-update-status.json" 2>/dev/null || true)"
  [ "$pinned" = done/complete ] || exit 0
fi

# System nix, not pkgs.nix, as the operator: platform/autoupgrade's reason —
# the running nix honors /etc/gitconfig's safe.directory for the
# operator-owned checkout, and a mismatched pkgs.nix trips libgit2's ownership
# check and fails the unit.
nix_() {
  "$SETPRIV" --reuid="$OPERATOR_USER" --regid="$OPERATOR_GROUP" --init-groups --inh-caps=-all \
    "$ENV_BIN" HOME="$OPERATOR_HOME" \
    /run/current-system/sw/bin/nix "$@"
}

# The lock's node for $INPUT, as JSON, read as the operator. Prints nothing
# when the lock has no such input.
lock_node() {
  { read_as_operator "$FLAKE/flake.lock" 2>/dev/null || true; } |
    jq -c --arg i "$INPUT" '.nodes[.nodes.root.inputs[$i] // ""] // empty' 2>/dev/null || true
}

# --- validate -------------------------------------------------------------
write_status running validating ""

override="$(site_engine_override)"
[ -z "$override" ] ||
  fail validating "clear the engine override first: the running system is built from the engine clone, not from the pinned engine (site.json developer.engineOverride, Settings › Developer)"

# What the updaters read at once (agent/updates engine::Facts), before the
# checks below take them one at a time.
if trace_on; then
  t_exists=false t_clean=false t_git=false
  [ -f "$FLAKE/flake.lock" ] && t_exists=true
  [ "$t_exists" = true ] && git_op "$FLAKE" diff --quiet -- flake.lock && t_clean=true
  t_node="$(lock_node)"
  t_url="$(jq -r '.original.url // ""' <<<"${t_node:-null}" 2>/dev/null || true)"
  case "$t_url" in file://*) [ -d "${t_url#file://}/.git" ] && t_git=true ;; esac
  trace_step '{effect: "inspect-engine-input"}' \
    '{reply: "engine", value: {lock_exists: $e, lock_clean: $c, node: (if $n == "" then null else ($n | fromjson | {rev: (.locked.rev // ""), kind: (.original.type // ""), url: (.original.url // ""), reference: (.original.ref // null), clone_is_git: $g}) end)}}' \
    --argjson e "$t_exists" --argjson c "$t_clean" --arg n "$t_node" --argjson g "$t_git"
fi

[ -f "$FLAKE/flake.lock" ] || fail validating "$FLAKE has no flake.lock"
if ! git_op "$FLAKE" diff --quiet -- flake.lock; then
  fail validating "flake.lock has uncommitted changes in $FLAKE — commit or restore it first"
fi

node="$(lock_node)"
[ -n "$node" ] || fail validating "flake.lock in $FLAKE has no '$INPUT' input"
FROM_REV="$(jq -r '.locked.rev // ""' <<<"$node")"
[ -n "$FROM_REV" ] || fail validating "the '$INPUT' input is not locked to a rev"

# What kind of input, and therefore where "latest" comes from. The original
# (as written in flake.nix) rather than the locked form: the locked url of a
# git input is the same string, and the ref is only in the original.
kind="$(jq -r '.original.type // ""' <<<"$node")"
url="$(jq -r '.original.url // ""' <<<"$node")"
REF="$(jq -r '.original.ref // "main"' <<<"$node")"
CLONE=""
case "$kind" in
git)
  case "$url" in
  file://*) CLONE="${url#file://}" ;;
  *) fail validating "the '$INPUT' input is a git url this agent does not fast-forward ($url); only a local clone (file://) or a github: input" ;;
  esac
  [ -d "$CLONE/.git" ] || fail validating "$CLONE (the '$INPUT' input's clone) is not a git checkout"
  ;;
github) ;;
*) fail validating "the '$INPUT' input is of type '$kind'; this agent moves a git+file clone or a github: input" ;;
esac

# --- serialise against every other rebuild --------------------------------
# The shared lock, same as apply.sh and image-update.sh: overlapping
# activations and interleaved commits on one repo are how this box ends up
# matching neither branch. Waits rather than fails; released when fd 9 closes
# at exit, including on failure.
exec 9>"$LOCKFILE"
write_status running waiting ""
rc=0
flock -w 1200 9 || rc=$?
trace_step '{effect: "acquire-rebuild-lock"}' "$(trace_rc "$rc" "timed out")"
if [ "$rc" -ne 0 ]; then
  fail waiting "another rebuild held $LOCKFILE for 20 minutes (flake-autoupgrade, or a manual nixos-rebuild). Nothing was changed."
fi

log_reset "$LOGFILE"

# --- fetch ----------------------------------------------------------------
# The clone's branch, brought up to origin — fast-forward only. Nothing here
# checks out, resets or merges: a dirty tree is left as found, and git refuses
# the fast-forward itself if an incoming commit would touch a dirty file.
#
# Under the workspace lock (host/lib.sh lock_workspaces_root): the clone is
# also a workspace, which the 30-minute sync and the clone verb move under it.
# Released once the branch is where it is going.
write_status running fetching ""
# A step in the clone, as the updaters name it: $1 the effect, $2 its reply.
trace_clone() {
  trace_step "{effect: \"$1\", clone: \$c, branch: \$b}" "$2" --arg c "$CLONE" --arg b "$REF" "${@:3}"
}
if [ -n "$CLONE" ]; then
  rc=0
  lock_workspaces_root || rc=$?
  trace_step '{effect: "acquire-workspace-lock"}' "$(trace_rc "$rc" "timed out")"
  [ "$rc" -eq 0 ] ||
    fail fetching "the workspace lock under $WORKSPACES_DIR was held for 10 minutes (a workspace sync or clone) — nothing was changed"

  current="$(git_op "$CLONE" rev-parse --abbrev-ref HEAD 2>/dev/null || true)"
  trace_step '{effect: "clone-branch", clone: $c}' '{reply: "text", value: $b}' --arg c "$CLONE" --arg b "$current"
  [ "$current" = "$REF" ] ||
    fail fetching "the clone $CLONE is on '${current:-?}', not '$REF' (the branch the '$INPUT' input names) — check it out first"

  if ! log_run "$LOGFILE" git_op "$CLONE" fetch --quiet --prune origin "$REF"; then
    fetch_error="$(errtail)"
    trace_clone fetch-clone '{reply: "err", value: $e}' --arg e "$fetch_error"
    fail fetching "could not fetch origin/$REF in $CLONE — $fetch_error"
  fi
  trace_clone fetch-clone '{reply: "ok"}'

  # Diverged: local commits that origin does not have. Refused, never
  # merged or rebased — those are the operator's commits, and "one branch,
  # main, always" means they belong on origin before anything pins them.
  ahead="$(git_op "$CLONE" rev-list --count "origin/$REF..$REF" 2>/dev/null || echo "?")"
  trace_clone ahead '{reply: "text", value: $n}' --arg n "$ahead"
  [ "$ahead" = 0 ] ||
    fail fetching "the clone's $REF has $ahead commit(s) that are not on origin/$REF — push them first (one branch, main, always), then update"

  if ! log_run "$LOGFILE" git_op "$CLONE" merge --ff-only --quiet "origin/$REF"; then
    ff_error="$(errtail)"
    trace_clone fast-forward '{reply: "err", value: $e}' --arg e "$ff_error"
    fail fetching "could not fast-forward $REF in $CLONE — $ff_error"
  fi
  trace_clone fast-forward '{reply: "ok"}'
  exec 8<&-
  trace_step '{effect: "release-workspace-lock"}' '{reply: "ok"}'
fi

# --- resolve --------------------------------------------------------------
# `nix flake update <input>`: re-resolve this one input to its branch head
# and rewrite the lock. The lock is what nixos-rebuild reads, so nothing has
# changed on the box yet — and if the lock did not move, nothing will.
write_status running resolving ""
# `git checkout -- flake.lock`, traced; a failure ends the run as `set -e`
# always did.
restore_lock() {
  local rc=0
  git_op "$FLAKE" checkout -- flake.lock || rc=$?
  trace_step '{effect: "restore-lock"}' "$(trace_rc "$rc" "checkout failed")"
  [ "$rc" -eq 0 ] || exit "$rc"
}

if ! log_run "$LOGFILE" nix_ flake update "$INPUT" --flake "$FLAKE"; then
  resolve_error="$(errtail)"
  trace_step '{effect: "flake-update", input: $i}' '{reply: "err", value: $e}' --arg i "$INPUT" --arg e "$resolve_error"
  restore_lock
  fail resolving "$resolve_error"
fi

node="$(lock_node)"
TO_REV="$(jq -r '.locked.rev // ""' <<<"$node")"
lock_changed=true
git_op "$FLAKE" diff --quiet -- flake.lock && lock_changed=false
trace_step '{effect: "flake-update", input: $i}' '{reply: "locked", value: {rev: $r, lock_changed: $c}}' \
  --arg i "$INPUT" --arg r "$TO_REV" --argjson c "$lock_changed"

if [ "$lock_changed" = false ] || [ "$TO_REV" = "$FROM_REV" ]; then
  # Already current — or the lock moved without the rev moving (a metadata
  # refresh), which is not an update anyone asked for.
  restore_lock
  TO_REV="$FROM_REV"
  write_status "done" "no-change" ""
  exit 0
fi

# --- build ----------------------------------------------------------------
# Without touching the running system: an eval error or a build failure dies
# here, with the lock put back — nothing was committed.
write_status running building ""
if ! log_run "$LOGFILE" nixos-rebuild build --flake "$FLAKE#$HOSTNAME"; then
  build_error="$(errtail)"
  trace_step '{effect: "build"}' '{reply: "err", value: $e}' --arg e "$build_error"
  restore_lock
  TO_REV=""
  fail building "$build_error"
fi

# --- commit ---------------------------------------------------------------
# Scoped to flake.lock, here and in the message: this index is shared with a
# person at a shell, and a bare commit would sweep their staged work into a
# commit titled after an engine bump and then push it.
trace_step '{effect: "build"}' '{reply: "ok"}'
write_status running committing ""
trace_commit() {
  trace_step '{effect: "commit", repo: "config", paths: ["flake.lock"], message: [$s, $l, $a]}' "$1" \
    --arg s "engine: $INPUT ${FROM_REV:0:7} → ${TO_REV:0:7}" --arg l "flake.lock: '$INPUT' $FROM_REV → $TO_REV" \
    --arg a "Applied from daedalus by $ACTOR." "${@:2}"
}
git_op "$FLAKE" add -- flake.lock
if ! git_op "$FLAKE" -c "user.name=$(commit_name)" -c "user.email=$(commit_email)" \
  commit -q \
  -m "engine: $INPUT ${FROM_REV:0:7} → ${TO_REV:0:7}" \
  -m "flake.lock: '$INPUT' $FROM_REV → $TO_REV" \
  -m "Applied from daedalus by $ACTOR." \
  -- flake.lock; then
  trace_commit '{reply: "err", value: "git commit failed"}'
  fail committing "git commit failed"
fi

COMMIT_SHA="$(git_op "$FLAKE" rev-parse --short HEAD)"
UPDATE_COMMIT="$COMMIT_SHA"
trace_commit '{reply: "sha", value: $sha}' --arg sha "$COMMIT_SHA"

# --- roll back ------------------------------------------------------------
# `git revert`, not `reset --hard`: this repo is shared, and a reset really
# did eat an unrelated commit the first time an apply's switch failed.
# Its steps are the watchdog's (agent/updates engine::Watchdog): traced as
# `watch` lines, before the watchdog's own step.
rollback() {
  local rc=0
  log_run "$LOGFILE" git_op "$FLAKE" -c "user.name=$(commit_name)" -c "user.email=$(commit_email)" \
    revert --no-edit "$UPDATE_COMMIT" || rc=$?
  trace_watch '{effect: "revert", commit: $c}' "$(trace_rc "$rc" "revert failed")" --arg c "$UPDATE_COMMIT"
  [ "$rc" -eq 0 ] ||
    log_line "$LOGFILE" "revert of $UPDATE_COMMIT failed — repo left as-is, resolve by hand"
  rc=0
  log_run "$LOGFILE" nixos-rebuild switch --flake "$FLAKE#$HOSTNAME" || rc=$?
  trace_watch '{effect: "switch-back"}' "$(trace_rc "$rc" "switch back failed")"
  COMMIT_SHA=""
}

# The watchdog's own step, with its report: $1 the report's jq.
trace_watchdog() {
  trace_step '{effect: "watchdog", url: $u, commit: $c, from: $f, probes: 120}' "{reply: \"watch\", value: ($1)}" \
    --arg u "https://$CONTROL_PLANE_HOST$HEALTH_PATH" --arg c "$UPDATE_COMMIT" --arg f "$FROM_REV" "${@:2}"
}

# --- a reboot-level change -----------------------------------------------
# The new engine moves the kernel, initrd, ZFS, systemd or D-Bus (host/lib.sh,
# the live-switch guard): it cannot be switched to, and reverting would only
# make the same update impossible again after any reboot. So the lock commit
# stands and is pushed, nothing is activated, and the run ends `done` /
# `reboot-required`. The control-plane check happens after the reboot, by the
# operator.
if REBOOT_REASONS="$(reboot_required "$LOGFILE")"; then
  trace_step '{effect: "reboot-check"}' '{reply: "reboot", value: $r}' --arg r "$REBOOT_REASONS"
  log_line "$LOGFILE" "$REBOOT_REASONS"
  write_status running pushing ""
  rc=0
  log_run "$LOGFILE" git_op "$FLAKE" push || rc=$?
  trace_step '{effect: "push", repo: "config", branch: null}' "$(trace_rc "$rc" "push failed")"
  [ "$rc" -eq 0 ] ||
    log_line "$LOGFILE" "push failed (the commit is local only)"
  write_status "done" "reboot-required" \
    "$(reboot_note "$REBOOT_REASONS" "Nothing was activated; the lock commit is built and pushed.")"
  exit 0
fi
trace_step '{effect: "reboot-check"}' '{reply: "reboot", value: null}'

# --- switch ---------------------------------------------------------------
# One retry before rolling back, for the reason apply.sh documents: `switch`
# exits non-zero if ANY unit fails to come back, and some of those failures
# are transient rather than caused by the change.
write_status running switching ""
# Its restarts are planned: hold back the alerts they set off (host/grafana-lib.sh).
quiet_begin engine-update "daedalus engine update ${REQ_ID-}: planned restarts"
if log_run "$LOGFILE" nixos-rebuild switch --flake "$FLAKE#$HOSTNAME"; then
  trace_watch '{effect: "switch", attempt: 1}' '{reply: "ok"}'
else
  trace_watch '{effect: "switch", attempt: 1}' '{reply: "err", value: "switch failed"}'
  log_line "$LOGFILE" "switch failed once — retrying in 20s before rolling back"
  sleep 20
  if ! log_run "$LOGFILE" nixos-rebuild switch --flake "$FLAKE#$HOSTNAME"; then
    switch_error="$(errtail)"
    trace_watch '{effect: "switch", attempt: 2}' '{reply: "err", value: $e}' --arg e "$switch_error"
    rollback
    trace_watchdog '{report: "switch-failed", detail: $e}' --arg e "$switch_error"
    fail switching "$switch_error"
  fi
  trace_watch '{effect: "switch", attempt: 2}' '{reply: "ok"}'
  log_line "$LOGFILE" "switch succeeded on retry (first failure was transient)"
fi

# --- verify ---------------------------------------------------------------
# The control plane at its published address, through the proxy on the LAN
# address: the request an operator makes by hand. Polled for up to ten
# minutes, because a restarted dev server reinstalls before it listens; a
# 200 ends the wait at once. Anything else at the end of the budget is a
# failed update, and the box goes back.
write_status running verifying ""
url="https://$CONTROL_PLANE_HOST$HEALTH_PATH"
answer=""
for attempt in $(seq 1 120); do
  answer="$(curl -sk --max-time 10 --resolve "$CONTROL_PLANE_HOST:443:$LAN_IP" \
    -o /dev/null -w '%{http_code}' "$url" 2>/dev/null || true)"
  trace_watch '{effect: "probe", url: $u, attempt: ($n | tonumber)}' '{reply: "text", value: $a}' \
    --arg u "$url" --arg n "$attempt" --arg a "$answer"
  [ "$answer" = "200" ] && break
  sleep 5
done

if [ "$answer" != "200" ]; then
  log_line "$LOGFILE" "verification failed: $url answered '${answer:-nothing}' for ten minutes after the switch"
  rollback
  trace_watchdog '{report: "unhealthy", detail: $a}' --arg a "$answer"
  fail verifying "the switch succeeded but the control plane at $url did not answer 200 within ten minutes (last answer: ${answer:-none}) — reverted to $FROM_REV"
fi

trace_watchdog '{report: "healthy"}'

# --- push -----------------------------------------------------------------
# Best-effort: the configuration checkout usually sits on a root dataset,
# which has no snapshots and is not in the syncoid mirror, so the remote is
# the only backup — but a network blip must not turn a successful rebuild
# into a reported failure.
write_status running pushing ""
rc=0
log_run "$LOGFILE" git_op "$FLAKE" push || rc=$?
trace_step '{effect: "push", repo: "config", branch: null}' "$(trace_rc "$rc" "push failed")"
[ "$rc" -eq 0 ] ||
  log_line "$LOGFILE" "push failed (the switch succeeded; the commit is local only)"

write_status "done" "complete" ""
