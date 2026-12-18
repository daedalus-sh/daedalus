# Version effects. Prepare changes in the unit's private scratch directory
# until all bindings are found. No partial edit on a missing second field.
update_header() {
  local header
  header="$(jq -cn --arg id "$REQ_ID" --argjson r "$REQ_JSON" --slurpfile pins "$PINS" \
    --argjson site "$(trace_site "$(site_engine_override)")" \
    '{t:"header",kind:"version",id:$id,site:$site,pins:$pins[0],request:{
      target:($r.target // ""),values:($r.values // {} | map_values(tostring)),actor:($r.actor // "daedalus")}}')"
  trace_on && trace_put "$header"
  printf '%s\n' "$header"
}

binding_pattern() {
  local escaped
  escaped="$(printf '%s' "$1" | sed -e 's/[][\.*^$|/]/\\&/g')"
  printf '^[[:space:]]*%s = "%s";[[:space:]]*(#.*)?$' "$(effect_field binding)" "$escaped"
}

find_binding() {
  local pattern rc=0
  pattern="$(binding_pattern "$(effect_field value)")"
  git_op "$FLAKE" grep --no-color -cE -e "$pattern" -- '*.nix' >"$WORK/matches" || rc=$?
  if [ "$rc" -gt 1 ]; then error_reply "cannot inspect bindings"; return; fi
  jq -Rsc --arg dir "$FLAKE/" '{reply:"list",value:[split("\n")[] | select(.!="")
    | capture("^(?<file>.*):(?<count>[0-9]+)$") | .file as $path | range(.count | tonumber) | $dir+$path]}' <"$WORK/matches"
}

scratch_path() { printf '%s/%s' "$WORK" "$(printf '%s' "$1" | sha256sum | cut -d' ' -f1)"; }

prepare_binding() {
  local file tmp pattern to
  file="$(effect_field file)"
  tmp="$(scratch_path "$file")"
  pattern="$(binding_pattern "$(effect_field from)")"
  to="$(effect_field to)"
  if [ ! -f "$tmp" ]; then
    git_op "$FLAKE" diff --quiet -- "$file" &&
      git_op "$FLAKE" diff --cached --quiet HEAD -- "$file" || exit 1
    read_as_operator "$file" >"$tmp"
    sha256sum <"$tmp" >"$tmp.base"
  fi
  [ "$(grep -cE -- "$pattern" "$tmp")" = 1 ] || exit 1
  sed -i -E "/$pattern/s/\"[^\"]*\";/\"$to\";/" "$tmp"
  if grep -qE -- "$(binding_pattern "$to")" "$tmp"; then
    printf '%s\n' '{"reply":"flag","value":true}'
  else
    printf '%s\n' '{"reply":"flag","value":false}'
  fi
}

publish_bindings() {
  local paths=() file tmp
  mapfile -d '' -t paths < <(jq -j '.paths[] + "\u0000"' <<<"$EFFECT")
  for file in "${paths[@]}"; do
    tmp="$(scratch_path "$file")"
    [ "$(read_as_operator "$file" | sha256sum)" = "$(<"$tmp.base")" ] &&
      git_op "$FLAKE" diff --cached --quiet HEAD -- "$file" || exit 1
  done
  # A rebuild reads the full tracked configuration. Refuse unrelated
  # changes before publishing even the first binding. Check the index
  # independently: a work-tree edit can cancel a staged change against HEAD.
  if ! git_op "$FLAKE" diff --quiet HEAD -- ||
    ! git_op "$FLAKE" diff --cached --quiet HEAD --; then
    log_line "$LOGFILE" "configuration has uncommitted changes or cannot be checked, no binding published"
    error_reply "configuration not clean"
    return
  fi
  for file in "${paths[@]}"; do
    tmp="$(scratch_path "$file")"
    as_operator_fn op_publish "$file" 0644 plain <"$tmp"
    [ "$(read_as_operator "$file" | sha256sum)" = "$(sha256sum <"$tmp")" ] || exit 1
  done
  commit_files "$FLAKE"
}

run_effect() {
  local reasons running keep old prefix verify_env=()
  case "$1" in
  find-binding) find_binding ;;
  rewrite-binding) prepare_binding ;;
  commit) publish_bindings ;;
  build)
    check_base "$FLAKE" || exit 1
    logged "build failed, see the update log" nixos-rebuild build --flake "$FLAKE#$HOSTNAME"
    ;;
  reboot-check)
    if reasons="$(reboot_required "$LOGFILE")"; then
      jq -cn --arg r "$reasons" '{reply:"reboot",value:$r}'
    else
      printf '%s\n' '{"reply":"reboot","value":null}'
    fi
    ;;
  snapshot) logged "snapshot failed" zfs snapshot "$(effect_field name)" ;;
  switch)
    if [ "$(effect_field attempt)" = 1 ]; then
      quiet_begin version-update "daedalus version update $REQ_ID: planned restarts"
    else
      sleep 20
    fi
    check_base "$FLAKE" || exit 1
    logged "switch failed, see the update log" nixos-rebuild switch --flake "$FLAKE#$HOSTNAME"
    ;;
  run-verifier)
    mapfile -d '' -t verify_env < <(jq -j '.env[] | .[0]+"="+.[1]+"\u0000"' <<<"$EFFECT")
    logged "verification failed" timeout 1200 env "${verify_env[@]}" "$(effect_field verifier)"
    ;;
  container-running)
    running="$(as_operator "$ENV_BIN" HOME="$OPERATOR_HOME" XDG_RUNTIME_DIR="$OPERATOR_RUNTIME_DIR" \
      "$PODMAN" inspect -f '{{.State.Running}}' "$(effect_field container)" 2>/dev/null || echo false)"
    jq -cn --arg r "$running" '{reply:"flag",value:($r=="true")}'
    ;;
  stop-container) logged "stop failed" systemctl stop "podman-$(effect_field container).service" ;;
  zfs-rollback) logged "rollback failed" zfs rollback -r "$(effect_field snapshot)" ;;
  revert)
    check_base "$FLAKE" || exit 1
    logged "revert failed" git_op "$FLAKE" -c "user.name=$(commit_name)" -c "user.email=$(commit_email)" \
      revert --no-edit "$(effect_field commit)"
    ;;
  switch-back) logged "switch back failed" nixos-rebuild switch --flake "$FLAKE#$HOSTNAME" ;;
  prune-snapshots)
    keep="$(effect_field keep)"
    prefix="$(effect_field prefix)"
    while read -r old; do
      case "$old" in
      "$keep") ;;
      "$prefix"*) log_run "$LOGFILE" zfs destroy "$old" || log_line "$LOGFILE" "could not destroy $old" ;;
      esac
    done < <(zfs list -H -t snapshot -o name -d 1 "$(effect_field dataset)" 2>/dev/null || true)
    ok
    ;;
  push)
    check_base "$FLAKE" || exit 1
    logged "push failed" git_op "$FLAKE" push origin "$(<"$WORK/commit"):$(git_op "$FLAKE" symbolic-ref HEAD)"
    ;;
  *) exit 2 ;;
  esac
}

maintenance_main "$@"
