#!/usr/bin/env bash
# The first ten minutes on a real Mac, by a program: from a Mac that belongs to
# no home to an app that answers, with its times. Everything but the fingerprint
# and the phone, which take a person: this owner has a password.
#
#   first-minutes.sh [IMAGE.dmg] [APP]
#
# Run it in the account that installs Daedalus, on a Mac that never had it.
# With IMAGE.dmg it is installed first, which asks the administrator's password
# once, here instead of in the window. APP is what is picked: metube (then),
# stirling-pdf or myspeed. What it makes stays: remove Daedalus from its menu
# to run it again. Prints FIRST_MINUTES_OK.
set -euo pipefail

image="" app=metube
for a in "$@"; do case "$a" in *.dmg) image="$a" ;; *) app="$a" ;; esac; done
[ "$(uname)" = Darwin ] || { echo "this is for a Mac" >&2; exit 2; }
[ "$(id -u)" != 0 ] || { echo "run it as yourself, not as root" >&2; exit 2; }
names="$(cd "$(dirname "$0")" && pwd)/../names/names.json"
name() { plutil -extract "$1" raw "$names"; }
service="$(name service)" home="$(name home)" bundle="$(name app).app"
agent="/Library/Application Support/$service/$bundle/Contents/MacOS/$service"
work="$(mktemp -d)"
mounted=""
clean() {
  [ -z "$mounted" ] || hdiutil detach "$mounted" > /dev/null || true
  rm -rf "$work"
}
trap clean EXIT
say() { printf '%s  %s\n' "$(date +%T)" "$*"; }
fail() { echo "FAILED: $*" >&2; exit 1; }

if [ -n "$image" ]; then
  [ ! -e "$agent" ] || fail "Daedalus is on this Mac already"
  mounted="$work/image"
  mkdir "$mounted"
  hdiutil attach -readonly -nobrowse -mountpoint "$mounted" "$image" > /dev/null
  say "installing"
  sudo "$mounted/$bundle/Contents/MacOS/$service" install
fi
[ -x "$agent" ] || fail "Daedalus is not installed: give its disk image"
for _ in $(seq 60); do "$agent" status > /dev/null 2>&1 && break; sleep 1; done
if "$agent" home > /dev/null 2>&1; then fail "this Mac keeps a home already"; fi

# ── start here ────────────────────────────────────────────────────────────
begun=$SECONDS
say "Start here"
url="$("$agent" home start | grep -Eo 'http://[^[:space:]]+')"
site="${url%%/access*}" code="${url#*#}"
[ "$code" != "$url" ] || fail "the page came without a code"
host="${site#http://}" host="${host%%:*}"
[ "$host" = "$home.localhost" ] || fail "it opened at $host"
say "its page answers after $((SECONDS - begun)) s, at $site"

# curl finds a name under .localhost by itself, as the browsers do.
ask() { # path [json]
  local more=()
  [ $# -lt 2 ] || more=(-H 'Content-Type: application/json' -H "Origin: $site" -H 'Sec-Fetch-Site: same-origin' --data-binary @-)
  printf '%s' "${2:-}" | curl -sS -m 30 -b "$work/jar" -c "$work/jar" ${more[@]+"${more[@]}"} "$site$1"
}
field() { plutil -extract "$1" raw -o - - 2> /dev/null || true; }

# ── nobody but this Mac ───────────────────────────────────────────────────
wrong='{"code":"aaaaaaaa-aaaaaaaa-aaaaaaaa-aaaaaaaa","username":"bob","password":"a long enough passphrase"}'
[ "$(ask /access/api/setup "$wrong" | field signedIn)" != true ] || fail "a wrong code made an owner"
for ip in $(ifconfig | awk '$1 == "inet" && $2 !~ /^127\./ { print $2 }'); do
  for port in 80 $(seq 8480 8489); do
    if curl -s -m 3 -o /dev/null -H "Host: $host" "http://$ip:$port/"; then fail "$ip:$port answers on the network"; fi
  done
done
say "nothing of it answers on the network's addresses"

# ── the owner ─────────────────────────────────────────────────────────────
# Kept nowhere: shown, so that the person can go on with the home after this.
password="first-minutes-$(openssl rand -hex 8)"
said="$(ask /access/api/setup "{\"code\":\"$code\",\"username\":\"ana\",\"password\":\"$password\"}")"
[ "$(printf %s "$said" | field signedIn)" = true ] || fail "no owner: $said"
[ "$(ask /access/api/setup "{\"code\":\"$code\",\"username\":\"bob\",\"password\":\"$password\"}" | field signedIn)" != true ] ||
  fail "the code worked twice"
say "the owner is ana, after $((SECONDS - begun)) s"

# ── the first app ─────────────────────────────────────────────────────────
revision="$(ask /operations/bootstrap | field revision)"
act() { # operation [input]
  local input=""
  [ $# -lt 2 ] || input=",\"input\":$2"
  ask "/operations/$1" "{\"id\":\"$1\",\"version\":1,\"requestId\":\"$(uuidgen | tr '[:upper:]' '[:lower:]')\",\"revision\":\"$revision\"$input}"
}
of() { # field: of the picked app
  local i
  for i in 0 1 2; do
    if [ "$(printf %s "$seen" | field "value.apps.$i.id")" = "$app" ]; then printf %s "$seen" | field "value.apps.$i.$1"; fi
  done
}
seen="$(act home.own)"
[ "$(of stands)" = offered ] || fail "$app is not offered: $seen"
say "$app: $(of download) MB to download"
seen="$(act home.add_app "{\"id\":\"$app\"}")"
last=""
until [ "$(of stands)" = runs ]; do
  [ $((SECONDS - begun)) -lt 1500 ] || fail "$app does not run: $seen"
  now="$(printf %s "$seen" | field value.doing) $(of problem)"
  [ "$now" = "$last" ] || say "$now"
  last="$now"
  sleep 1
  seen="$(act home.own)"
done
address="$(of address)"
for _ in $(seq 60); do
  status="$(curl -sS -m 10 -o "$work/page" -w '%{http_code}' -L "$address" || true)"
  [ "$status" != 200 ] || break
  sleep 1
done
[ "$status" = 200 ] || fail "$address answers $status"
say "$app answers at $address after $((SECONDS - begun)) s"

cat <<P

Now by hand, on the page that opens (sign in as ana, password $password):
  You › Add one: a passkey, with a finger.
  On your phone › Show a code: scan it in Daedalus on an iPhone on the same
  Wi-Fi, say it is yours, and open $app there.
P
open "$site"
echo FIRST_MINUTES_OK
