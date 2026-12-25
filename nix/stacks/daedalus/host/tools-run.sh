# The effects of a change to the list of tools (agent/updates tools.rs). Root
# fetches the makers' pages and never runs a tool: the tools themselves are
# fetched and unpacked by Nix, held to the fingerprints written here.
LIST=site/tools.json

update_header() {
  jq -cn --arg id "$REQ_ID" --argjson r "$REQ_JSON" \
    --argjson site "$(site_facts "$(site_engine_override)")" \
    '{kind:"tools",id:$id,site:$site,request:{change:$r.change,actor:($r.actor // "daedalus")}}'
}

# The checkout holds nothing but what is committed.
tools_clean() {
  git_op "$FLAKE" diff --quiet HEAD -- && git_op "$FLAKE" diff --cached --quiet HEAD --
}

# The list as committed; empty where there is none yet.
tools_read() {
  if [ -e "$FLAKE/$LIST" ]; then
    git_op "$FLAKE" ls-files --error-unmatch -- "$LIST" >/dev/null 2>&1 || return 1
    read_as_operator "$FLAKE/$LIST"
  fi
}

tools_page() {
  curl -fsSL --proto '=https' --proto-redir '=https' --max-time 60 --retry 2 --retry-delay 2 \
    --max-filesize "$2" -o "$3" "$1"
}

tools_signature() {
  local key_fpr
  key_fpr="$(effect_field fingerprint)"
  if ! tools_page "$(effect_field file)" 1048576 "$WORK/signature" ||
    ! tools_page "$(effect_field key)" 1048576 "$WORK/key.asc"; then
    error_reply "the maker's signature could not be fetched"
    return
  fi
  export GNUPGHOME="$WORK/gnupg"
  rm -rf -- "$GNUPGHOME"
  mkdir -m 700 "$GNUPGHOME"
  log_run "$LOGFILE" gpg --batch --import "$WORK/key.asc" || true
  # The signature's own primary key is the one that counts: a bundle may hold
  # the right key beside one that signed.
  if gpg --batch --status-fd 1 --verify "$WORK/signature" "$WORK/page" >"$WORK/verified" 2>>"$LOGFILE" &&
    awk -v want="$key_fpr" '$2=="VALIDSIG" && ($3==want || $NF==want) {found=1} END {exit !found}' "$WORK/verified"; then
    ok
  else
    error_reply "the maker's signature does not match"
  fi
}

tools_publish() {
  tools_clean || {
    error_reply "the configuration has changes that are not committed. Nothing was changed"
    return
  }
  tools_read >"$WORK/now" || exit 1
  jq -j '.before' <<<"$EFFECT" | cmp -s - "$WORK/now" || {
    error_reply "the list changed meanwhile. Nothing was changed"
    return
  }
  jq -j '.after' <<<"$EFFECT" >"$WORK/after"
  as_operator_fn op_publish "$FLAKE/$LIST" 0644 json <"$WORK/after" || exit 1
  read_as_operator "$FLAKE/$LIST" | cmp -s - "$WORK/after" || exit 1
  # A flake sees only files git knows; a first list is new to it.
  git_op "$FLAKE" add -- "$LIST" || exit 1
  ok
}

# The system that runs names each program by its package's path.
tools_wrong() {
  local id program version path
  while IFS=$'\t' read -r id program version; do
    path="$(readlink -f "/run/current-system/sw/bin/$program" || true)"
    case "$path" in
    /nix/store/*-"$id-$version"/*) ;;
    *) printf '%s is not on %s\n' "$id" "$version" ;;
    esac
  done < <(jq -r '.holds[] | [.id,.program,.version] | @tsv' <<<"$EFFECT")
}

run_effect() {
  local reasons
  case "$1" in
  read-tools-list)
    if tools_read >"$WORK/list"; then
      jq -Rsc '{reply:"text",value:.}' <"$WORK/list"
    else
      error_reply "$LIST cannot be read"
    fi
    ;;
  fetch-page)
    if tools_page "$(effect_field url)" "$(effect_field most)" "$WORK/page" 2>>"$LOGFILE"; then
      jq -Rsc '{reply:"text",value:.}' <"$WORK/page"
    else
      error_reply "no answer"
    fi
    ;;
  check-signature) tools_signature ;;
  publish-tools-list) tools_publish ;;
  commit) commit_files "$FLAKE" ;;
  build)
    check_base "$FLAKE" || exit 1
    logged "the build failed, see the update log" fleet-runner check "$FLAKE#$HOSTNAME"
    ;;
  reboot-check)
    if reasons="$(reboot_required "$LOGFILE")"; then
      jq -cn --arg r "$reasons" '{reply:"reboot",value:$r}'
    else
      printf '%s\n' '{"reply":"reboot","value":null}'
    fi
    ;;
  switch)
    if [ "$(effect_field attempt)" = 1 ]; then
      quiet_begin tools-update "daedalus tools update $REQ_ID: planned restarts"
    else
      sleep 20
    fi
    check_base "$FLAKE" || exit 1
    logged "the switch failed, see the update log" fleet-runner apply switch "$FLAKE#$HOSTNAME"
    ;;
  verify-tools)
    tools_wrong | jq -Rsc '{reply:"list",value:(split("\n") | map(select(. != "")))}'
    ;;
  revert)
    check_base "$FLAKE" || exit 1
    logged "revert failed" git_op "$FLAKE" -c "user.name=$(commit_name)" -c "user.email=$(commit_email)" \
      revert --no-edit "$(effect_field commit)"
    ;;
  switch-back) logged "switch back failed" fleet-runner undo switch "$FLAKE#$HOSTNAME" ;;
  push)
    check_base "$FLAKE" || exit 1
    logged "push failed" git_op "$FLAKE" push origin "$(<"$WORK/commit"):$(git_op "$FLAKE" symbolic-ref HEAD)"
    ;;
  *) exit 2 ;;
  esac
}

maintenance_main "$@"
