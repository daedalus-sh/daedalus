#!/usr/bin/env bash
# The page "Two computers in ten minutes" walked on clean virtual computers, and
# the result told to GitHub as a status of this very commit. GitHub's runners
# do not run these computers, so it is done here (Linux with KVM and nix), before
# the tag; the release's `guard` job refuses a commit without it.
#
#   agent/two-computers.sh [commit]     HEAD if none is named; it is on GitHub already
#
# The commit is built, never the files beside it. Asked again about the same
# commit, nix knows the answer and runs nothing.
set -euo pipefail
cd "$(dirname "$0")/.."
commit="$(git rev-parse --verify "${1:-HEAD}^{commit}")"
repo="$(jq -r .repo agent/names/names.json)"

tell() { # state words
  gh api --silent --method POST "repos/$repo/statuses/$commit" \
    -f context=two-computers -f state="$1" -f description="$2"
}

# Before the long part: whether it can be told at all.
tell pending "Walking the page"
log="$(mktemp)"
trap 'rm -f "$log"' EXIT
test="git+file://$PWD?rev=$commit#vmtest-two-computers"
if nix build --no-link -L "$test" 2>&1 | tee "$log"; then
  said="$(nix log "$test" 2>/dev/null | grep -o 'PAGE .*' | tail -1 || true)"
  tell success "${said:-Every step}"
  echo "$commit may be released"
else
  last="$(grep -oE "STEP [0-9]+ [a-z-]+" "$log" | tail -1 || true)"
  tell failure "The last that worked: ${last:-nothing}"
  echo "$commit may not be released" >&2
  exit 1
fi
