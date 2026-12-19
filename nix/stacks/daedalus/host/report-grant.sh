# Separate from deploy-grant.sh. Only the reporter can read this grant.
# Same private scratch and JWT helpers as the other GitHub minters.
set -euo pipefail
gh_init
out="$OUT_DIR/github.json"
previous="$GH_TMP/previous.json"
if [ -f "$out" ] && [ ! -L "$out" ]; then
  jq -ce '.grants[0] | {token}' "$out" > "$previous"
fi

revoke_previous() {
  if [ -s "$previous" ]; then
    gh_revoke "$previous" || echo "previous report grant could not be revoked; it expires on its own" >&2
  fi
}

if [ "${1:-}" = retire ]; then
  rm -f -- "$out"
  revoke_previous
  exit 0
fi
# The helper returns success even when the primary mint throttles.
# Do not turn a repeated refresh request into an unbounded grant loop.
if [ -f "$OUT_DIR/.last" ] && [ $(( $(date +%s) - $(stat -c %Y "$OUT_DIR/.last") )) -lt 60 ]; then
  exit 0
fi
touch "$OUT_DIR/.last"
if ! gh_app_auth || ! gh_installation "$OWNER_ID" "$OWNER"; then
  if [ -n "$GH_REASON" ]; then
    echo "the owner installation is absent or suspended" >&2
  else
    echo "cannot confirm the owner installation" >&2
  fi
  exit 1
fi

printf '%s\n' '{"permissions":{"checks":"write","deployments":"write","metadata":"read"}}' >"$GH_TMP/report.json"
if ! gh_mint "$GH_TMP/report.json"; then
  echo "cannot mint the report-only grant" >&2
  exit 1
fi
if ! jq -e --slurpfile q "$GH_TMP/report.json" --slurpfile i "$GH_TMP/installation.json" \
    --argjson floor "$(($(date +%s) + 600))" '
      .permissions == $q[0].permissions
      and .repository_selection == $i[0].repository_selection
      and (.token | type == "string" and length <= 4096 and test("^[A-Za-z0-9._-]+\\z"))
      and ((.expires_at // "" | try fromdateiso8601 catch 0) > $floor)
    ' "$GH_TMP/token.json" >/dev/null 2>&1; then
  gh_revoke "$GH_TMP/token.json" || echo "refused token could not be revoked; it expires on its own" >&2
  echo "refused an out-of-scope or expiring report grant" >&2
  exit 1
fi

tmp="$OUT_DIR/.github.json.new"
rm -f -- "$tmp"
jq -c --slurpfile i "$GH_TMP/installation.json" --argjson app "$APP_ID" '
  {version:2, app:$app, grants:[{installation:$i[0].id, owner:true, permissions, token, expiresAt:(.expires_at|fromdateiso8601)}]}
' "$GH_TMP/token.json" >"$tmp"
chmod 0400 "$tmp"
chown "$REPORTER_UID" "$tmp"
mv -f -- "$tmp" "$out"
revoke_previous
