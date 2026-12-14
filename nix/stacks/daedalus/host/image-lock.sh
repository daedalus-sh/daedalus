# Validate the entire batch under the rebuild lock before publishing as the operator.
write_image_pins() {
  local lock_rel=site/images.lock.json locked before after current
  locked="$(jq -c --slurpfile pins "$PINS" --arg path "$lock_rel" '
    map(select(.changed) | $pins[0][.container].pinnedIn as $source |
        if $source.repo == "config" and $source.path == $path
        then .container = ($source.pinId // .container)
        else error("unmanaged image pin: " + .container) end)
    | group_by(.container) | map(
        if (unique_by([.repo,.fromTag,.fromDigest,.toTag,.toDigest]) | length) == 1
        then .[0] else error("conflicting moves for " + .[0].container) end)' <<<"$MOVES")" ||
    fail writing "unmanaged or conflicting image pins"
  [ "$locked" != '[]' ] || return 0
  if ! git_op "$FLAKE" ls-files --error-unmatch -- "$lock_rel" >/dev/null ||
    ! git_op "$FLAKE" diff --quiet -- "$lock_rel" ||
    ! git_op "$FLAKE" diff --cached --quiet HEAD -- "$lock_rel"; then
    fail writing "$lock_rel has uncommitted edits or is missing"
  fi
  before="$(read_as_operator "$FLAKE/$lock_rel")" || fail writing "cannot read $lock_rel"
  after="$(jq -eS --argjson moves "$locked" '
    if .managedBy != "daedalus" or .version != 1 or (keys != ["images","managedBy","version"])
    then error("invalid image lock") else . end
    | reduce $moves[] as $m (.;
        if .images[$m.container] != {repository:$m.repo, tag:$m.fromTag, digest:$m.fromDigest}
        then error("stale image pin: " + $m.container)
        elif (($m.toDigest | test("^sha256:[0-9a-f]{64}$")) and
              ($m.toTag | test("^[a-zA-Z0-9_][a-zA-Z0-9_.-]{0,127}$")))
        then .images[$m.container] |= (.tag = $m.toTag | .digest = $m.toDigest)
        else error("invalid image pin: " + $m.container) end)
    | {images}' <<<"$before")" || fail writing "invalid or stale pin in $lock_rel"
  after='{"managedBy":"daedalus","version":1,'$'\n'"${after#*$'\n'}"
  if ! current="$(read_as_operator "$FLAKE/$lock_rel")" || [ "$current" != "$before" ]; then
    fail writing "$lock_rel changed during update"
  fi
  as_operator_fn op_publish "$FLAKE/$lock_rel" 0644 json <<<"$after" ||
    fail writing "cannot publish $lock_rel"
  if ! current="$(read_as_operator "$FLAKE/$lock_rel")" || [ "$current" != "$after" ]; then
    fail writing "$lock_rel did not match the requested pins"
  fi
}
