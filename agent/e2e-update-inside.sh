#!/usr/bin/env bash
# The container's half of e2e-update.sh: /w/old and /w/new are the two sources,
# /t cargo's target folders. Everything here is thrown away.
set -euo pipefail

feed=127.0.0.1:8099
say() { printf '\n== %s\n' "$*"; }

command -v jq >/dev/null || { apt-get -qq update && apt-get -qq install -y jq >/dev/null; }

say "A throwaway key, and both sources pointed at it"
openssl genpkey -algorithm ed25519 -out /w/key.pem
public="$(openssl pkey -in /w/key.pem -pubout -outform DER | tail -c 32 | od -An -v -tx1 | tr -d " \n")"
swap() { # file, expression: it must change something
  sed -i.was -E "$2" "$1"
  if cmp -s "$1" "$1.was"; then echo "$1: nothing matched $2" >&2; exit 1; fi
}
for tree in old new; do
  updater=/w/$tree/agent/src/node/update
  swap $updater/mod.rs "s/\"[0-9a-f]{64}\"/\"$public\"/"
  swap $updater/mod.rs 's/(let mut wait = Duration::from_secs\()30\)/\11)/'
  swap $updater/feed.rs "s#https://api\.github\.com/#http://$feed/#"
  swap $updater/probation.rs 's/(PROBATION: Duration = Duration::from_secs\()120\)/\14)/'
done
swap /w/new/agent/names/names.json 's/("release": )"[^"]*"/\1"0.6"/'

say "Building $FROM and this tree"
# One toolchain for both, installed before they would race for it.
(cd /w/new/agent && rustup toolchain install --no-self-update >/dev/null 2>&1)
build() { (cd "/w/$1/agent" && CARGO_TARGET_DIR="/t/$1" cargo build --quiet --locked --bin daedalus-agent "${@:2}"); }
build old &
old=$!
# As it ships: able to keep a home.
build new --features controller
wait "$old"
next="$(/t/new/debug/daedalus-agent version | cut -d' ' -f2)"
[ "$next" != "$FROM" ] || { echo "this tree is still $FROM" >&2; exit 1; }

say "The feed: $next, called 0.6"
site=/w/feed
repo="$site/repos/$(jq -r .repo /w/new/agent/names/names.json)"
dist="$site/dist"
arch="$(uname -m)"
# The installed one asks under the name it was built with.
asked="$site/repos/$(jq -r .repo /w/old/agent/names/names.json)"
mkdir -p "$repo" "$asked" "$dist"
cp /t/new/debug/daedalus-agent "$dist/daedalus-agent-$arch-unknown-linux-musl"
strip "$dist/daedalus-agent-$arch-unknown-linux-musl"
bash /w/new/agent/release.sh manifest "$dist" "agent-v$next" "$arch-unknown-linux-musl"
bash /w/new/agent/release.sh sign "$dist" /w/key.pem
cat "$dist/about.json"
(cd "$dist" && printf '%s\n' *) | jq -R . | jq -s --arg tag "agent-v$next" --arg at "http://$feed/dist/" \
  '[{tag_name: $tag, draft: false, prerelease: false,
     assets: map({name: ., browser_download_url: ($at + .)})}]' >"$repo/releases"
[ "$asked" = "$repo" ] || cp "$repo/releases" "$asked/releases"
(cd "$site" && exec python3 -m http.server --bind 127.0.0.1 8099 >/w/feed.log 2>&1) &
trap 'kill $(jobs -p) 2>/dev/null || true' EXIT

# One installed agent in a folder of its own: $1 the folder, $2 how many starts
# the loop gives it, $3 what version dies a moment after each start ("" none).
machine() {
  local dir="$1" n pid v
  mkdir -p "$dir/data"
  cp /t/old/debug/daedalus-agent "$dir/daedalus-agent"
  for n in $(seq "$2"); do
    v="$("$dir/daedalus-agent" version | cut -d' ' -f2)"
    echo "start $n: $v" >>"$dir/starts"
    DAEDALUS_AGENT_DATA_DIR="$dir/data" "$dir/daedalus-agent" run >>"$dir/log" 2>&1 &
    pid=$!
    if [ "$v" = "$3" ]; then
      # Dead before it could prove itself.
      (sleep 1.5; kill -9 "$pid" 2>/dev/null || true) &
    fi
    wait "$pid" || true
    sleep 0.3
  done
}
state() { jq -r "$2 // empty" "$1/data/state.json" 2>/dev/null || true; }
# Waits for a command to hold; says what the machine did when it never does.
until_true() {
  local dir="$1" what="$2" i
  shift 2
  for i in $(seq 90); do
    if "$@"; then echo "$what (${i}s)"; return; fi
    sleep 1
  done
  echo "never: $what" >&2
  cat "$dir/starts" "$dir/data/state.json" >&2
  tail -40 "$dir/log" >&2
  exit 1
}
runs() { [ -x "$1/daedalus-agent" ] && [ "$("$1/daedalus-agent" version | cut -d' ' -f2)" = "$2" ]; }
proved() { runs /w/stays "$next" && [ -z "$(state /w/stays .probation.version)" ] && [ ! -e /w/stays/daedalus-agent.old ]; }
back() { runs /w/dies "$FROM" && [ "$(state /w/dies .rolled_back.version)" = "$next" ]; }
# After the return the old one looked at the feed again, and left it alone.
refused() { back && [ "$(tail -1 /w/dies/starts | cut -d' ' -f3)" = "$FROM" ] && [ "$(state /w/dies .last_update_result)" = "up to date" ]; }

say "$FROM installs it by itself"
machine /w/stays 3 "" &
machine /w/dies 12 "$next" &
until_true /w/stays "$FROM moved to $next, and it proved itself" proved
[ "$(state /w/stays .updated_from)" = "$FROM" ]
said="$(DAEDALUS_AGENT_DATA_DIR=/w/stays/data /w/stays/daedalus-agent version)"
echo "it says: $said"
cat /w/stays/starts

say "Where $next keeps dying, $FROM comes back by itself"
until_true /w/dies "$FROM is back, and $next is not taken again" refused
cat /w/dies/starts
state /w/dies '.rolled_back | tojson'
echo E2E_OK
