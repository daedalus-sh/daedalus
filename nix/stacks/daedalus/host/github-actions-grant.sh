# Inlined after github-lib.sh. The caller supplies the approved binding,
# a root-controlled runtime parent traversable by the reader, and a fixed
# gh_actions_check callback. Only its argument may be mounted (read-only).
# The callback must wait for the reader to finish before returning.

gh_actions_cleanup() {
  local rc=$?
  if [ -n "$GH_ACTIONS_DIR" ]; then
    rm -f -- "$GH_ACTIONS_DIR/grant.json" "$GH_ACTIONS_DIR/new" || rc=1
    rmdir -- "$GH_ACTIONS_DIR" || rc=1
  fi
  if [ -f "$GH_TMP/token.json" ] && ! gh_revoke "$GH_TMP/token.json"; then
    echo "Actions grant revocation failed" >&2
    rc=1
  fi
  gh_cleanup
  exit "$rc"
}

# Keep our trap, temporary files and umask local to this one invocation.
gh_actions_with_grant() (
  set +x
  local name="$1" repo_id="$2" installation="$3" parent="$4" reader="$5" id
  [[ "$name" =~ ^[a-zA-Z0-9_-][a-zA-Z0-9_.-]{0,99}$ && "$reader" =~ ^[0-9]+$ ]] || exit 1
  for id in "$OWNER_ID" "$repo_id" "$installation"; do
    [[ "$id" =~ ^[1-9][0-9]{0,15}$ ]] && ((id <= 9007199254740991)) || exit 1
  done

  gh_init || exit 1
  [ -d "$GH_TMP" ] || exit 1
  GH_ACTIONS_DIR=""
  trap gh_actions_cleanup EXIT
  trap 'exit 1' TERM INT HUP
  gh_app_auth || exit 1
  gh_installation || { echo "${GH_REASON:-Actions installation unavailable}" >&2; exit 1; }
  jq -e --argjson inst "$installation" --arg owner "$OWNER" '
    .id == $inst and (.account.login | ascii_downcase) == ($owner | ascii_downcase)
  ' "$GH_TMP/installation.json" >/dev/null 2>&1 || exit 1

  # Address by immutable id, not a name that could have been reused.
  jq -n --argjson id "$repo_id" '
    {repository_ids: [$id], permissions: {actions:"read", contents:"read", metadata:"read"}}
  ' >"$GH_TMP/request.json" || exit 1
  gh_mint "$GH_TMP/request.json" || exit 1
  jq -e --slurpfile request "$GH_TMP/request.json" '
    .permissions == $request[0].permissions and
    (.token | length <= 4096 and test("^[A-Za-z0-9._-]+\\z")) and
    (.expires_at | fromdateiso8601 > now + 10)
  ' "$GH_TMP/token.json" >/dev/null 2>&1 || exit 1

  # Independently inspect the token's actual repository scope. Reading a
  # single /repos/owner/name does not prove that other repos are excluded.
  jq -j .token "$GH_TMP/token.json" | gh_write_config "$GH_TMP/actions.curlrc" || exit 1
  gh_api GET '/installation/repositories?per_page=2' "$GH_TMP/actions.curlrc" || exit 1
  [ "$GH_STATUS" = 200 ] || exit 1
  jq -e --argjson id "$repo_id" --argjson owner "$OWNER_ID" --arg repo "$OWNER/$name" '
    .total_count == 1 and (.repositories | type == "array" and length == 1) and
    (.repositories[0] | .id == $id and .owner.id == $owner and
      (.full_name | ascii_downcase) == ($repo | ascii_downcase))
  ' "$GH_TMP/body" >/dev/null 2>&1 || exit 1

  GH_ACTIONS_DIR="$(mktemp -d -- "$parent/grant.XXXXXXXX")" || exit 1
  jq -ce --arg repo "$OWNER/$name" --argjson installation "$installation" \
    --argjson generation "$(date +%s%N)" '
    {repo:$repo, installation:$installation, generation:$generation,
     expiresAt:(.expires_at | fromdateiso8601), permissions, token}
  ' "$GH_TMP/token.json" >"$GH_ACTIONS_DIR/new" 2>/dev/null || exit 1
  chmod 0400 "$GH_ACTIONS_DIR/new" || exit 1
  chown "$reader" "$GH_ACTIONS_DIR/new" || exit 1
  mv -- "$GH_ACTIONS_DIR/new" "$GH_ACTIONS_DIR/grant.json" || exit 1
  chmod 0711 "$GH_ACTIONS_DIR" || exit 1
  gh_actions_check "$GH_ACTIONS_DIR"
)
