# The root unit's fixed callback protocol. Only the Rust machine chooses
# effects. Every call starts in the same wrapper with the same Nix tools.
STATUS="$VERBS_DIR/$UPDATE_KIND-update-status.json"
LOGFILE="$VERBS_DIR/$UPDATE_KIND-update-last.log"
ok() { printf '%s\n' '{"reply":"ok"}'; }
error_reply() { jq -cn --arg e "$1" '{reply:"err",value:$e}'; }
text_reply() { jq -cn --arg v "$1" '{reply:"text",value:$v}'; }
effect_field() { jq -er --arg key "$1" '.[$key]' <<<"$EFFECT"; }
logged() {
  local reason="$1"
  shift
  if log_run "$LOGFILE" "$@"; then ok; else error_reply "$reason"; fi
}

# Scope a commit to the files the machine reviewed. Refuse to push a
# different commit if someone else moved the branch during verification.
commit_files() {
  local repo="$1" paths=() messages=() args=() m sha
  mapfile -d '' -t paths < <(jq -j '.paths[] + "\u0000"' <<<"$EFFECT")
  mapfile -d '' -t messages < <(jq -j '.message[] + "\u0000"' <<<"$EFFECT")
  for m in "${messages[@]}"; do args+=(-m "$m"); done
  [ "${#paths[@]}" -gt 0 ] || exit 1
  if ! log_run "$LOGFILE" git_op "$repo" -c "user.name=$(commit_name)" -c "user.email=$(commit_email)" \
    commit -q "${args[@]}" -- "${paths[@]}"; then
    error_reply "git commit failed"
    return
  fi
  sha="$(git_op "$repo" rev-parse HEAD)"
  printf '%s\n' "$sha" >"$WORK/commit"
  jq -cn --arg s "$sha" '{reply:"sha",value:$s}'
}

check_base() {
  [ "$(git_op "$1" rev-parse HEAD)" = "$(<"$WORK/commit")" ] &&
    git_op "$1" diff --quiet HEAD -- &&
    git_op "$1" diff --cached --quiet HEAD --
}

maintenance_main() {
  case "${1-}" in
  --status)
    jq -c --arg s "$STARTED_AT" --arg f "$(date -Is)" '. + {startedAt:$s,finishedAt:$f}' |
      write_json_atomic "$STATUS"
    ;;
  --step)
    EFFECT="$(cat)"
    run_effect "$(effect_field effect)"
    ;;
  "")
    REQ_ID="$(run_id)"
    REQ_JSON="$(run_payload)"
    STARTED_AT="$(date -Is)"
    WORK="$(mktemp -d)"
    trap 'rm -rf -- "$WORK"' EXIT
    if [ "$UPDATE_KIND" = engine ]; then
      trap 'as_operator rm -rf -- "$STAGE"; rm -rf -- "$WORK"' EXIT
    fi
    export REQ_ID STARTED_AT WORK
    local header
    header="$(update_header)"
    log_reset "$LOGFILE"
    daedalus-agent maintenance-update "$UPDATE_KIND" "$0" "$VERBS_DIR/maintenance" "$MAINTENANCE_MODE" <<<"$header"
    ;;
  *) exit 2 ;;
  esac
}
