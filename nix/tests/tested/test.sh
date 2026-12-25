# nix/tested/prove.sh against a lock, a podman and registries made up here.
set -euo pipefail
export HOME=$PWD GIT_CONFIG_GLOBAL=$PWD/gitconfig WEB=$PWD/web
git config --global user.name t && git config --global user.email t@t
git config --global init.defaultBranch main
mkdir -p bin web config/site engine/nix/tested engine/nix/modules/{notes,films,old}
for c in curl podman; do printf '#!%s\n' "$BASH" >bin/$c && chmod +x bin/$c; done
cat "$CURL" >>bin/curl
echo 'cat "$WEB/running"' >>bin/podman
export PATH=$PWD/bin:$PATH

die() { echo "FAIL: $*" >&2; exit 1; }
is() { [ "$(jq -c "$1" "$list")" = "$2" ] || die "$1 is $(jq -c "$1" "$list"), not $2"; }
d() { printf "sha256:%064d" "$1"; }
prove() { PROVE_NOW=$now bash -euo pipefail "$PROVE" config engine >said 2>&1; }
# lock TIME JQ: a commit of the lock, changed so.
lock() {
  jq "$2" config/site/images.lock.json >l && mv l config/site/images.lock.json
  git -C config add -A
  GIT_COMMITTER_DATE="$1 +0000" git -C config commit -qm x
}
pin() { echo ".images[\"$1\"] = {repository: \"$2\", tag: \"$3\", digest: \"$4\"}"; }
# image REPOSITORY DIGEST ARCH...: a list, and an image of 2.5 MB for each.
image() {
  local at=web/${1%%/*}/v2/${1#*/}/manifests list='{"manifests":[{"digest":"sha256:sig","platform":{"os":"unknown","architecture":"unknown"}}' n=0 a
  mkdir -p "$at"
  for a in "${@:3}"; do
    n=$((n + 1))
    list+=",{\"digest\":\"$2-$a\",\"platform\":{\"os\":\"linux\",\"architecture\":\"$a\"}}"
    echo '{"layers":[{"size":2000000},{"size":500000}]}' >"$at/$2-$a"
  done
  echo "$list]}" >"$at/$2"
}
list=engine/nix/tested/images.json
now=2000000000 day=86400
old=$((now - 9 * day))

echo '{"images":{}}' >$list
echo '{"id":"notes","components":{"web":{"pin":"notes","repository":"docker.io/a/notes"},"db":{"build":"x"}}}' >engine/nix/modules/notes/module.json
echo '{"id":"films","components":{"web":{"pin":"films","repository":"ghcr.io/b/films"},"side":{"pin":"side"}}}' >engine/nix/modules/films/module.json
echo '{"id":"old"}' >engine/nix/modules/old/module.json
git init -q config
echo '{"images":{}}' >config/site/images.lock.json
lock $old "$(pin notes docker.io/a/notes 1.0 "$(d 1)") | $(pin films ghcr.io/b/films 7 "$(d 7)")
  | $(pin secret-app registry.home.example/me/secret-app 1 "$(d 9)") | $(pin side ghcr.io/me/private-side 1 "$(d 8)")"
image registry-1.docker.io/a/notes "$(d 1)" amd64 arm64 riscv64
# The tag has moved on since: the fingerprint of the lock is what counts.
image registry-1.docker.io/a/notes 1.0 amd64 arm64
image ghcr.io/b/films "$(d 7)" amd64
up() { echo "$1 $((now - ${3:-7200})) Up 2 hours${2:+ ($2)}"; }
{
  up "docker.io/a/notes@$(d 1)" healthy
  up "ghcr.io/b/films:7@$(d 7)"
  up "registry.home.example/me/secret-app@$(d 9)"
  up "ghcr.io/me/private-side@$(d 8)"
} >web/running

prove || die "$(cat said)"
is '.images | keys' '["films","notes"]'
is .images.notes "{\"before\":[],\"digest\":\"$(d 1)\",\"download\":{\"amd64\":2,\"arm64\":2},\"repository\":\"docker.io/a/notes\",\"tag\":\"1.0\"}"
is .images.films.download '{"amd64":2}'
# What is only this home's is in no file, on no screen and in no request.
if grep -rE 'secret|home\.example|private|side' engine/nix/tested said web/asked; then die "private"; fi
grep -q '^2 more in the lock' said || die "the count"

# Again: the same bytes, and no registry asked.
cp $list was && : >web/asked
prove && cmp was $list && [ ! -s web/asked ] || die "a second run"

# The next version: not on its first day, not where it does not run, not young, not sick.
lock $((now - 3600)) "$(pin notes docker.io/a/notes 2.0 "$(d 2)")"
image registry-1.docker.io/a/notes "$(d 2)" amd64 arm64
held() { prove || die "$(cat said)"; cmp was $list || die "$1"; grep -q "notes: not taken, .*$1" said || die "no word: $1"; }
up "docker.io/a/notes@$(d 2)" healthy >web/running
held 'less than a day'
now=$((now + 2 * day))
: >web/running && held 'does not run'
up "docker.io/a/notes@$(d 1)" >web/running && held 'does not run'
up "docker.io/a/notes@$(d 2)" healthy 60 >web/running && held 'less than an hour'
up "docker.io/a/notes@$(d 2)" unhealthy >web/running && held 'unhealthy'

# Half an answer of the registry is none.
up "docker.io/a/notes@$(d 2)" healthy >web/running
mv "web/registry-1.docker.io/v2/a/notes/manifests/$(d 2)-arm64" half
! prove && cmp was $list || die "half an answer"
grep -q 'did not say what 2.0 is' said || die "half an answer, no word"
mv half "web/registry-1.docker.io/v2/a/notes/manifests/$(d 2)-arm64"
prove || die "$(cat said)"
is '.images.notes | [.tag, .before]' "[\"2.0\",[\"$(d 1)\"]]"

# The server goes back: 2.0 is nothing to move on from.
lock $now "$(pin notes docker.io/a/notes 1.0 "$(d 1)")"
now=$((now + 2 * day))
up "docker.io/a/notes@$(d 1)" >web/running && prove
is '.images.notes | [.tag, .before]' '["1.0",[]]'

# One image and no list: its own processor; refused when its maker has a list.
one() { echo '{"config":{"digest":"sha256:c"},"layers":[{"size":3000000}]}'; }
at=web/registry-1.docker.io/v2/a/notes
mkdir -p $at/blobs && echo '{"os":"linux","architecture":"arm64"}' >"$at/blobs/sha256:c"
lock $now "$(pin notes docker.io/a/notes 3.0 "$(d 3)")"
now=$((now + 2 * day))
up "docker.io/a/notes@$(d 3)" >web/running
one >"$at/manifests/$(d 3)"
image registry-1.docker.io/a/notes 3.0 amd64 arm64
! prove && grep -q 'has a list for all' said || die "one of a list"
one >"$at/manifests/3.0"
prove || die "$(cat said)"
is .images.notes.download '{"arm64":3}'

# The lock names another image than the module: out. A module that left: gone.
lock $now "$(pin notes registry.home.example/me/notes 4 "$(d 4)")"
cp $list was && prove && cmp was $list && grep -q 'another image' said || die "another image"
echo '{"id":"films"}' >engine/nix/modules/films/module.json
prove && is '.images | keys' '["notes"]'
echo ok
