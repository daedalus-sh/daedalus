#!/usr/bin/env bash
# Apps on a Mac, from a fresh data folder to nothing left: the real agent, the
# real helper signed ad hoc, a real Linux. An app of one part and one of three,
# Postgres among them, start and open at their names alone, survive hard kills
# while rows are written and while they start, a new image and one that does not
# start, and are removed. The three parts start in order, no other app reaches
# them, each one killed comes back alone, and an update whose part never answers
# goes back whole.
#
#   e2e.sh IMAGE [IMAGE2]
#
# IMAGE is a folder image.sh wrote (linux-arm64.tar.xz, pin.json); IMAGE2,
# another one, for the replacement. Needs Rust, Xcode's tools and the network
# (three images from Docker Hub); no administrator. Takes about a quarter of an hour.
# It touches its own folder in the home folder and one launchd job of its own,
# and removes both. An installed agent is left alone. Prints E2E_OK.
set -euo pipefail

[ $# -ge 1 ] || { echo "usage: $0 IMAGE [IMAGE2]" >&2; exit 2; }
here="$(cd "$(dirname "$0")" && pwd)"
agent="$here/../.."
one="$(cd "$1" && pwd)"
two="$(cd "${2:-$1}" && pwd)"
service="$(plutil -extract service raw "$agent/names/names.json")"
work="$(mktemp -d "$HOME/apps-e2e.XXXXXX")"
export DAEDALUS_AGENT_DATA_DIR="$work/d"
linux="$work/d/linux"
port=28112
started=()

say() { printf '%s  %s\n' "$(date +%T)" "$*"; }
fail() {
  echo "FAILED: $*" >&2
  tail -20 "$work/agent.log" "$linux/own/helper.log" >&2 2>/dev/null || true
  exit 1
}
clean() {
  for p in ${started[@]+"${started[@]}"}; do kill "$p" 2>/dev/null || true; done
  if [ -e "$linux/machine.json" ]; then "$work/bin/$service-linux" remove "$linux" || true; fi
  rm -rf "$work"
}
trap clean EXIT
a() { "$work/bin/$service" "$@"; }
h() { "$work/bin/$service-linux" "$1" "$linux" "${@:2}"; }
field() { plutil -extract "$1" raw - 2>/dev/null || true; }
now() { perl -MTime::HiRes=time -e 'printf "%.2f", time'; }
since() { perl -e 'printf "%.1f s", $ARGV[1] - $ARGV[0]' "$1" "$(now)"; }
# until SECONDS WORDS COMMAND…
until_() {
  local end=$((SECONDS + $1)) what="$2"
  shift 2
  until "$@" >/dev/null 2>&1; do
    [ $SECONDS -lt $end ] || fail "$what"
    sleep 0.1
  done
}
off() { ! h state | grep -q '"running":true'; }
pin() { # folder: what the agent is told to run
  python3 - "$1" "http://127.0.0.1:$port/$2/linux-arm64.tar.xz" "$work/d/linux-pin.json" <<'P'
import json, sys
p = json.load(open(sys.argv[1] + "/pin.json"))
p["url"] = sys.argv[2]
json.dump(p, open(sys.argv[3], "w"))
P
}
address() { # app: where the agent's front opens it
  local at
  at=$(lsof -nP -a -p "$serving" -iTCP -sTCP:LISTEN -Fn | sed -n 's/^n127\.0\.0\.1://p' | head -1)
  echo "http://$1.localhost:$at"
}
opens() { # app: until the front has a port, which it looks for each second
  until_ 20 "nothing opens $1" opened "$1"
}
opened() { address "$1" | grep -q "localhost:[0-9]"; }
call() { # one call to the agent inside, as the Mac'"'"'s agent makes it
  python3 - "$linux/own/calls.sock" "$1" <<'P'
import socket, sys
s = socket.socket(socket.AF_UNIX)
s.connect(sys.argv[1])
s.sendall(sys.argv[2].encode() + b"\n")
print(s.makefile().readline().strip())
P
}

inside() { # podman as the apps' user, in the Linux; what it answers
  local said
  said="$(call "$(perl -MJSON::PP -e 'print encode_json({podman => {args => [@ARGV], env => undef, limit => {secs => 60, nanos => 0}}})' -- "$@")")"
  perl -MJSON::PP -e 'my $s = decode_json($ARGV[0]); die "$s->{Err}\n" unless exists $s->{Ok}; print $s->{Ok}' -- "$said"
}
of() { inside container inspect "--format=$2" "daedalus-$1"; }

# ── what is tested ────────────────────────────────────────────────────────
say "building"
mkdir -p "$work/bin" "$work/d" "$work/www" "$work/Picked"
(cd "$agent" && cargo build --locked --bin "$service")
cp "${CARGO_TARGET_DIR:-$agent/target}/debug/$service" "$work/bin/"
"$here/helper.sh" "$work/bin/$service-linux" -
ln -s "$one" "$work/www/one"
ln -s "$two" "$work/www/two"
mkdir "$work/www/broken" "$work/broken"
tar -xf "$one/linux-arm64.tar.xz" -C "$work/broken"
head -c 1000000 /dev/zero >"$work/broken/kernel"
tar -cf "$work/www/broken/linux-arm64.tar.xz" -C "$work/broken" kernel initrd root.img
python3 - "$one/pin.json" "$work/www/broken" <<'P'
import hashlib, json, os, sys
p, f = json.load(open(sys.argv[1])), sys.argv[2] + "/linux-arm64.tar.xz"
p.update(sha256=hashlib.sha256(open(f, "rb").read()).hexdigest(), size=os.path.getsize(f))
json.dump(p, open(sys.argv[2] + "/pin.json", "w"))
P
rm -rf "$work/broken"
python3 -m http.server "$port" --bind 127.0.0.1 --directory "$work/www" >/dev/null 2>&1 &
started+=($!)
# It reaches nobody: no feed, no home.
cat >"$work/d/config.toml" <<'X'
updates = "report"
telemetry = "off"
settings_address = "127.0.0.1:9"
allow = []
allow_version = 2
X
serve() {
  "$work/bin/$service" serve >>"$work/agent.log" 2>&1 &
  serving=$!
  started+=("$serving")
  until_ 20 "the agent does not answer" a containers status
}
pin "$one" one
serve

# ── first start ───────────────────────────────────────────────────────────
if a allow | grep -q '^o[nf]* *apps '; then fail "a screen offers apps before 10.5"; fi
a containers on >/dev/null
[ ! -e "$linux" ] || fail "something was brought before an app needed it"
t=$(now)
a containers apply "$here/e2e/two-apps.json"
say "two apps from nothing, downloads included: $(since "$t")"
opens web
web=$(address web) notes=$(address notes)
# "It runs." is said of what is on the disk: a database's first files too.
kill -9 "$(pgrep -f "$work/bin/$service-linux run")"
sleep 1
until_ 90 "killed right after its first start, the database is broken" \
  curl -fsS -m 2 "$notes/notes?limit=1"
say "killed right after the first start: whole"
until_ 90 "killed right after its first start, the page is gone" curl -fsS -m 2 -o /dev/null "$web/"
curl -fsS "$web/" | grep -q "served by the small Linux" || fail "web"
curl -fsS "$notes/notes" | grep -q '^\[\]$' || fail "notes"

# ── through the front alone ───────────────────────────────────────────────
helper=$(pgrep -f "$work/bin/$service-linux run")
if lsof -nP -a -p "$helper" -iTCP -sTCP:LISTEN | tail -n +2 | grep .; then
  fail "the Linux has a port of its own"
fi
if lsof -nP -a -p "$serving" -iTCP -sTCP:LISTEN | tail -n +2 | grep -vE ' (127\.0\.0\.1|\[::1\]):'; then
  fail "the front listens beyond this Mac"
fi
[ "$(curl -s -o /dev/null -w '%{http_code}' -H 'Host: example.org' "http://127.0.0.1:${web##*:}/")" = 404 ] || fail "another name opens something"
say "the apps open at their names, on this Mac alone"

# ── an app has parts ──────────────────────────────────────────────────────
parts="notes.db notes.page notes.web"
in_order() {
  local db page web
  db=$(of notes.db "{{.State.StartedAt.UnixNano}}")
  page=$(of notes.page "{{.State.StartedAt.UnixNano}}")
  web=$(of notes.web "{{.State.StartedAt.UnixNano}}")
  if [ "$web" -le "$db" ] || [ "$web" -le "$page" ]; then fail "the parts did not start in order"; fi
  if call '{"wrote":"daedalus-notes.web"}' | grep -qi "connection refused"; then fail "a part started before its database answered"; fi
}
in_order
[ "$(of notes.db "{{.Config.StopTimeout}}")" -eq 60 ] || fail "the time to stop"
[ "$(of notes.web "{{.Config.StopTimeout}}")" -eq 30 ] || fail "the time to stop"
if inside exec daedalus-web.web cat /proc/1/comm | grep -q nginx; then fail "no small init process: is catatonit in the image?"; fi
inside exec daedalus-notes.page getent hosts notes-db >/dev/null || fail "a part does not know another by its name"
if inside exec daedalus-web.web getent hosts notes-db >/dev/null 2>&1; then fail "another app knows the name of a part"; fi
db=$(of notes.db "{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}" | xargs)
inside exec daedalus-notes.page nc -z -w 3 "$db" 5432 || fail "a part does not reach another"
if inside exec daedalus-web.web nc -z -w 3 "$db" 5432 2>/dev/null; then fail "another app reaches a part"; fi
say "three parts, in order; no other app knows or reaches them"
pids() { for p in $parts; do echo "$p $(of "$p" "{{.State.Running}} {{.State.Pid}}")"; done; }
again() { [ "$(pids | grep -c " true ")" -eq 3 ] && [ "$(pids | grep "^$1 ")" != "$(grep "^$1 " <<<"$before")" ]; }
for one_part in $parts; do
  before=$(pids)
  inside kill "daedalus-$one_part" >/dev/null
  until_ 90 "$one_part did not come back" again "$one_part"
  [ "$(pids | grep -v "^$one_part ")" = "$(grep -v "^$one_part " <<<"$before")" ] || fail "$one_part took another part with it"
done
until_ 30 "notes does not answer" curl -fsS -m 2 "$notes/notes"
say "each part killed: it came back alone"
perl -pe 's/"ready": \{ "port": 5432 \}/"ready": { "port": 5433 }/; s/"stopSeconds": 60/"stopSeconds": 61/' "$here/e2e/two-apps.json" >"$work/never.json"
if a containers apply "$work/never.json" 2>"$work/never"; then fail "a part that never answers was taken"; fi
grep -q "does not answer on port 5433.*What ran before runs again" "$work/never" || fail "$(cat "$work/never")"
curl -fsS "$notes/notes" >/dev/null || fail "notes is not back"
say "a part that never answers: what ran before runs again"

# ── a folder that was picked, and nothing around it ───────────────────────
echo "picked by a person" >"$work/Picked/index.html"
if a containers place files shared "$HOME" 2>/dev/null; then fail "the home folder was shared"; fi
a containers place files shared "$work/Picked" >/dev/null
a containers apply "$here/e2e/with-a-folder.json"
curl -fsS "$(address files)/" | grep -q "picked by a person" || fail "the folder"
mkdir "$work/Another"
a containers place files another "$work/Another" >/dev/null
curl -fsS "$(address files)/" | grep -q "picked by a person" || fail "another folder took this one away"
seen=$(call "{\"podman\":{\"args\":[\"unshare\",\"sh\",\"-c\",\"find $HOME -maxdepth 2 | sort\"],\"env\":null,\"limit\":{\"secs\":20,\"nanos\":0}}}")
[ "$seen" = "{\"Ok\":\"$HOME\\n$work\\n$work/Another\\n$work/Picked\\n\"}" ] || fail "the Linux sees more of the home: $seen"
a containers undo >/dev/null
say "a picked folder is served, and the Linux sees nothing around it"

# ── killed while it writes ────────────────────────────────────────────────
row=0
write() { # rows, one by one, each noted once it was answered
  while [ -e "$work/writing" ]; do
    row=$((row + 1))
    if curl -fsS -m 2 -o /dev/null -H 'content-type: application/json' \
      -d "{\"id\":$1$row,\"said\":\"$row\"}" "$notes/notes" 2>/dev/null; then
      echo "$1$row" >>"$work/answered"
    fi
  done
}
kept() {
  curl -fsS "$notes/notes?select=id" |
    python3 -c '
import json, sys
have = {r["id"] for r in json.load(sys.stdin)}
want = {int(l) for l in open(sys.argv[1])}
print(len(want), "answered,", len(want - have), "lost")
sys.exit(bool(want - have))' "$work/answered"
}
for i in 1 2 3; do
  touch "$work/writing"
  write "$i" &
  writer=$!
  sleep 4
  kill -9 "$(pgrep -f "$work/bin/$service-linux run")"
  t=$(now)
  sleep 0.5
  until_ 90 "the apps did not come back" curl -fsS -m 2 "$notes/notes?limit=1"
  back=$(since "$t")
  rm "$work/writing"
  wait "$writer" || true
  rows=$(kept) || fail "a row that was answered is gone"
  say "killed hard: back in $back; rows $rows"
done
# And while they start: at the first part, and once all are there.
up_() { [ "$(of "$1" "{{.State.Running}}" | xargs)" = true ]; }
for one_part in notes.db notes.web; do
  kill -9 "$(pgrep -f "$work/bin/$service-linux run")"
  sleep 1
  until_ 90 "$one_part did not start" up_ "$one_part"
done
kill -9 "$(pgrep -f "$work/bin/$service-linux run")"
sleep 1
until_ 90 "the apps did not come back" curl -fsS -m 2 "$notes/notes?limit=1"
in_order
rows=$(kept) || fail "a row that was answered is gone"
say "killed while they start: back in order; rows $rows"
kill -9 "$serving"
up_ web.web || fail "the apps need the agent to go on"
serve
until_ 30 "the front did not come back" curl -fsS -m 2 "$web/"
say "the agent killed: the apps went on"

# ── the time ──────────────────────────────────────────────────────────────
h time $(($(date +%s) * 1000 - 28800000)) >/dev/null
sleep 72
late=$(h time | field off_ms)
[ "${late#-}" -lt 1000 ] || fail "the Linux is $late ms off"
say "eight hours behind, and right again by itself"

# ── another image, and one that does not start ────────────────────────────
runs() { h state | field image | xargs basename; }
want() { plutil -extract sha256 raw "$1/pin.json"; }
if [ "$one" != "$two" ]; then
  pin "$two" two
  t=$(now)
  a containers check "$here/e2e/two-apps.json" >/dev/null
  until_ 90 "the apps did not come back" curl -fsS -m 2 "$notes/notes?limit=1"
  [ "$(runs)" = "$(want "$two")" ] || fail "the new image does not run"
  rows=$(kept) || fail "a row that was answered is gone"
  say "another image: apps back in $(since "$t"); rows $rows"
fi
pin "$work/www/broken" broken
t=$(now)
a containers check "$here/e2e/two-apps.json" >/dev/null || fail "no way back"
until_ 90 "the apps did not come back" curl -fsS -m 2 "$notes/notes?limit=1"
[ "$(runs)" = "$(want "$two")" ] || fail "the last image does not run"
rows=$(kept) || fail "a row that was answered is gone"
say "an image that does not start: the last one back in $(since "$t"); rows $rows"

# ── only while an app needs it ────────────────────────────────────────────
a containers apply "$here/e2e/nothing.json" >/dev/null
t=$(now)
until_ 100 "the Linux runs for nobody" off
say "no app left: the Linux stopped after $(since "$t")"
t=$(now)
a containers undo >/dev/null
opens notes
rows=$(kept) || fail "a row that was answered is gone"
say "and is back with both in $(since "$t"); rows $rows"

# ── off keeps, remove does not ────────────────────────────────────────────
pin "$two" two
a containers off
[ "$(cd "$linux" && find . -type f | sort | xargs)" = "./machine.json ./own/data.img" ] || fail "off left $(find "$linux")"
a containers on >/dev/null
a containers apply "$here/e2e/two-apps.json" >/dev/null
opens notes
notes=$(address notes)
rows=$(kept) || fail "a row that was answered is gone"
say "off and on again: rows $rows"
job=$(plutil -extract label raw "$linux/machine.json")
a containers remove-all --sure
[ ! -e "$linux" ] && [ ! -e "$work/d/containers" ] || fail "files stay"
if launchctl print "gui/$(id -u)/$job" >/dev/null 2>&1; then fail "the job stays"; fi
if pgrep -f "$work/bin/$service-linux" >/dev/null; then fail "a program stays"; fi
say "removed: no file, no job, no program"
echo E2E_OK
