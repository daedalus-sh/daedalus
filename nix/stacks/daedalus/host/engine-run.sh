# The root unit owns the watchdog and survives controller replacement.
# Only the operator writes Git objects. A failed preparation has no live edits.
update_header() {
  local header
  header="$(jq -cn --arg id "$REQ_ID" --argjson r "$REQ_JSON" \
    --argjson site "$(site_facts "$(site_engine_override)")" --arg url "https://$CONTROL_PLANE_HOST$HEALTH_PATH" \
    '{kind:"engine",id:$id,site:$site,url:$url,request:{actor:($r.actor // "daedalus")}}')"
  printf '%s\n' "$header"
}

engine_nix() {
  as_operator "$ENV_BIN" HOME="$OPERATOR_HOME" /run/current-system/sw/bin/nix "$@"
}

engine_base() {
  [ "$(git_op "$FLAKE" rev-parse HEAD)" = "$(<"$WORK/base")" ] &&
    [ -z "$(git_op "$FLAKE" status --porcelain)" ] &&
    [ -z "$(site_engine_override)" ]
}

engine_fingerprint() {
  local digest
  digest="$(as_operator daedalus-agent engine-migrate --fingerprint "$1")" || return 1
  [[ "$digest" =~ ^[0-9a-f]{64}$ ]] || return 1
  printf '%s\n' "$digest"
}

engine_inspect() {
  local node clone git=false clean=false
  git_op "$FLAKE" rev-parse HEAD >"$WORK/base"
  engine_fingerprint "$FLAKE" >"$WORK/before"
  engine_base && clean=true
  node="$(read_as_operator "$FLAKE/flake.lock" | jq -c '.nodes[.nodes.root.inputs.daedalus // ""]')"
  clone="$(jq -r '.original.url // ""' <<<"$node")"
  case "$clone" in file:///*) [ ! -d "${clone#file://}/.git" ] || git=true ;; esac
  jq -cn --argjson n "$node" --argjson g "$git" --argjson c "$clean" --arg f "$ENGINE_FOLLOW" \
    '{reply:"engine",value:{follow:$f,lock_exists:true,lock_clean:$c,node:($n|if .==null then null else
       {rev:(.locked.rev//""),kind:(.original.type//""),url:(.original.url//""),reference:.original.ref,clone_is_git:$g} end)}}'
}

# The newest release's tag for the lock at $1, or nothing when the build that
# runs is the newest. The agent holds it to the release's signature.
engine_release() {
  local newest
  newest="$(as_operator daedalus-agent engine-release)" || return 1
  [ "$newest" != null ] || return 0
  jq -er '.tag | select(test("^agent-v[0-9]+[.][0-9]+[.][0-9]+$"))' <<<"$newest"
}

# The input's `github:owner/repo`, as the configuration wrote it.
engine_github() {
  read_as_operator "$1" | jq -er '.nodes[.nodes.root.inputs.daedalus].original
    | select(.type == "github") | "github:\(.owner)/\(.repo)"'
}

# Follow `main`: the input as the configuration writes it. Follow releases: the
# same input held at the release's tag; nix keeps the lock there until it is
# moved again.
engine_move() {
  local input
  if [ "$ENGINE_FOLLOW" = main ]; then
    log_run "$LOGFILE" engine_nix flake update daedalus --flake "$STAGE"
    return
  fi
  [ -n "$1" ] || return 0
  input="$(engine_github "$STAGE/flake.lock")" || return 1
  log_run "$LOGFILE" engine_nix flake lock "$STAGE" --override-input daedalus "$input/$1"
}

# The pinned input alone is updated. Keep the reviewed lock and site files
# outside the checkout until the copy builds. No migration code is sourced.
engine_resolve() {
  local node old rev tag="" changed=false
  engine_base || return 1
  git_op "$FLAKE" archive --format=tar "$(<"$WORK/base")" | as_operator tar -xf - -C "$STAGE" || return 1
  [ "$(engine_fingerprint "$STAGE")" = "$(<"$WORK/before")" ] || return 1
  if [ "$ENGINE_FOLLOW" = releases ]; then tag="$(engine_release)" || return 1; fi
  engine_move "$tag" || return 1
  node="$(read_as_operator "$STAGE/flake.lock" | jq -cer '.nodes[.nodes.root.inputs.daedalus]')" || return 1
  rev="$(jq -er '.locked.rev | select(test("^[0-9a-f]{40}$"))' <<<"$node")" || return 1
  old="$(read_as_operator "$FLAKE/flake.lock" | jq -er '.nodes[.nodes.root.inputs.daedalus].locked.rev')" || return 1
  if [ "$old" != "$rev" ]; then changed=true; fi
  jq -cn --arg rev "$rev" --argjson c "$changed" --arg tag "$tag" \
    '{reply:"locked",value:{rev:$rev,lock_changed:$c,release:($tag|if .=="" then null else . end)}}'
}

engine_build() {
  local candidate path
  engine_base || return 1
  candidate="$(engine_nix flake archive --json --no-write-lock-file "$STAGE" | jq -er '.inputs.daedalus.path')" || return 1
  [[ "$candidate" =~ ^/nix/store/[a-z0-9]{32}-[^/]+$ ]] || return 1
  as_operator daedalus-agent engine-migrate "$candidate" "$STAGE" >"$WORK/changes" || return 1
  while IFS= read -r path; do
    [[ "$path" =~ ^site/[a-z][a-z0-9.-]*\.json$ ]] || return 1
  done <"$WORK/changes"
  engine_fingerprint "$STAGE" >"$WORK/after" || return 1
  log_run "$LOGFILE" fleet-runner check "path:$STAGE#$HOSTNAME" || return 1
  built_toplevel "$LOGFILE" >"$WORK/toplevel"
  [ -s "$WORK/toplevel" ]
}

engine_commit() {
  local path reply paths=(flake.lock)
  engine_base || exit 1
  while IFS= read -r path; do paths+=("$path"); done <"$WORK/changes"
  git_op "$FLAKE" ls-files --error-unmatch -- "${paths[@]}" >/dev/null || exit 1
  # Use the untouched index and relative names even for paths with spaces.
  git_op "$FLAKE" --work-tree="$STAGE" diff --no-ext-diff --no-textconv --binary \
    --src-prefix=a/ --dst-prefix=b/ -- "${paths[@]}" >"$WORK/patch" || exit 1
  engine_base || exit 1
  [ "$(engine_fingerprint "$FLAKE")" = "$(<"$WORK/before")" ] || exit 1
  [ "$(engine_fingerprint "$STAGE")" = "$(<"$WORK/after")" ] || exit 1
  EFFECT="$(jq -c --args '.paths=$ARGS.positional' -- "${paths[@]}" <<<"$EFFECT")"
  git_op "$FLAKE" apply --index --whitespace=nowarn - <"$WORK/patch" || exit 1
  if [ "$(engine_fingerprint "$FLAKE")" = "$(<"$WORK/after")" ] &&
    reply="$(commit_files "$FLAKE")" && [ -s "$WORK/commit" ]; then
    printf '%s\n' "$reply"
    return
  fi
  # A hook may have rejected the commit. Reverse only this exact patch,
  # with both index and worktree checks. Leave concurrent edits alone.
  [ "$(git_op "$FLAKE" rev-parse HEAD)" = "$(<"$WORK/base")" ] || exit 1
  git_op "$FLAKE" apply --reverse --index --whitespace=nowarn - <"$WORK/patch" || exit 1
  engine_base || exit 1
  error_reply "engine commit failed, original files restored"
}

# Configuration revision is part of the host derivation. Check the exact
# committed source after staging and again after a compensating commit.
engine_rebuild() {
  local pin target
  check_base "$FLAKE" || return 1
  pin="git+file://$FLAKE?rev=$(<"$WORK/commit")#$HOSTNAME"
  log_run "$LOGFILE" fleet-runner check "$pin" || return 1
  target="$(built_toplevel "$LOGFILE")"
  [ -n "$target" ] && [ -x "$target/bin/switch-to-configuration" ] || return 1
  printf '%s\n' "$target" >"$WORK/toplevel"
}

engine_healthy() {
  local pid invocation boot
  [ "$(readlink -f /run/current-system)" = "$(<"$WORK/toplevel")" ] || return 1
  pid="$(systemctl show --value -p MainPID daedalus-controller.service)" || return 1
  invocation="$(systemctl show --value -p InvocationID daedalus-controller.service)" || return 1
  boot="$(</proc/sys/kernel/random/boot_id)"
  [[ "$pid" =~ ^[1-9][0-9]*$ && "$invocation" =~ ^[a-f0-9]{32}$ ]] || return 1
  [ "$(read_as_operator "$DAEDALUS_ENGINE_READY")" = "$boot $invocation $pid" ] || return 1
  [ "$(curl -sS --max-time 10 --resolve "$CONTROL_PLANE_HOST:443:$LAN_IP" -o /dev/null -w '%{http_code}' \
    "https://$CONTROL_PLANE_HOST$HEALTH_PATH" 2>/dev/null)" = 200 ] || return 1
  [ "$(systemctl show --value -p InvocationID daedalus-controller.service)" = "$invocation" ]
}

run_effect() {
  local clone branch reasons rc=0 target
  case "$1" in
  inspect-engine-input) engine_inspect ;;
  acquire-workspace-lock)
    as_operator dd if=/dev/null of="$WORKSPACES_DIR/.lock" oflag=append,nofollow,nonblock conv=notrunc status=none
    ok
    ;;
  clone-branch|fetch-clone|ahead|fast-forward)
    clone="$(effect_field clone)"
    [[ "$clone" = /* && -d "$clone/.git" ]] || exit 1
    if [ "$1" = clone-branch ]; then
      text_reply "$(git_op "$clone" rev-parse --abbrev-ref HEAD)"
      return
    fi
    branch="$(effect_field branch)"
    [ "$branch" = main ] && [ "$(git_op "$clone" symbolic-ref HEAD)" = refs/heads/main ] || exit 1
    case "$1" in
    fetch-clone) logged "fetch failed" git_op "$clone" fetch --quiet --prune origin main ;;
    ahead) text_reply "$(git_op "$clone" rev-list --count origin/main..main)" ;;
    fast-forward)
      if [ "$(git_op "$clone" rev-parse HEAD)" = "$(git_op "$clone" rev-parse origin/main)" ]; then
        ok
      elif [ -z "$(git_op "$clone" status --porcelain)" ]; then
        logged "fast-forward failed" git_op "$clone" merge --ff-only --quiet origin/main
      else
        error_reply "the local clone has pending changes"
      fi
      ;;
    esac
    ;;
  flake-update) engine_resolve || error_reply "could not stage the engine input" ;;
  restore-lock) if engine_base; then ok; else error_reply "the original checkout changed"; fi ;;
  build) if engine_build; then ok; else error_reply "site migration or build failed"; fi ;;
  commit) engine_commit ;;
  reboot-check)
    check_base "$FLAKE" || exit 1
    engine_rebuild || { error_reply "committed build failed"; return; }
    target="$(<"$WORK/toplevel")"
    reasons="$(fleet-switch-guard "$target" 2>&1)" || rc=$?
    case "$rc" in
    0) printf '%s\n' '{"reply":"reboot","value":null}' ;;
    3) jq -cn --arg r "$reasons" '{reply:"reboot",value:$r}' ;;
    *) error_reply "switch guard unavailable" ;;
    esac
    ;;
  switch)
    if [ "$(effect_field attempt)" = 1 ]; then
      quiet_begin engine-update "daedalus engine update $REQ_ID: planned restarts"
    else
      sleep "$SWITCH_DELAY"
    fi
    check_base "$FLAKE" || exit 1
    logged "switch failed" fleet-runner apply switch "git+file://$FLAKE?rev=$(<"$WORK/commit")#$HOSTNAME"
    ;;
  probe)
    if [ "$(effect_field attempt)" != 1 ]; then sleep "$PROBE_DELAY"; fi
    if engine_healthy; then text_reply 200; else text_reply 503; fi
    ;;
  revert)
    check_base "$FLAKE" && [ "$(effect_field commit)" = "$(<"$WORK/commit")" ] || exit 1
    if log_run "$LOGFILE" git_op "$FLAKE" -c "user.name=$(commit_name)" -c "user.email=$(commit_email)" revert --no-edit "$(<"$WORK/commit")"; then
      git_op "$FLAKE" rev-parse HEAD >"$WORK/commit"
      git_op "$FLAKE" diff --exit-code --quiet "$(<"$WORK/base")" HEAD -- || exit 1
      ok
    else error_reply "revert failed"; fi
    ;;
  switch-back)
    check_base "$FLAKE" || exit 1
    if engine_rebuild && log_run "$LOGFILE" fleet-runner undo switch "git+file://$FLAKE?rev=$(<"$WORK/commit")#$HOSTNAME"; then
      for _ in {1..120}; do
        if engine_healthy; then ok; return; fi
        sleep "$PROBE_DELAY"
      done
    fi
    error_reply "previous system is not confirmed healthy"
    ;;
  push)
    check_base "$FLAKE" || exit 1
    logged "push failed" git_op "$FLAKE" push origin "$(<"$WORK/commit"):$(git_op "$FLAKE" symbolic-ref HEAD)"
    ;;
  *) exit 2 ;;
  esac
}

if [ "$#" = 0 ]; then
  if [ "$(run_verb)" = claude-code-update ]; then
    "$CLAUDE_CODE_PIN"
    pinned="$(jq -r --arg id "$(run_id)" 'select(.id==$id) | [.state,.phase]|join("/")' "$VERBS_DIR/claude-code-update-status.json")"
    [ "$pinned" = done/complete ] || exit 0
  fi
  STAGE="$(as_operator mktemp -d)"
  export STAGE SITE_LOCK
fi
maintenance_main "$@"
