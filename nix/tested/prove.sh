# prove-images CONFIG ENGINE: the versions a server has proven, written into
# the engine's own list (images.json beside this file).
#
# CONFIG is the server's configuration repository, ENGINE a checkout of this
# one. Run on the server itself, by whoever runs its containers. A version is
# proven when
#   - the committed lock has had it for a day, so it also came up after the
#     nightly restart, and
#   - a container of exactly that image has run for an hour without a stop,
#     and does not say it is unhealthy.
# What is not proven keeps the entry it had.
#
# Only an image a module of the public catalog names, with its repository, is
# looked at; of anything else in the lock only the number is said. The
# registry is asked without an account, so an image not everyone can download
# never gets in.
DAY=86400 HOUR=3600
[ $# -eq 2 ] || { echo "usage: prove-images CONFIG ENGINE" >&2; exit 2; }
config=$1 engine=$2
list=$engine/nix/tested/images.json
now=${PROVE_NOW:-$(date +%s)}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failed=0
: >"$work/proven"

git -C "$config" show HEAD:site/images.lock.json >"$work/lock"
jq -s '[.[] | (.components // {})[] | select(.pin and .repository) | {(.pin): .repository}] | add // {}' \
  "$engine"/nix/modules/*/module.json >"$work/public"
podman ps --format '{{.Image}} {{.StartedAt}} {{.Status}}' >"$work/running"
# An entry whose module left the catalog goes.
jq --slurpfile p "$work/public" '.images |= with_entries(select($p[0][.key] == .value.repository))' \
  "$list" >"$work/list"

# fetch HOST PATH: from the registry's own address, asking for leave as anyone may. `at` is its caller's folder.
fetch() {
  local url=https://$1/v2/$2 bearer realm rest
  local kinds='application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json'
  if [ ! -s "$at/token" ]; then
    bearer=$(curl -sS --max-time 20 -o /dev/null -D - -H "Accept: $kinds" "$url" | tr -d '\r' \
      | sed -n 's/^[Ww][Ww][Ww]-[Aa]uthenticate: Bearer //p')
    realm=$(sed -n 's/.*realm="\(https:[^"]*\)".*/\1/p' <<<"$bearer")
    if [ -n "$realm" ]; then
      rest=$(grep -oE '(service|scope)="[^"]*"' <<<"$bearer" | tr -d '"' | paste -sd '&')
      curl -fsS --max-time 20 "$realm?$rest" | jq -r '.token // .access_token' >"$at/token" || return 1
    fi
  fi
  # The token is read from a file, not from the arguments.
  sed 's/^/Authorization: Bearer /' "$at/token" 2>/dev/null >"$at/header" || :
  curl -fsSL --max-time 60 -H "Accept: $kinds" -H "@$at/header" "$url"
}

# download REPOSITORY TAG DIGEST: {"amd64": MB, "arm64": MB}, what there is of the two.
download() {
  local host=${1%%/*} name=${1#*/} top arch own config_blob at
  at=$(mktemp -d -p "$work")
  [ "$host" != docker.io ] || host=registry-1.docker.io
  top=$(fetch "$host" "$name/manifests/$3") || return 1
  if jq -e '.layers' <<<"$top" >/dev/null; then
    # One image and no list. Fine when its maker makes no list.
    if fetch "$host" "$name/manifests/$2" | jq -e '.manifests' >/dev/null; then
      echo "the lock has the image of one processor, and its maker has a list for all" >&2
      return 1
    fi
    config_blob=$(jq -r '.config.digest' <<<"$top")
    arch=$(fetch "$host" "$name/blobs/$config_blob" | jq -r 'select(.os == "linux").architecture') || return 1
    jq -c --arg a "$arch" "{(\$a): $SIZE} | $BOTH" <<<"$top"
    return
  fi
  for arch in amd64 arm64; do
    own=$(jq -r --arg a "$arch" \
      'first(.manifests[] | select(.platform.os == "linux" and .platform.architecture == $a)).digest // empty' <<<"$top")
    [ -n "$own" ] || continue
    fetch "$host" "$name/manifests/$own" >"$at/own" || return 1
    jq -c --arg a "$arch" "{(\$a): $SIZE}" "$at/own"
  done | jq -sc "add // {} | $BOTH"
}
SIZE='([.layers[].size] | add / 1000000 | floor)'
BOTH='with_entries(select(.key == ("amd64", "arm64"))) | if . == {} then error("no build for amd64 or arm64") else . end'

# not PIN WHY
not() { echo "$1: not taken, $2"; }

while IFS=$'\t' read -r pin wanted repository tag digest; do
  had=$(jq -r --arg p "$pin" '.images[$p].digest // ""' "$work/list")
  if [ -z "$digest" ]; then
    not "$pin" "the lock does not have it"
  elif [ "$repository" != "$wanted" ]; then
    not "$pin" "the lock has another image than the module names"
  elif [ "$digest" = "$had" ]; then
    echo "$pin: $tag, as before"
  else
    since=$(git -C "$config" log -1 --format=%ct -S"$digest" HEAD -- site/images.lock.json)
    # Podman says docker.io/a/b@sha256:…, with or without the tag.
    ran=$(awk -v r="$repository" -v d="$digest" -v now="$now" -v hour="$HOUR" '
      index($1, r) == 1 && substr($1, length($1) - length(d) + 1) == d {
        n++; if ($0 ~ /unhealthy/) sick = 1; if (now - $2 < hour) young = 1 }
      END { print !n ? "it does not run here" : sick ? "it says it is unhealthy" : young ? "it started less than an hour ago" : "" }
    ' "$work/running")
    if [ $((now - since)) -lt $DAY ]; then
      not "$pin" "the lock has had $tag for less than a day"
    elif [ -n "$ran" ]; then
      not "$pin" "$ran"
    else
      printf "%s\t%s\t%s\t%s\n" "$pin" "$repository" "$tag" "$digest" >>"$work/proven"
      # All at once: each asks its registry several times.
      # Half an answer is none, or a build would seem to be missing.
      { download "$repository" "$tag" "$digest" || : >"$work/$pin.sizes"; } >"$work/$pin.sizes" 2>"$work/$pin.why" &
    fi
  fi
done < <(jq -r --slurpfile l "$work/lock" \
  'to_entries[] | $l[0].images[.key] as $i | [.key, .value, $i.repository // "-", $i.tag // "-", $i.digest // ""] | @tsv' \
  "$work/public")
wait

while IFS=$'\t' read -r pin repository tag digest; do
  sizes=$(cat "$work/$pin.sizes")
  if [ -z "$sizes" ]; then
    not "$pin" "its registry did not say what $tag is"
    cat "$work/$pin.why" >&2
    failed=1
    continue
  fi
  # `before`, newest first, is what a computer may be moved on from. When the
  # server went back to an earlier one, those after it are not in it: what they
  # wrote the earlier one may not open.
  jq --arg p "$pin" --arg r "$repository" --arg t "$tag" --arg d "$digest" --argjson s "$sizes" '
    (.images[$p] // {before: []}) as $old
    | ([$old.digest // empty] + $old.before) as $all
    | .images[$p] = {repository: $r, tag: $t, digest: $d, download: $s,
        before: (if $all | index($d) then $all[($all | index($d)) + 1:] else $all end)}
  ' "$work/list" >"$work/next"
  mv "$work/next" "$work/list"
  echo "$pin: $tag, taken"
done <"$work/proven"

jq -r --slurpfile p "$work/public" '[.images | keys[] | select($p[0][.] == null)] | length
  | "\(.) more in the lock are not images of the public catalog, and stay out"' "$work/lock"
jq -S . "$work/list" >"$work/next"
cmp -s "$work/next" "$list" || cat "$work/next" >"$list"
exit $failed
