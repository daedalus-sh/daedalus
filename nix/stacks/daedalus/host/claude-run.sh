# One pin effect per invocation. The surrounding engine unit owns the
# request header and runs its watchdog only after a completed pin.
MANIFEST_REL=nix/platform/claude-code/manifest.zst.json
RELEASES=https://downloads.claude.ai/claude-code-releases
RELEASE_KEY=https://downloads.claude.ai/keys/claude-code.asc
RELEASE_FPR=31DDDE24DDFAB679F42D7BD2BAA929FF1A7ECACE

update_header() {
  jq -cn --arg id "$REQ_ID" --argjson r "$REQ_JSON" \
    --argjson site "$(site_facts "$(site_engine_override)")" \
    '{t:"header",kind:"claude-code",id:$id,site:$site,url:"",request:{actor:($r.actor // "daedalus")}}'
}

manifest_facts() {
  jq -c '{version:(.version // ""),binary:((.platforms // {}) | to_entries[0].value.binary // "")}'
}

inspect_clone() {
  local node url clone="" git=false branch="" clean=false manifest=null
  node="$(read_as_operator "$FLAKE/flake.lock" | jq -c '.nodes[.nodes.root.inputs.daedalus // ""] |
    if . == null then null else {kind:(.original.type // ""),url:(.original.url // ""),reference:.original.ref} end')"
  printf '%s\n' "$node" >"$WORK/pin-node"
  url="$(jq -r '.url // ""' <<<"$node")"
  case "$url" in file:///*) clone="${url#file://}" ;; esac
  if [ -n "$clone" ] && [ -d "$clone/.git" ]; then
    git=true
    branch="$(git_op "$clone" rev-parse --abbrev-ref HEAD 2>/dev/null || true)"
    if git_op "$clone" diff --quiet -- "$MANIFEST_REL" && git_op "$clone" diff --cached --quiet HEAD -- "$MANIFEST_REL"; then
      clean=true
    fi
    if read_as_operator "$clone/$MANIFEST_REL" >"$WORK/original" 2>/dev/null; then
      manifest="$(manifest_facts <"$WORK/original")"
    fi
  fi
  jq -cn --argjson n "$node" --argjson g "$git" --argjson m "$manifest" --arg b "$branch" --argjson c "$clean" \
    '{reply:"claude",value:{node:$n,clone_is_git:$g,manifest:$m,branch:$b,manifest_clean:$c}}'
}

fetch_release() {
  curl -fsSL --proto '=https' --max-time 60 --retry 2 --retry-delay 2 -o "$2" "$1"
}

same_file() {
  [ "$(read_as_operator "$CLONE/$MANIFEST_REL" | sha256sum)" = "$(sha256sum <"$1")" ]
}

clean_pin() {
  [ "$(git_op "$CLONE" rev-parse --abbrev-ref HEAD)" = "$REF" ] &&
    git_op "$CLONE" diff --quiet -- "$MANIFEST_REL" &&
    git_op "$CLONE" diff --cached --quiet HEAD -- "$MANIFEST_REL" &&
    same_file "$WORK/original"
}

run_effect() {
  local version latest
  if [ -f "$WORK/pin-node" ]; then
    CLONE="$(jq -r '.url | ltrimstr("file://")' <"$WORK/pin-node")"
    REF="$(jq -r '.reference // "main"' <"$WORK/pin-node")"
  fi
  export GNUPGHOME="$WORK/gnupg"
  case "$1" in
  inspect-claude) inspect_clone ;;
  latest-release)
    if latest="$(curl -fsSL --proto '=https' --max-time 30 --retry 2 --max-filesize 256 "$RELEASES/latest")"; then
      text_reply "$latest"
    else
      error_reply "release lookup failed"
    fi
    ;;
  fetch-manifest)
    version="$(effect_field version)"
    if fetch_release "$RELEASES/$version/manifest.zst.json" "$WORK/manifest"; then
      jq -cn --argjson m "$(manifest_facts <"$WORK/manifest")" '{reply:"release",value:$m}'
    else
      error_reply "manifest fetch failed"
    fi
    ;;
  fetch-signature)
    logged "signature fetch failed" fetch_release "$RELEASES/$(effect_field version)/manifest.zst.json.sig" "$WORK/signature"
    ;;
  fetch-key) logged "key fetch failed" fetch_release "$RELEASE_KEY" "$WORK/key.asc" ;;
  import-key)
    mkdir -m 700 "$GNUPGHOME"
    logged "key import failed" gpg --batch --import "$WORK/key.asc"
    ;;
  key-fingerprints)
    gpg --batch --with-colons --fingerprint |
      jq -Rsc '{reply:"list",value:[split("\n")[] | split(":") | select(.[0]=="fpr") | .[9]]}'
    ;;
  verify-signature)
    # A bundle containing the pinned key and an unrelated signing key
    # must not authorize the latter. Check the actual signature's primary.
    if gpg --batch --status-fd 1 --verify "$WORK/signature" "$WORK/manifest" >"$WORK/verified" 2>>"$LOGFILE" &&
      awk -v want="$RELEASE_FPR" '$2=="VALIDSIG" && ($3==want || $NF==want) {found=1} END {exit !found}' "$WORK/verified"; then
      ok
    else
      error_reply "release signature did not match"
    fi
    ;;
  acquire-workspace-lock)
    as_operator dd if=/dev/null of="$WORKSPACES_DIR/.lock" oflag=append,nofollow,nonblock conv=notrunc status=none
    ok
    ;;
  fetch-clone)
    clean_pin || exit 1
    logged "fetch failed" git_op "$CLONE" fetch --quiet --prune origin "$REF"
    ;;
  ahead)
    text_reply "$(git_op "$CLONE" rev-list --count "origin/$REF..$REF")"
    ;;
  fast-forward)
    clean_pin || exit 1
    # Refuse an incoming merge when unrelated work is staged. An
    # already-synced clone needs no merge and keeps its index intact.
    if [ "$(git_op "$CLONE" rev-parse HEAD)" = "$(git_op "$CLONE" rev-parse "origin/$REF")" ]; then
      ok
      return
    fi
    git_op "$CLONE" diff --quiet && git_op "$CLONE" diff --cached --quiet HEAD || exit 1
    logged "fast-forward failed" git_op "$CLONE" merge --ff-only --quiet "origin/$REF"
    ;;
  read-manifest-version)
    text_reply "$(read_as_operator "$CLONE/$MANIFEST_REL" | jq -r '.version // ""')"
    ;;
  write-manifest)
    clean_pin || exit 1
    as_operator_fn op_publish "$CLONE/$MANIFEST_REL" 0644 json <"$WORK/manifest"
    same_file "$WORK/manifest" || exit 1
    ok
    ;;
  commit)
    [ "$(git_op "$CLONE" rev-parse --abbrev-ref HEAD)" = "$REF" ] &&
      same_file "$WORK/manifest" && git_op "$CLONE" diff --cached --quiet HEAD -- "$MANIFEST_REL" || exit 1
    commit_files "$CLONE"
    ;;
  push)
    [ "$(git_op "$CLONE" rev-parse HEAD)" = "$(<"$WORK/commit")" ] || exit 1
    logged "push failed" git_op "$CLONE" push origin "$(<"$WORK/commit"):refs/heads/$REF"
    ;;
  restore-manifest)
    [ "$(git_op "$CLONE" rev-parse --abbrev-ref HEAD)" = "$REF" ] &&
      same_file "$WORK/manifest" && git_op "$CLONE" diff --cached --quiet HEAD -- "$MANIFEST_REL" || exit 1
    as_operator_fn op_publish "$CLONE/$MANIFEST_REL" 0644 json <"$WORK/original"
    ok
    ;;
  *) exit 2 ;;
  esac
}

maintenance_main "$@"
