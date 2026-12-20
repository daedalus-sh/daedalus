# t3code-candidate: the selected T3 Code release, resolved into the values the
# pin needs, so the control plane's Update button has them ready.
#
# The pin (t3code.nix) is a version, the commit of its tag, and the hashes of
# what nix fetches for it. Only nix can compute those, so this unit does it
# ahead of time, hourly, as the operator, and writes CANDIDATE_FILE; status.sh
# carries it to the page, whose button hands the values to the control plane's
# version-update agent. That agent holds each value to the pin's pattern,
# builds before it switches and reverts on a failure, so a wrong value here
# costs a failed build, never a broken box.
#
# Releases are the tags `v<major>.<minor>.<patch>` and nothing else: upstream
# cuts several nightlies a day under other names.
: "${CANDIDATE_FILE:?}" "${PINNED_VERSION:?}" "${PINNED_CHROME_VERSION:?}" "${PINNED_CHROME_HASH:?}"
: "${NIXPKGS:?}" "${PACKAGE_NIX:?}"

repo=https://github.com/pingdotgg/t3code
fake=0000000000000000000000000000000000000000000000000000
now="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

publish() {
  local tmp="$CANDIDATE_FILE.new"
  cat >"$tmp"
  chmod 0644 "$tmp"
  mv "$tmp" "$CANDIDATE_FILE"
}

# Match a reviewed stable tag and its commit together when explicitly
# selected. A moved or missing tag must never fall through to a newer one.
selected="${SELECTED_VERSION:-}"
expected="${SELECTED_REV:-}"
if [[ -n "$selected$expected" ]]; then
  [[ "$selected" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && "$expected" =~ ^[0-9a-f]{40}$ ]] || {
    echo "invalid stable release selection" >&2
    exit 1
  }
fi
# Peeled annotated tags follow the unpeeled object in git's output.
latest="$(git ls-remote --tags "$repo" 'refs/tags/v*' |
  sed -nE 's|^([0-9a-f]{40})\trefs/tags/v([0-9]+\.[0-9]+\.[0-9]+)(\^\{\})?$|\2 \1|p' |
  while read -r tag commit; do
    if [[ -z "$selected" || "$tag" = "$selected" ]]; then printf '%s %s\n' "$tag" "$commit"; fi
  done | sort -k1,1V -s | tail -n 1)"
version="${latest%% *}"
rev="${latest##* }"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && "$rev" =~ ^[0-9a-f]{40}$ &&
  ( -z "$selected" || ( "$version" = "$selected" && "$rev" = "$expected" ) ) ]] || {
  echo "stable release tag missing or unexpected commit" >&2
  exit 1
}

newest="$(printf '%s\n%s\n' "$PINNED_VERSION" "$version" | sort -V | tail -n 1)"
if [ "$version" = "$PINNED_VERSION" ] || [ "$newest" = "$PINNED_VERSION" ]; then
  jq -n --arg v "$version" --arg now "$now" \
    '{version: $v, current: true, checkedAt: $now}' | publish
  exit 0
fi

# Already resolved (or found blocked) for this release with this nixpkgs:
# nothing to redo. A weekly bump moves NIXPKGS (the recipe, pnpm), so a
# blocked release is tried once more then.
if [ -r "$CANDIDATE_FILE" ] &&
  jq -e --arg v "$version" --arg n "$NIXPKGS" --arg rev "$rev" --arg recipe "$PACKAGE_NIX" \
    '.version == $v and .current == false and .nixpkgs == $n and .resolvedRev == $rev and .recipe == $recipe' "$CANDIDATE_FILE" >/dev/null 2>&1; then
  exit 0
fi

# A release this recipe cannot resolve is a fact about the release, not a
# failure of the box: it is written down as blocked (the page says why, and
# offers no button) and this unit succeeds, so it mails nothing and does not
# try again until a newer release or nixpkgs. Before 2026-12-08 it exited 1
# and mailed every hour for 0.1.15, whose pnpm-lock.yaml did not match its
# package.json.
block() {
  echo "$version cannot be offered: $1" >&2
  jq -n --arg v "$version" --arg now "$now" --arg n "$NIXPKGS" --arg why "$1" \
    --arg rev "$rev" --arg recipe "$PACKAGE_NIX" \
    '{resolvedRev: $rev, recipe: $recipe, version: $v, current: false, checkedAt: $now, nixpkgs: $n, blocked: $why, values: null}' | publish
  exit 0
}

echo "resolving $version ($rev)"
mapfile -t src < <(nix-prefetch-url --unpack --print-path --type sha256 "$repo/archive/$rev.tar.gz" 2>/dev/null)
srchash="${src[0]}"
srcpath="${src[1]}"

# The Chrome build this release drives (the stack provides it from the store).
chromeversion="$(sed -nE 's/^(export )?const VERSION = "([0-9]+(\.[0-9]+){3})";.*/\2/p' \
  "$srcpath/apps/server/src/preview/PreviewBrowser.ts" | head -n 1)"
[ -n "$chromeversion" ] || block "The Chrome version it drives could not be read from its source."
if [ "$chromeversion" = "$PINNED_CHROME_VERSION" ]; then
  chromehash="$PINNED_CHROME_HASH"
else
  chromehash="$(nix-prefetch-url --unpack --type sha256 \
    "https://storage.googleapis.com/chrome-for-testing-public/$chromeversion/linux64/chrome-headless-shell-linux64.zip" 2>/dev/null | tail -n 1)"
fi

# The package as the stack would build it, with a hash that cannot be right.
expr="(import $PACKAGE_NIX {
  pkgs = import $NIXPKGS { system = \"$SYSTEM\"; config.allowUnfree = true; };
  version = \"$version\"; rev = \"$rev\"; srcHash = \"$srchash\"; pnpmHash = \"$fake\"; cargoHash = \"$fake\";
})"

# Accept only a mismatch on the requested fixed-output derivation. Verify
# both trees with the computed hashes before publishing any values.
resolve_hash() {
  local target=$1 drv detail got
  drv=$(nix eval --impure --raw --expr "$target.drvPath") || return 1
  detail=$(nix build --no-link --impure --expr "$target" 2>&1 || true)
  if grep -q ERR_PNPM_OUTDATED_LOCKFILE <<<"$detail"; then return 2; fi
  grep -Fq "hash mismatch in fixed-output derivation '$drv'" <<<"$detail" || return 1
  got=$(sed -nE 's/^ *got: *(sha256-[A-Za-z0-9+/=]+)$/\1/p' <<<"$detail")
  [[ "$got" =~ ^sha256-[A-Za-z0-9+/]{43}=$ ]] || return 1
  nix hash convert --hash-algo sha256 --to nix32 "$got"
}
pnpmhash=$(resolve_hash "$expr.unwrapped.pnpmDeps") || {
  if [[ $? = 2 ]]; then
    block "Its pnpm-lock.yaml does not match its package.json, so its dependencies cannot be installed. The next release usually fixes it."
  fi
  block "Its dependencies did not install with this nixpkgs recipe."
}
cargohash=$(resolve_hash "$expr.resourceMonitor.cargoDeps.vendorStaging") ||
  block "The resource monitor dependencies could not be resolved."
expr="${expr/pnpmHash = \"$fake\"/pnpmHash = \"$pnpmhash\"}"
expr="${expr/cargoHash = \"$fake\"/cargoHash = \"$cargohash\"}"
nix build --no-link --impure --expr "[ $expr.unwrapped.pnpmDeps $expr.resourceMonitor.cargoDeps ]" >/dev/null 2>&1 ||
  block "The resolved dependency hashes could not be verified."

jq -n --arg v "$version" --arg rev "$rev" --arg s "$srchash" --arg p "$pnpmhash" --arg c "$cargohash" \
  --arg cv "$chromeversion" --arg ch "$chromehash" --arg now "$now" --arg recipe "$PACKAGE_NIX" \
  --arg n "$NIXPKGS" '{
    version: $v, current: false, checkedAt: $now, nixpkgs: $n, recipe: $recipe, resolvedRev: $rev,
    blocked: null,
    values: {version: $v, rev: $rev, srchash: $s, pnpmhash: $p, cargohash: $c, chromeversion: $cv, chromehash: $ch}
  }' | publish
echo "resolved $version"
