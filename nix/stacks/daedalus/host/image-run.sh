# The image update with the Rust machine deciding (Daedalus 1.0 wave 6.7.4,
# `fleet.daedalus.imageUpdater = "rust"`): the same root unit, the same request,
# status file, log, commits and rollback as host/image-update.sh, but every
# branch is taken by agent/updates (image.rs) and this file only acts.
#
# Called three ways, all from the one wrapper mkAgent writes (verbs-lib.nix):
#
#   (no argument)  the unit's start. Reads the run's request as the bash verb
#                  does, writes the header the machine is built from, and
#                  hands over to `daedalus-agent image-update`, which drives
#                  the machine, holds the rebuild lock and calls back:
#   --step         one effect, its JSON on stdin (agent/updates `Effect`), its
#                  reply on stdout (`Reply`) — the very lines host/update-trace.sh
#                  writes for the same step, so a run under either executor
#                  reads the same in a trace. No branch here decides anything
#                  the machine does not already know: a step does what the
#                  bash verb does at that point, word for word, and answers.
#   --status       the status file, from the driver's JSON on stdin, written as
#                  the bash verb writes it (write_json_atomic, root's dir).
#
# What stays where it was: validation's refusals, the resolve's lockstep
# expansion, the commit's words and every failure sentence are the machine's
# (6.7.2 compared them with this verb's run by run); the quiet window opens
# before the first switch and the reaper (ExecStopPost) closes it and marks a
# run that died without a result, as before.

STATUS="$VERBS_DIR/image-update-status.json"
LOGFILE="$VERBS_DIR/image-update-last.log"
LOCK_REL=site/images.lock.json

podman_() {
  "$SETPRIV" --reuid="$OPERATOR_USER" --regid="$OPERATOR_GROUP" --init-groups --inh-caps=-all \
    "$ENV_BIN" HOME="$OPERATOR_HOME" XDG_RUNTIME_DIR="$OPERATOR_RUNTIME_DIR" \
    "$PODMAN" "$@"
}

errtail() {
  log_errtail "$LOGFILE"
}

# ── replies ────────────────────────────────────────────────────────────────
reply_ok() { printf '%s\n' '{"reply":"ok"}'; }
reply_err() { jq -cn --arg e "$1" '{reply: "err", value: $e}'; }
reply_rc() { if [ "$1" -eq 0 ]; then reply_ok; else reply_err "$2"; fi; }
reply_text() { jq -cn --arg t "$1" '{reply: "text", value: $t}'; }

# ── the steps ──────────────────────────────────────────────────────────────
step_resolve() {
  local repo tag out rc=0
  repo="$(jq -r '.repo' <<<"$EFFECT")"
  tag="$(jq -r '.tag' <<<"$EFFECT")"
  out="$(timeout 60 skopeo inspect --no-tags --format '{{.Digest}}' \
    "docker://$repo:$tag" 2>&1 </dev/null)" || rc=$?
  if [ "$rc" -eq 0 ]; then reply_text "$out"; else reply_err "$out"; fi
}

step_pull() {
  local ref rc=0
  ref="$(jq -r '.reference' <<<"$EFFECT")"
  podman_ pull "$ref" >/dev/null 2>&1 </dev/null || rc=$?
  reply_rc "$rc" "pull failed"
}

# Tracked, and clean in the work tree and the index — or nothing is read.
step_read_lock() {
  local before
  if ! git_op "$FLAKE" ls-files --error-unmatch -- "$LOCK_REL" >/dev/null ||
    ! git_op "$FLAKE" diff --quiet -- "$LOCK_REL" ||
    ! git_op "$FLAKE" diff --cached --quiet HEAD -- "$LOCK_REL"; then
    printf '%s\n' '{"reply":"lock","value":{"text":"","clean":false}}'
    return 0
  fi
  if ! before="$(read_as_operator "$FLAKE/$LOCK_REL")"; then
    reply_err "cannot read"
    return 0
  fi
  jq -cn --arg t "$before" '{reply: "lock", value: {text: $t, clean: true}}'
}

# `before` as the read step answered it, `after` the exact bytes to write
# (the machine's, trailing newline included). Re-read on both sides, as the
# bash verb's writer: whatever moved the file meanwhile wins and the run stops.
step_publish_lock() {
  local before after current
  before="$(jq -r '.before' <<<"$EFFECT")"
  after="$(jq -r '.after' <<<"$EFFECT")"
  if ! current="$(read_as_operator "$FLAKE/$LOCK_REL")" || [ "$current" != "$before" ]; then
    reply_err "$LOCK_REL changed during update"
    return 0
  fi
  if ! jq -j '.after' <<<"$EFFECT" | as_operator_fn op_publish "$FLAKE/$LOCK_REL" 0644 json; then
    reply_err "cannot publish $LOCK_REL"
    return 0
  fi
  if ! current="$(read_as_operator "$FLAKE/$LOCK_REL")" || [ "$current" != "$after" ]; then
    reply_err "$LOCK_REL did not match the requested pins"
    return 0
  fi
  reply_ok
}

# Only the paths the machine names, both in the add and in the emptiness
# check: the checkout's index is shared with a person at a shell.
step_commit() {
  local paths=() message=() args=() m sha
  mapfile -d '' -t paths < <(jq -j '.paths[] + "\u0000"' <<<"$EFFECT")
  mapfile -d '' -t message < <(jq -j '.message[] + "\u0000"' <<<"$EFFECT")
  for m in "${message[@]}"; do args+=(-m "$m"); done
  if ! git_op "$FLAKE" add -- "${paths[@]}"; then
    reply_err "git commit failed"
    return 0
  fi
  if git_op "$FLAKE" diff --cached --quiet -- "${paths[@]}"; then
    printf '%s\n' '{"reply":"nothing-staged"}'
    return 0
  fi
  if ! git_op "$FLAKE" -c "user.name=$(commit_name)" -c "user.email=$(commit_email)" \
    commit -q "${args[@]}" -- "${paths[@]}"; then
    reply_err "git commit failed"
    return 0
  fi
  sha="$(git_op "$FLAKE" rev-parse --short HEAD)" || sha=""
  jq -cn --arg s "$sha" '{reply: "sha", value: $s}'
}

step_build() {
  log_reset "$LOGFILE"
  if log_run "$LOGFILE" nixos-rebuild build --flake "$FLAKE#$HOSTNAME"; then
    reply_ok
  else
    reply_err "$(errtail)"
  fi
}

step_reboot_check() {
  local reasons
  if reasons="$(reboot_required "$LOGFILE")"; then
    log_line "$LOGFILE" "$reasons"
    jq -cn --arg r "$reasons" '{reply: "reboot", value: $r}'
  else
    printf '%s\n' '{"reply":"reboot","value":null}'
  fi
}

# What is healthy now among the moved containers' stacks (HEALTH): the
# scrape targets up and the gatus probes passing, with each probe's count of
# successes so far. No Prometheus to ask is no baseline, never a refusal.
step_health_baseline() {
  local cs members probes up ok totals targets watch
  cs="$(jq -c '.containers' <<<"$EFFECT")"
  members="$(jq -c --slurpfile h "$HEALTH" '[ .[] as $c | ($h[0][$c].members // [$c])[] ] | unique' <<<"$cs")"
  probes="$(jq -c --slurpfile h "$HEALTH" '[ .[] as $c | ($h[0][$c].probes // [])[] ] | unique' <<<"$cs")"
  if ! up="$(prom_query 'up == 1' 2>/dev/null)"; then
    log_line "$LOGFILE" "no Prometheus to ask (monitoring off or Grafana unreachable): verifying images only"
    printf '%s\n' '{"reply":"baseline","value":null}'
    return 0
  fi
  targets="$(jq -c --argjson m "$members" '
    [ .data.result[]?.metric | select((.instance // "" | split(":")[0]) as $h | any($m[]; . == $h))
      | { instance, job } ]' <<<"$up")"
  ok="$(prom_query 'gatus_results_endpoint_success == 1' 2>/dev/null)" || ok='{}'
  totals="$(prom_query 'sum by (name) (gatus_results_total{success="true"})' 2>/dev/null)" || totals='{}'
  watch="$(jq -nc --argjson p "$probes" --argjson ok "$ok" --argjson t "$totals" '
    ([ $t.data.result[]? | { key: .metric.name, value: (.value[1] | tonumber) } ] | from_entries) as $tot
    | [ $ok.data.result[]?.metric.name | select(. as $n | any($p[]; . == $n)) ] | unique
    | map({ key: ., value: ($tot[.] // 0) }) | from_entries')"
  log_line "$LOGFILE" "health to keep: targets $(jq -r '[.[].instance] | join(" ")' <<<"$targets") probes $(jq -r 'keys | join(" ")' <<<"$watch")"
  jq -cn --argjson w "$targets" --argjson p "$watch" '{reply: "baseline", value: {targets: $w, probes: $p}}'
}

# Attempt 1 opens the quiet window first (host/grafana-lib.sh); attempt 2
# follows the bash verb's 20 s pause.
step_switch() {
  local attempt
  attempt="$(jq -r '.attempt' <<<"$EFFECT")"
  if [ "$attempt" = 1 ]; then
    quiet_begin image-update "daedalus image update ${REQ_ID-}: planned restarts"
    if log_run "$LOGFILE" nixos-rebuild switch --flake "$FLAKE#$HOSTNAME"; then
      reply_ok
    else
      log_line "$LOGFILE" "switch failed once — retrying in 20s before rolling back"
      reply_err "switch failed"
    fi
    return 0
  fi
  sleep 20
  if log_run "$LOGFILE" nixos-rebuild switch --flake "$FLAKE#$HOSTNAME"; then
    log_line "$LOGFILE" "switch succeeded on retry (first failure was transient)"
    reply_ok
  else
    reply_err "$(errtail)"
  fi
}

step_switch_back() {
  local rc=0
  log_run "$LOGFILE" nixos-rebuild switch --flake "$FLAKE#$HOSTNAME" || rc=$?
  reply_rc "$rc" "switch back failed"
}

step_revert() {
  local commit rc=0
  commit="$(jq -r '.commit' <<<"$EFFECT")"
  log_run "$LOGFILE" git_op "$FLAKE" -c "user.name=$(commit_name)" -c "user.email=$(commit_email)" \
    revert --no-edit "$commit" || rc=$?
  [ "$rc" -eq 0 ] ||
    log_line "$LOGFILE" "revert of $commit failed — repo left as-is, resolve by hand"
  reply_rc "$rc" "revert failed"
}

step_push() {
  local rc=0
  log_run "$LOGFILE" git_op "$FLAKE" push || rc=$?
  [ "$rc" -eq 0 ] ||
    log_line "$LOGFILE" "push failed (the switch succeeded; the commit is local only)"
  reply_rc "$rc" "push failed"
}

# After the 15 s grace, what each moved pin's container runs: the digest
# itself (or an image also named by it), or for a base the box builds on, the
# label mkLocalImage stamps. Answers the bad ones, as the bash verb names them.
BAD='[]'
add_bad() {
  BAD="$(jq -c --arg b "$1" '. + [$b]' <<<"$BAD")"
}

verify_digest() {
  local m="$1" to_digest="$2" running id
  running="$(podman_ inspect "$m" --format '{{.ImageDigest}}' </dev/null 2>/dev/null || true)"
  if [ -z "$running" ]; then
    add_bad "$m(no container)"
  elif [ "$running" != "$to_digest" ]; then
    id="$(podman_ container inspect "$m" --format '{{.Image}}' </dev/null 2>/dev/null || true)"
    podman_ image inspect "$id" </dev/null 2>/dev/null |
      jq -e --arg d "@$to_digest" 'any(.[0].RepoDigests[]?; endswith($d))' >/dev/null ||
      add_bad "$m(running $running)"
  fi
}

verify_local() {
  local check="$1" m label to_digest c id got
  m="$(jq -r '.pin' <<<"$check")"
  label="$(jq -r '.label' <<<"$check")"
  to_digest="$(jq -r '.digest' <<<"$check")"
  if [ "$(jq '.containers | length' <<<"$check")" -eq 0 ]; then
    podman_ images --format json </dev/null 2>/dev/null |
      jq -e --arg l "$label" --arg d "$to_digest" 'any(.[]; (.Labels // {})[$l] == $d)' >/dev/null ||
      add_bad "$m(no image built on the new base)"
    return 0
  fi
  while read -r c; do
    [ -n "$c" ] || continue
    id="$(podman_ container inspect "$c" --format '{{.Image}}' </dev/null 2>/dev/null || true)"
    if [ -z "$id" ]; then
      add_bad "$c(no container)"
      continue
    fi
    got="$(podman_ image inspect "$id" </dev/null 2>/dev/null | jq -r --arg l "$label" '.[0].Labels[$l] // ""' || true)"
    [ "$got" = "$to_digest" ] || add_bad "$c(built on ${got:-an unlabelled base})"
  done < <(jq -r '.containers[]' <<<"$check")
}

step_verify_images() {
  local check
  sleep 15
  while read -r check; do
    [ -n "$check" ] || continue
    if [ "$(jq -r '.kind' <<<"$check")" = local ]; then
      verify_local "$check"
    else
      verify_digest "$(jq -r '.container' <<<"$check")" "$(jq -r '.digest' <<<"$check")"
    fi
  done < <(jq -c '.checks[]' <<<"$EFFECT")
  [ "$BAD" = '[]' ] ||
    log_line "$LOGFILE" "verification failed for:$(jq -r 'map(" " + .) | join("")' <<<"$BAD")"
  jq -cn --argjson b "$BAD" '{reply: "list", value: $b}'
}

# Every watched target scraped up=1 since the switch (SWITCHED_AT, the epoch
# the driver saw it return) and every watched probe passing since; what is
# still missing at the deadline is the answer.
step_await_health() {
  local watch probes wait since deadline pending healthy fresh totals
  watch="$(jq -c '.baseline.targets' <<<"$EFFECT")"
  probes="$(jq -c '.baseline.probes' <<<"$EFFECT")"
  wait="$(jq -r '.wait_secs' <<<"$EFFECT")"
  since="${SWITCHED_AT:-$(date +%s)}"
  deadline=$(($(date +%s) + wait))
  while :; do
    pending=""
    if healthy="$(prom_query 'up == 1' 2>/dev/null)" &&
      fresh="$(prom_query "timestamp(up) > $since" 2>/dev/null)" &&
      totals="$(prom_query 'sum by (name) (gatus_results_total{success="true"})' 2>/dev/null)"; then
      pending="$(jq -nr --argjson w "$watch" --argjson p "$probes" \
        --argjson h "$healthy" --argjson f "$fresh" --argjson t "$totals" '
        ([ $h.data.result[]?.metric | .instance + " " + .job ]) as $up
        | ([ $f.data.result[]?.metric | .instance + " " + .job ]) as $new
        | ([ $t.data.result[]? | { key: .metric.name, value: (.value[1] | tonumber) } ] | from_entries) as $now
        | [ ($w[] | select((.instance + " " + .job) as $k | (any($up[]; . == $k) and any($new[]; . == $k)) | not)
             | "target \(.instance) (job \(.job))"),
            ($p | to_entries[] | select(($now[.key] // 0) as $n | ($n == .value or $n == 0))
             | "probe \(.key)") ]
        | join(", ")')"
    else
      pending="Prometheus, through Grafana, is not answering"
    fi
    if [ -z "$pending" ]; then
      log_line "$LOGFILE" "health check passed"
      printf '%s\n' '{"reply":"list","value":[]}'
      return 0
    fi
    if [ "$(date +%s)" -ge "$deadline" ]; then
      log_line "$LOGFILE" "health check failed: $pending"
      jq -cn --arg u "$pending" '{reply: "list", value: ($u | split(", "))}'
      return 0
    fi
    sleep 10
  done
}

run_step() {
  EFFECT="$(cat)"
  case "$(jq -r '.effect' <<<"$EFFECT")" in
  resolve-digest) step_resolve ;;
  pull) step_pull ;;
  read-image-lock) step_read_lock ;;
  publish-image-lock) step_publish_lock ;;
  commit) step_commit ;;
  build) step_build ;;
  reboot-check) step_reboot_check ;;
  health-baseline) step_health_baseline ;;
  switch) step_switch ;;
  switch-back) step_switch_back ;;
  verify-images) step_verify_images ;;
  await-health) step_await_health ;;
  revert) step_revert ;;
  push) step_push ;;
  *)
    echo "image-run: no step for $(jq -c '.effect' <<<"$EFFECT")" >&2
    exit 2
    ;;
  esac
}

# The driver's view of the run, in the bash verb's field order and dates.
run_status() {
  jq -c --arg s "$STARTED_AT" --arg f "$(date -Is)" '
    {id, targets, state, phase, error, moves, startedAt: $s, finishedAt: $f, commit}' |
    write_json_atomic "$STATUS"
}

case "${1-}" in
--step)
  run_step
  exit 0
  ;;
--status)
  run_status
  exit 0
  ;;
esac

# ── the unit's start ───────────────────────────────────────────────────────
REQ_ID="$(run_id)" || exit 1
REQ_JSON="$(run_payload)"
STARTED_AT="$(date -Is)"
TARGETS="$(jq -c '
  if (.targets | type) == "array"
  then [ .targets[] | { container: (.container // ""), toTag: (.toTag // "") } ]
  else []
  end' <<<"$REQ_JSON")"
ACTOR="$(jq -r '.actor // "daedalus"' <<<"$REQ_JSON")"
override="$(site_engine_override)"

# The header 6.7.2's comparison already reads (compare.rs `Header::Image`):
# what the machine is built from, the same object in the trace.
HEADER="$(jq -cn --arg id "$REQ_ID" --argjson t "$TARGETS" --arg a "$ACTOR" --slurpfile p "$PINS" \
  --argjson s "$(trace_site "$override")" \
  '{t: "header", kind: "image", id: $id, request: {targets: $t, actor: $a}, pins: $p[0], site: $s}')"
trace_on && trace_put "$HEADER"

export REQ_ID STARTED_AT
exec daedalus-agent image-update --step "$0" <<<"$HEADER"
