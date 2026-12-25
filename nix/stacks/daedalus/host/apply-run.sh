# The Apply with the Rust adapter deciding (Daedalus 1.0 wave 6.5.6; the verb
# it replaced, host/apply.sh, made every decision itself): every branch is
# taken by agent/src/controller/apply_run.rs and this file only acts.
#
# Runs as root, because only root can activate a system. Every git call
# drops to the operator (host/lib.sh git_op, setpriv) so the repo never
# acquires root-owned objects. The container never runs any of this: the
# controller asks the root helper's `apply` verb with the rendered files as the
# payload, and the helper hands that to this unit as its run file.
#
# Called three ways, all from the one wrapper mkAgent writes (verbs-lib.nix):
#
#   (no argument)  the unit's start. Copies the run's payload once into a
#                  root-private file every step works from, so nothing can
#                  change the bytes between validating and committing them,
#                  and hands over to `daedalus-agent apply-run`, which holds
#                  the rebuild and site locks and calls back:
#   --step         one effect, its JSON on stdin, its reply on stdout:
#                  {"reply":"ok"}, {"reply":"err","value":…} or
#                  {"reply":"value","value":…}. A step reports what it found
#                  and does what it is told; it chooses nothing.
#   --status       the status file, from the adapter's JSON on stdin, in the
#                  shape the page reads (write_json_atomic, root's dir).
#
# The names written are the adapter's fixed list (apply_run.rs `managed`) and
# the app secrets nix lists here (VAULT_APP_SECRETS), never a name taken from
# the document. The status and the log are root's, in $VERBS_DIR, which the
# container reads and cannot write; the previous bytes a rollback trusts are
# in $PREV_DIR (host/site-lib.sh).

set -euo pipefail

STATUS="$VERBS_DIR/apply-status.json"
LOGFILE="$VERBS_DIR/apply-last.log"

# Replies go to fd 3, the step's stdout as the adapter reads it; everything
# else a helper prints goes to stderr, the journal (run_step).
reply_ok() { printf '%s\n' '{"reply":"ok"}' >&3; }
reply_err() { jq -cn --arg e "$1" '{reply: "err", value: $e}' >&3; }
reply_rc() { if [ "$1" -eq 0 ]; then reply_ok; else reply_err "${2-}"; fi; }
reply_value() { jq -cn --argjson v "$1" '{reply: "value", value: $v}' >&3; }

name_of() { jq -r '.name' <<<"$EFFECT"; }
names_of() { jq -r '.names[]' <<<"$EFFECT"; }

# The digest of site/$1 as it stands, read as the operator; `absent` when
# there is none, `unreadable` when it cannot be read.
base_digest() {
  as_operator test -e "$SITE_DIR/$1" || {
    echo absent
    return 0
  }
  { read_as_operator "$SITE_DIR/$1" | sha256sum | cut -d' ' -f1; } 2>/dev/null || echo unreadable
}

# HEAD, the base files' digests, and apps.json's bytes (null when absent).
step_facts() {
  local head digests apps f
  head="$(git_op "$SITE_DIR" rev-parse HEAD 2>/dev/null || true)"
  digests='{}'
  for f in site.json apps.json nodes.json network.json modules.json; do
    digests="$(jq -c --arg f "$f" --arg d "$(base_digest "$f")" '. + {($f): $d}' <<<"$digests")"
  done
  apps=null
  if as_operator test -e "$SITE_DIR/apps.json"; then
    apps="$({ read_as_operator "$SITE_DIR/apps.json" 2>/dev/null || true; } | jq -Rs .)"
  fi
  reply_value "$(jq -cn --arg h "$head" --argjson d "$digests" --argjson a "$apps" \
    '{head: $h, digests: $d, apps: $a}')"
}

step_backup() {
  local rc=0
  site_backup "$(name_of)" || rc=$?
  reply_rc "$rc"
}

# `jq -j` and a redirect, never a command substitution: these files end in a
# newline.
step_put() {
  local f tmp rc=0
  f="$(name_of)"
  tmp="$(mktemp)"
  jq -j --arg f "$f" '.files[$f]' "$PAYLOAD" >"$tmp"
  site_put "$f" "$tmp" || rc=$?
  rm -f "$tmp"
  reply_rc "$rc"
}

step_restore() {
  local rc=0
  site_put_back "$(name_of)" || rc=$?
  reply_rc "$rc"
}

# The document's switch (host/lib.sh site_engine_override), read after the
# write, and whether the one tree it may build from holds an engine.
step_override() {
  local on=false clone=false
  [ -z "$(site_engine_override)" ] || on=true
  { [ -f "$ENGINE_CLONE/flake.nix" ] && [ ! -L "$ENGINE_CLONE" ]; } && clone=true
  reply_value "$(jq -cn --argjson o "$on" --argjson c "$clone" '{on: $o, clone: $c}')"
}

step_stage() {
  local -a names=()
  local rc=0
  mapfile -t names < <(names_of)
  site_stage "${names[@]}" || rc=$?
  reply_rc "$rc"
}

# What the adapter needs to call the Apply a no-change: the work tree, whether
# the written files differ from HEAD, the running generation's revision, and
# whether the files committed at write time (app secrets, nodes.json) differ
# between that revision and HEAD.
step_changes() {
  local -a names=() paths=()
  local top rev unchanged=false moved=true w
  mapfile -t names < <(names_of)
  for w in "${names[@]}"; do paths+=("$SITE_DIR/$w"); done
  top="$(site_toplevel)"
  git_op "$SITE_DIR" diff --quiet HEAD -- "${paths[@]}" 2>/dev/null && unchanged=true
  rev="$(/run/current-system/sw/bin/nixos-version --configuration-revision 2>/dev/null || true)"
  git_op "$SITE_DIR" diff --quiet "${rev%-dirty}" HEAD -- "$SITE_DIR/vault/apps" "$SITE_DIR/nodes.json" 2>/dev/null && moved=false
  reply_value "$(jq -cn --arg t "$top" --argjson u "$unchanged" --arg r "$rev" --argjson m "$moved" \
    '{toplevel: $t, unchanged: $u, revision: $r, secretsMoved: $m}')"
}

step_log_reset() {
  log_reset "$LOGFILE"
  reply_ok
}

step_log_line() {
  log_line "$LOGFILE" "$(jq -r '.text' <<<"$EFFECT")"
  reply_ok
}

# This machine's runner (platform/runner/nixos.sh), with the engine clone as
# the engine when the adapter says so (the lock left alone).
runner() {
  local -a engine=()
  [ "$(jq -r '.engine' <<<"$EFFECT")" != true ] || engine=(--engine "$ENGINE_CLONE")
  fleet-runner "${engine[@]}" "$@"
}

# The document this machine is about to run. Its bytes are the reply; what
# nix says goes to the log.
plan_to() { runner plan "$FLAKE#$HOSTNAME" >"$1"; }
step_plan() {
  local out
  out="$(mktemp)"
  if log_run "$LOGFILE" plan_to "$out"; then
    jq -c '{reply: "value", value: .}' "$out" >&3
  else
    reply_err "$(log_errtail "$LOGFILE")"
  fi
  rm -f "$out"
}

# check, apply or undo, its output in the log. On a failure the reply is the
# log's tail, taken now: a later one appends to the same log. What it brought is
# on the disk before it is called done: podman takes an image for whole that a
# power cut left with empty files.
step_runner() {
  if log_run "$LOGFILE" runner "$@" "$FLAKE#$HOSTNAME"; then sync; reply_ok; else reply_err "$(log_errtail "$LOGFILE")"; fi
}

# The named files, and nothing else; the operation in the trailer. The reply
# is the short hash, or "" when none of them had a staged change.
step_commit() {
  local subject actor sha rc=0
  local -a names=()
  subject="$(jq -r '.subject' <<<"$EFFECT")"
  actor="$(jq -r '.actor' <<<"$EFFECT")"
  mapfile -t names < <(names_of)
  SITE_TRAILER="$(jq -r '.trailer' <<<"$EFFECT")"
  export SITE_TRAILER
  sha="$(site_commit "$subject" "$actor" "${names[@]}")" || rc=$?
  if [ "$rc" -eq 0 ]; then reply_value "$(jq -cn --arg s "$sha" '$s')"; else reply_err "git commit failed"; fi
}

# The live-switch guard's reasons when the built generation needs a reboot.
step_reboot_check() {
  local reasons
  reasons="$(reboot_required "$LOGFILE" || true)"
  reply_value "$(jq -cn --arg r "$reasons" '{reasons: (if $r == "" then null else $r end)}')"
}

step_quiet_begin() {
  quiet_begin apply "$(jq -r '.text' <<<"$EFFECT")" || true
  reply_ok
}

# What is not well: units down that are not in `known`, and probes traefik
# gets no answer for (deploy.sh's rule: under 500 is alive). `settle`, after an
# activation: one look after a pause when all is well, else until the
# deadline, since an app may take a minute to start. Without it, one look now.
# A runner that cannot see its units is no answer, never "none down".
step_observe() {
  local known wait=0 down silent name host path code deadline
  known="$(jq -c '.known' <<<"$EFFECT")"
  if [ "$(jq -r '.settle' <<<"$EFFECT")" = true ]; then
    sleep "${HEALTH_SETTLE:-10}"
    wait="${HEALTH_WAIT:-60}"
  fi
  deadline=$((SECONDS + wait))
  while :; do
    down="$(fleet-runner observe)"
    down="$(jq -cn --argjson n "$down" --argjson k "$known" '$n - $k')"
    silent='[]'
    while IFS=$'\t' read -r name host path; do
      code="$(curl -sk -o /dev/null -w '%{http_code}' --max-time 5 \
        --resolve "$host:443:$LAN_IP" "https://$host$path")" || code=000
      if [ "$code" = 000 ] || [ "$code" -ge 500 ]; then
        silent="$(jq -c --arg n "$name" '. + [$n]' <<<"$silent")"
      fi
    done < <(jq -r '.probes[] | [.name, .host, .path] | @tsv' <<<"$EFFECT")
    [ "$down$silent" != '[][]' ] || break
    [ "$SECONDS" -lt "$deadline" ] || break
    sleep 3
  done
  reply_value "$(jq -cn --argjson d "$down" --argjson s "$silent" '{down: $d, silent: $s}')"
}

step_push() {
  local rc=0
  log_run "$LOGFILE" git_op "$FLAKE" push || rc=$?
  reply_rc "$rc" "push failed"
}

run_step() {
  exec 3>&1 1>&2
  EFFECT="$(cat)"
  case "$(jq -r '.step' <<<"$EFFECT")" in
  facts) step_facts ;;
  backup) step_backup ;;
  put) step_put ;;
  restore) step_restore ;;
  override) step_override ;;
  stage) step_stage ;;
  changes) step_changes ;;
  log-reset) step_log_reset ;;
  log-line) step_log_line ;;
  plan) step_plan ;;
  check) step_runner check ;;
  apply | undo) step_runner "$(jq -r .step <<<"$EFFECT")" "$(jq -r .action <<<"$EFFECT")" ;;
  commit) step_commit ;;
  reboot-check) step_reboot_check ;;
  quiet-begin) step_quiet_begin ;;
  observe) step_observe ;;
  push) step_push ;;
  *) exit 2 ;;
  esac
}

# The adapter's view of the run, in the page's field order.
run_status() {
  jq -c --arg id "$REQ_ID" --arg s "$STARTED_AT" --arg f "$(date -Is)" '
    {id: $id, state, phase, outcome, note, error, startedAt: $s, finishedAt: $f, commit, operation}' |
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
STARTED_AT="$(date -Is)"
PAYLOAD="$(mktemp)"
trap 'rm -f "$PAYLOAD"' EXIT
run_payload >"$PAYLOAD"
# What the driver reads from its environment (apply_run.rs Env), beside
# the run's own three.
export REQ_ID STARTED_AT PAYLOAD LOCKFILE SITE_LOCK OPERATOR_USER SITE_DIR ENGINE_CLONE FLAKE HOSTNAME BASE_DOMAIN

daedalus-agent apply-run --step "$0" <<EOF
$(jq -cn --arg id "$REQ_ID" --arg p "$PAYLOAD" --args '{id: $id, payload: $p, appSecrets: $ARGS.positional}' "${VAULT_APP_SECRETS[@]}")
EOF
