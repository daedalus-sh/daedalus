# Move a version a stack pins as plain strings, and rebuild onto it.
#
# image-update.sh's sibling for the pins that are not digests: a game server's
# version and build, a headless binary's release — strings the image downloads
# on start, so the string in the stack IS what runs. The stack declares them in
# fleet.versionPins (version-update.nix): which `let` binding holds each value,
# what a value may look like, the container, a verifier, and optionally a ZFS
# dataset the new version may convert for good.
#
# ── what makes the edit safe ──────────────────────────────────────────────
#
# The binding line. Each field is found as `<binding> = "<old>";`, the exact
# line nix itself renders the registry's `value` from — so a match is the pin
# and nothing else, and one found in no file or in two stops the run before
# `git add`. New values are held to the stack's own pattern, anchored here, and
# additionally to a charset no nix string can be broken out of.
#
# ── what a failure undoes ─────────────────────────────────────────────────
#
# Before the switch nothing has run, so a failed build is a `git revert`.
# After it, the new version may already have rewritten what the dataset holds
# (a world opened by a newer game is one the older game refuses), so a revert
# alone would bring back a version that cannot read its own data. So the
# dataset is snapshotted right before the switch, and a failed switch or
# verify stops the container, rolls the dataset back to THAT snapshot, reverts
# the commit and switches back. `-r`: the only snapshots newer than it were
# taken of the failed state, minutes old. After a success the snapshot just
# taken is kept, as the way back to the old version by hand, and the target's
# older pre-update snapshots are destroyed: each was the way back to a version
# two or more moves behind, and nothing else removes them.
#
# The root helper's `version-update` verb (version-update.nix), one run at a
# time, the request its run file's payload (host/lib.sh take_request). Runs as
# root for the rebuild and the dataset; git and every file in the flake are
# touched as the operator (host/lib.sh). The status and the log are root's, in
# $VERBS_DIR, which the container reads and cannot write.

set -euo pipefail

STATUS="$VERBS_DIR/version-update-status.json"
LOGFILE="$VERBS_DIR/version-update-last.log"

TARGET=""
MOVES='[]'
SNAPSHOT=""
COMMIT_SHA=""
ROLLED_BACK=false

write_status() {
  write_json_atomic "$STATUS" <<EOF
{"id":"$REQ_ID","target":$(jq -Rn --arg t "$TARGET" '$t'),"state":"$1","phase":"$2","error":$(jq -Rn --arg e "${3-}" '$e'),"moves":$MOVES,"snapshot":$(jq -Rn --arg s "$SNAPSHOT" '$s'),"rolledBack":$ROLLED_BACK,"startedAt":"$STARTED_AT","finishedAt":"$(date -Is)","commit":"$COMMIT_SHA"}
EOF
}

fail() {
  write_status failed "$1" "$2"
  echo "version update failed at $1: $2" >&2
  exit 1
}

# The run (host/lib.sh run_id, run_payload).
REQ_ID="$(run_id)" || exit 1
REQ_JSON="$(run_payload)"
STARTED_AT="$(date -Is)"

TARGET="$(jq -r '.target // ""' <<<"$REQ_JSON")"
ACTOR="$(jq -r '.actor // "daedalus"' <<<"$REQ_JSON")"

flake_grep() { as_operator grep "$@"; }
flake_sed() { as_operator sed "$@"; }

# --- validate -------------------------------------------------------------
write_status running validating ""

override="$(site_engine_override)"
if trace_on; then
  trace_header '{kind: "version", id: $id, request: {target: $t, values: ($r.values // {} | map_values(tostring)), actor: $a}, pins: $p[0], site: $s}' \
    --arg id "$REQ_ID" --arg t "$TARGET" --argjson r "$REQ_JSON" --arg a "$ACTOR" --slurpfile p "$PINS" \
    --argjson s "$(trace_site "$override")"
fi
[ -z "$override" ] ||
  fail validating "clear the engine override first: the running system is built from the engine clone, not from the pinned engine (Settings › Developer)"

[[ "$TARGET" =~ ^[a-z0-9-]+$ ]] || fail validating "no well-formed target named in the request"
PIN="$(jq -c --arg t "$TARGET" '.[$t] // empty' "$PINS")"
[ -n "$PIN" ] || fail validating "'$TARGET' pins no version this configuration lets daedalus move (fleet.versionPins)"
CONTAINER="$(jq -r '.container' <<<"$PIN")"
DATASET="$(jq -r '.dataset // ""' <<<"$PIN")"
VERIFY="$(jq -r '.verify // ""' <<<"$PIN")"

# Every field the request names must be one the pin declares; a field it
# leaves out keeps its value.
unknown="$(jq -r --argjson pin "$PIN" '(.values // {}) | keys - ($pin.fields | keys) | join(", ")' <<<"$REQ_JSON")"
[ -z "$unknown" ] || fail validating "'$TARGET' has no field named: $unknown"

# One jq read per value rather than a @tsv row: @tsv escapes backslashes, and
# a pattern is made of them (`\.`).
while read -r field; do
  [ -n "$field" ] || continue
  [[ "$field" =~ ^[a-z]+$ ]] || fail validating "'$field' is not a field name"
  binding="$(jq -r --arg f "$field" '.fields[$f].binding' <<<"$PIN")"
  old="$(jq -r --arg f "$field" '.fields[$f].value' <<<"$PIN")"
  pattern="$(jq -r --arg f "$field" '.fields[$f].pattern' <<<"$PIN")"
  new="$(jq -r --arg f "$field" '.values[$f] | tostring' <<<"$REQ_JSON")"
  # The stack's pattern, anchored, and then a charset that cannot leave a nix
  # string or a sed replacement whatever the pattern allowed.
  [[ "$new" =~ ^($pattern)$ ]] || fail validating "'$new' is not a valid $field for $TARGET"
  [[ "$new" =~ ^[A-Za-z0-9._+-]{1,64}$ ]] || fail validating "'$new' holds characters a pin may not"
  if [ "$new" != "$old" ]; then
    MOVES="$(jq -c --arg f "$field" --arg b "$binding" --arg o "$old" --arg n "$new" \
      '. + [{field:$f, binding:$b, from:$o, to:$n}]' <<<"$MOVES")"
  fi
done < <(jq -r '(.values // {}) | keys[]' <<<"$REQ_JSON")

if [ "$(jq length <<<"$MOVES")" = "0" ]; then
  write_status "done" "no-change" ""
  exit 0
fi

# --- serialise against every other rebuild --------------------------------
exec 9>"$LOCKFILE"
write_status running waiting ""
rc=0
flock -w 1200 9 || rc=$?
trace_step '{effect: "acquire-rebuild-lock"}' "$(trace_rc "$rc" "timed out")"
[ "$rc" -eq 0 ] ||
  fail waiting "another rebuild held $LOCKFILE for 20 minutes. Nothing was changed."

# --- write ----------------------------------------------------------------
write_status running writing ""
esc() { printf '%s' "$1" | sed -e 's/[][\.*^$|/]/\\&/g'; }

TOUCHED=""
trace_rewrite() {
  trace_step '{effect: "rewrite-binding", file: $f, binding: $b, from: $o, to: $n}' "$1" \
    --arg f "$files" --arg b "$binding" --arg o "$from" --arg n "$to"
}
while IFS=$'\t' read -r field binding from to; do
  line="^[[:space:]]*$binding = \"$(esc "$from")\";[[:space:]]*(#.*)?$"
  files="$(flake_grep -rlE --include='*.nix' -- "$line" "$FLAKE" || true)"
  if trace_on; then
    # The updaters name each matching line: a file once per line it holds.
    trace_step '{effect: "find-binding", binding: $b, value: $v}' '{reply: "list", value: $l}' \
      --arg b "$binding" --arg v "$from" --argjson l "$(
        { flake_grep -rcE --include='*.nix' -- "$line" "$FLAKE" 2>/dev/null || true; } |
          jq -Rsc '[split("\n")[] | select(. != "") | capture("^(?<f>.*):(?<n>[0-9]+)$")
                    | select(.n != "0") | .f as $f | range(.n | tonumber) | $f]'
      )"
  fi
  [ -n "$files" ] || fail writing "no .nix file holds \`$binding = \"$from\";\` — the pin is not where the registry says"
  [ "$(printf '%s\n' "$files" | wc -l)" -eq 1 ] ||
    fail writing "\`$binding = \"$from\";\` is in more than one file: $(printf '%s' "$files" | tr '\n' ' ')"
  [ "$(flake_grep -cE -- "$line" "$files")" -eq 1 ] ||
    fail writing "\`$binding = \"$from\";\` appears more than once in $files"
  rc=0
  flake_sed -i -E "s/^([[:space:]]*$binding = \")$(esc "$from")(\";)/\\1$to\\2/" "$files" || rc=$?
  if [ "$rc" -ne 0 ]; then
    trace_rewrite '{reply: "err", value: "sed failed"}'
    exit "$rc"
  fi
  if flake_grep -qE -- "^[[:space:]]*$binding = \"$(esc "$to")\";" "$files"; then
    trace_rewrite '{reply: "flag", value: true}'
  else
    trace_rewrite '{reply: "flag", value: false}'
    fail writing "after editing, $binding is not \"$to\" in $files — the rewrite did not land"
  fi
  case " $TOUCHED " in
  *" $files "*) ;;
  *) TOUCHED="$TOUCHED $files" ;;
  esac
done < <(jq -r '.[] | [.field, .binding, .from, .to] | @tsv' <<<"$MOVES")

# --- commit ---------------------------------------------------------------
write_status running committing ""
# shellcheck disable=SC2086 # TOUCHED is a space-separated path list by design.
git_op "$FLAKE" add -- $TOUCHED
SUMMARY="$(jq -r --arg t "$TARGET" '"\($t): " + ([.[] | "\(.field) \(.from) → \(.to)"] | join(", "))' <<<"$MOVES")"
trace_commit() {
  # shellcheck disable=SC2086
  trace_step '{effect: "commit", repo: "config", paths: $ARGS.positional, message: [$s, $a]}' "$1" \
    --arg s "versions: $SUMMARY" --arg a "Applied from daedalus by $ACTOR." "${@:2}" --args $TOUCHED
}
# shellcheck disable=SC2086
if ! git_op "$FLAKE" -c "user.name=$(commit_name)" -c "user.email=$(commit_email)" \
  commit -q -m "versions: $SUMMARY" -m "Applied from daedalus by $ACTOR." -- $TOUCHED; then
  trace_commit '{reply: "err", value: "git commit failed"}'
  fail committing "git commit failed"
fi
COMMIT_SHA="$(git_op "$FLAKE" rev-parse --short HEAD)"
UPDATE_COMMIT="$COMMIT_SHA"
trace_commit '{reply: "sha", value: $sha}' --arg sha "$COMMIT_SHA"

revert_commit() {
  local rc=0
  log_run "$LOGFILE" git_op "$FLAKE" -c "user.name=$(commit_name)" -c "user.email=$(commit_email)" \
    revert --no-edit "$UPDATE_COMMIT" || rc=$?
  trace_step '{effect: "revert", commit: $c}' "$(trace_rc "$rc" "revert failed")" --arg c "$UPDATE_COMMIT"
  [ "$rc" -eq 0 ] ||
    log_line "$LOGFILE" "revert of $UPDATE_COMMIT failed — repo left as-is, resolve by hand"
  COMMIT_SHA=""
}

# After the switch: the new version may have converted the dataset, so the
# container stops BEFORE the rollback (nothing may hold or rewrite the files
# while they are replaced) and starts again only from the reverted switch.
rollback_all() {
  write_status running rolling-back ""
  local rc=0
  log_run "$LOGFILE" systemctl stop "podman-$CONTAINER.service" || rc=$?
  trace_step '{effect: "stop-container", container: $c}' "$(trace_rc "$rc" "stop failed")" --arg c "$CONTAINER"
  if [ -n "$SNAPSHOT" ]; then
    rc=0
    log_run "$LOGFILE" zfs rollback -r "$SNAPSHOT" || rc=$?
    trace_step '{effect: "zfs-rollback", snapshot: $s}' "$(trace_rc "$rc" "rollback failed")" --arg s "$SNAPSHOT"
    [ "$rc" -eq 0 ] ||
      log_line "$LOGFILE" "zfs rollback to $SNAPSHOT failed — the dataset is as the new version left it"
  fi
  revert_commit
  rc=0
  log_run "$LOGFILE" nixos-rebuild switch --flake "$FLAKE#$HOSTNAME" || rc=$?
  trace_step '{effect: "switch-back"}' "$(trace_rc "$rc" "switch back failed")"
  ROLLED_BACK=true
}

# --- build ----------------------------------------------------------------
write_status running building ""
log_reset "$LOGFILE"
if ! log_run "$LOGFILE" nixos-rebuild build --flake "$FLAKE#$HOSTNAME"; then
  build_error="$(log_errtail "$LOGFILE")"
  trace_step '{effect: "build"}' '{reply: "err", value: $e}' --arg e "$build_error"
  revert_commit
  ROLLED_BACK=true
  fail building "$build_error"
fi

# --- a reboot-level change pending ------------------------------------------
# A version pin cannot move the kernel, initrd, ZFS, systemd or D-Bus, so when
# the build does (host/lib.sh, the live-switch guard) the configuration was
# already waiting for a reboot. Nothing is snapshotted or activated; the
# commit is reverted, and the run ends `done` / `reboot-required`.
trace_step '{effect: "build"}' '{reply: "ok"}'
if REBOOT_REASONS="$(reboot_required "$LOGFILE")"; then
  trace_step '{effect: "reboot-check"}' '{reply: "reboot", value: $r}' --arg r "$REBOOT_REASONS"
  log_line "$LOGFILE" "$REBOOT_REASONS"
  revert_commit
  ROLLED_BACK=true
  write_status "done" "reboot-required" \
    "$(reboot_note "$REBOOT_REASONS" "This box is already waiting for a reboot, so nothing was activated and the version commit was reverted; update again after the reboot.")"
  exit 0
fi
trace_step '{effect: "reboot-check"}' '{reply: "reboot", value: null}'

# --- snapshot -------------------------------------------------------------
if [ -n "$DATASET" ]; then
  write_status running snapshotting ""
  SNAPSHOT="$DATASET@daedalus-pre-$TARGET-$(date -u +%Y%m%dT%H%M%SZ)"
  rc=0
  log_run "$LOGFILE" zfs snapshot "$SNAPSHOT" || rc=$?
  trace_step '{effect: "snapshot", name: $n}' "$(trace_rc "$rc" "snapshot failed")" --arg n "$SNAPSHOT"
  if [ "$rc" -ne 0 ]; then
    SNAPSHOT=""
    revert_commit
    ROLLED_BACK=true
    fail snapshotting "could not snapshot $DATASET — nothing was switched, and the commit is reverted"
  fi
fi

# --- switch ---------------------------------------------------------------
write_status running switching ""
# Its restarts are planned: hold back the alerts they set off (host/grafana-lib.sh).
quiet_begin version-update "daedalus version update ${REQ_ID-}: planned restarts"
if log_run "$LOGFILE" nixos-rebuild switch --flake "$FLAKE#$HOSTNAME"; then
  trace_step '{effect: "switch", attempt: 1}' '{reply: "ok"}'
else
  trace_step '{effect: "switch", attempt: 1}' '{reply: "err", value: "switch failed"}'
  log_line "$LOGFILE" "switch failed once — retrying in 20s before rolling back"
  sleep 20
  if ! log_run "$LOGFILE" nixos-rebuild switch --flake "$FLAKE#$HOSTNAME"; then
    switch_error="$(log_errtail "$LOGFILE")"
    trace_step '{effect: "switch", attempt: 2}' '{reply: "err", value: $e}' --arg e "$switch_error"
    rollback_all
    fail switching "$switch_error"
  fi
  trace_step '{effect: "switch", attempt: 2}' '{reply: "ok"}'
fi

# --- verify ---------------------------------------------------------------
# A green unit proves only that a container started. The stack's verifier
# asks the service itself; without one, the container must at least be running.
write_status running verifying ""
verify_env=()
while IFS=$'\t' read -r field to; do
  verify_env+=("NEW_${field^^}=$to")
done < <(jq -r '.[] | [.field, .to] | @tsv' <<<"$MOVES")
while IFS=$'\t' read -r field value; do
  case " ${verify_env[*]} " in
  *" NEW_${field^^}="*) ;;
  *) verify_env+=("NEW_${field^^}=$value") ;;
  esac
done < <(jq -r '.fields | to_entries[] | [.key, .value.value] | @tsv' <<<"$PIN")

if [ -n "$VERIFY" ]; then
  rc=0
  log_run "$LOGFILE" timeout 1200 env "${verify_env[@]}" "$VERIFY" || rc=$?
  if trace_on; then
    trace_step '{effect: "run-verifier", verifier: $v, env: [$ARGS.positional[] | capture("^(?<k>[^=]*)=(?<v>.*)$") | [.k, .v]]}' \
      "$(trace_rc "$rc" "verifier failed")" --arg v "$VERIFY" --args "${verify_env[@]}"
  fi
  if [ "$rc" -ne 0 ]; then
    rollback_all
    fail verifying "the switch succeeded but $TARGET did not come up on the new version (see the verifier's lines in the log) — rolled back${SNAPSHOT:+, $DATASET restored to $SNAPSHOT}"
  fi
else
  sleep 15
  # Absolute paths: the privilege-dropped child does not inherit this
  # script's PATH (image-update.sh's podman_).
  running="$(as_operator "$ENV_BIN" HOME="$OPERATOR_HOME" XDG_RUNTIME_DIR="$OPERATOR_RUNTIME_DIR" \
    "$PODMAN" inspect -f '{{.State.Running}}' "$CONTAINER" 2>/dev/null || echo false)"
  trace_step '{effect: "container-running", container: $c}' '{reply: "flag", value: ($r == "true")}' \
    --arg c "$CONTAINER" --arg r "$running"
  if [ "$running" != "true" ]; then
    rollback_all
    fail verifying "$CONTAINER is not running after the switch — rolled back"
  fi
fi

# --- prune ----------------------------------------------------------------
# A failed destroy is logged, never fatal: the update itself succeeded.
if [ -n "$SNAPSHOT" ]; then
  while read -r old; do
    case "$old" in
    "$SNAPSHOT") ;;
    "$DATASET@daedalus-pre-$TARGET-"*)
      log_run "$LOGFILE" zfs destroy "$old" ||
        log_line "$LOGFILE" "could not destroy $old"
      ;;
    esac
  done < <(zfs list -H -t snapshot -o name -d 1 "$DATASET" 2>/dev/null || true)
  trace_step '{effect: "prune-snapshots", dataset: $d, prefix: $p, keep: $k}' '{reply: "ok"}' \
    --arg d "$DATASET" --arg p "$DATASET@daedalus-pre-$TARGET-" --arg k "$SNAPSHOT"
fi

# --- push -----------------------------------------------------------------
write_status running pushing ""
rc=0
log_run "$LOGFILE" git_op "$FLAKE" push || rc=$?
trace_step '{effect: "push", repo: "config", branch: null}' "$(trace_rc "$rc" "push failed")"
[ "$rc" -eq 0 ] ||
  log_line "$LOGFILE" "push failed (the switch succeeded; the commit is local only)"

write_status "done" "complete" ""
