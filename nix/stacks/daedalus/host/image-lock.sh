# The flake's reads and edits, as the operator. The tree is theirs and
# writable by them, so root does neither by name (host/lib.sh): a link
# swapped in for a .nix file between the grep that found it and the sed that
# edits it would otherwise have root copying the link's target into a commit
# that then gets pushed. Same binaries, same flags — the operator owns every
# file here, so `sed -i`'s temp-and-rename behaves exactly as it did as root.
flake_grep() {
  as_operator grep "$@"
}
flake_sed() {
  as_operator sed "$@"
}

# Under the rebuild lock, partition by the running generation's export.
# A stale lock entry must never fall through to a digest search in Nix.
write_image_pins() {
  local lock_rel=site/images.lock.json locked legacy before after current
  local m repo from_tag from_digest to_tag to_digest primary_from primary_to files
  TOUCHED=""
  locked="$(jq -c --slurpfile pins "$PINS" --arg path "$lock_rel" '
    [.[] | select(.changed and $pins[0][.container].pinnedIn.path == $path)]' <<<"$MOVES")" ||
    fail writing "cannot determine image pin sources"
  legacy="$(jq -c --argjson locked "$locked" '. - $locked' <<<"$MOVES")" ||
    fail writing "cannot partition image pins"

  if [ "$locked" != '[]' ]; then
    # Multiple update rows can share one lock entry. Write it once and
    # refuse inconsistent requests before editing any source.
    locked="$(jq -c --slurpfile pins "$PINS" '
      map(.container = ($pins[0][.container].pinnedIn.pinId // .container))
      | group_by(.container) | map(
          if (unique_by([.repo,.fromTag,.fromDigest,.toTag,.toDigest]) | length) == 1
          then .[0] else error("conflicting moves for " + .[0].container) end)' <<<"$locked")" ||
      fail writing "conflicting moves for a shared pin"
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
  fi
  # sed pattern escaping. Digests are hex and safe; tags admit `.`, which would
  # otherwise match any character. Cheap to do properly, and this is the one
  # place in the host verbs where a regex touches source code.
  esc() { printf '%s' "$1" | sed -e 's/[][\.*^$|]/\\&/g'; }


  while read -r m repo from_tag from_digest to_tag to_digest primary_from primary_to; do
    [ -n "$m" ] || continue

    files="$(flake_grep -rlF --include='*.nix' -- "$from_digest" "$FLAKE" || true)"

    if [ -z "$files" ]; then
      # Already gone. The legitimate case is a shared literal: gluetun and
      # gluetun-argus reach ONE image string, so the first member's edit moved
      # the second's pin too. Confirm that is what happened rather than
      # assuming it.
      if flake_grep -rqF --include='*.nix' -- "$to_digest" "$FLAKE"; then
        continue
      fi
      fail writing "no .nix file holds '$m'’s pinned digest $from_digest"
    fi

    if [ "$(printf '%s\n' "$files" | wc -l)" -ne 1 ]; then
      fail writing "'$m'’s digest $from_digest appears in more than one file: $(printf '%s' "$files" | tr '\n' ' ')"
    fi

    # Digest first, so the tag edit below can anchor on a string that is now
    # unique in the file.
    flake_sed -i "s|$(esc "$from_digest")|$to_digest|g" "$files"

    if [ "$to_tag" != "$from_tag" ]; then
      if flake_grep -qF -- ":$from_tag@$to_digest" "$files"; then
        # The literal case: `repo:6.3.0-ls312@sha256:…`.
        flake_sed -i "s|:$(esc "$from_tag")@$(esc "$to_digest")|:$to_tag@$to_digest|g" "$files"
      elif flake_grep -qE "= \"$(esc "$primary_from")\";" "$files"; then
        # The interpolated case: the tag is `${immichVersion}` and the version
        # lives in a `let`. Matched on the PRIMARY of this move's own group,
        # because that is what the variable holds — a member's `-openvino`
        # suffix is in the image string, not in the variable. Per-move rather
        # than one pair for the run: a batch carries several groups, each with
        # its own primary.
        flake_sed -i "s|= \"$(esc "$primary_from")\";|= \"$primary_to\";|" "$files"
      elif flake_grep -qE "= \"$(esc "$primary_to")\";" "$files"; then
        # A lockstep sibling arriving after the primary already moved the shared
        # variable. immich's ML image reaches the SAME
        # `let` binding as its server, so by the time it is processed the tag it was
        # looking for is gone and the one they want is in its place — which is
        # success, not the failure it looks like. Their own digests still had to
        # be rewritten individually, and that happened above.
        :
      else
        fail writing "'$m' moves to tag '$to_tag' but neither a literal tag nor a version variable holding '$primary_from' was found in $files"
      fi
    fi

    case " $TOUCHED " in
    *" $files "*) ;;
    *) TOUCHED="$TOUCHED $files" ;;
    esac
  done < <(jq -r '.[] | select(.changed) | [.container, .repo, .fromTag, .fromDigest, .toTag, .toDigest, .primaryFromTag, .primaryToTag] | @tsv' <<<"$legacy")
  # Prove the rewrite landed before committing it. A sed that matched nothing
  # exits 0, so this is the only thing standing between a silent no-op and a
  # commit titled "update image" that changes nothing.
  while read -r to_digest; do
    [ -n "$to_digest" ] || continue
    flake_grep -rqF --include='*.nix' -- "$to_digest" "$FLAKE" ||
      fail writing "after editing, $to_digest is not in the flake — the rewrite did not land"
  done < <(jq -r '.[] | select(.changed) | .toDigest' <<<"$legacy")

  if [ "$locked" != '[]' ]; then
    if ! current="$(read_as_operator "$FLAKE/$lock_rel")" || [ "$current" != "$before" ]; then
      fail writing "$lock_rel changed during update"
    fi
    as_operator_fn op_publish "$FLAKE/$lock_rel" 0644 json <<<"$after" ||
      fail writing "cannot publish $lock_rel"
    if ! current="$(read_as_operator "$FLAKE/$lock_rel")" || [ "$current" != "$after" ]; then
      fail writing "$lock_rel did not match the requested pins"
    fi
    TOUCHED="$TOUCHED $lock_rel"
  fi
}
