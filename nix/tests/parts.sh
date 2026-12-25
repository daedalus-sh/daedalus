# Is a part ready, and does its image bring its own init? podman is a stub.
# $1: lib/plan/assets, $2: platform/parts.
set -euo pipefail
assets=$1 parts=$2
cd "$(mktemp -d)"
mkdir bin
export PATH=$PWD/bin:$PATH
fail() { echo "FAIL: $*" >&2; exit 1; }

cat >server.py <<'P'
import http.server, sys
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response({"/ok": 200, "/moved": 302, "/no": 503}.get(self.path, 404))
        self.end_headers()
    def log_message(self, *a): pass
http.server.HTTPServer(("127.0.0.1", 8099), H).serve_forever()
P
python3 server.py & server=$!
trap 'kill $server' EXIT
answers() { bash "$assets/answers.sh" 127.0.0.1 "$@" 2>/dev/null; }
for _ in $(seq 50); do answers 8099 && break; sleep 0.1; done
answers 8099 || fail "a port that takes a call"
answers 8099 /ok || fail "200"
answers 8099 /moved || fail "302"
for path in /no /none; do ! answers 8099 "$path" || fail "$path is not ready"; done
! answers 8098 || fail "a port nobody is on"

# --- the small init process -------------------------------------------------
{ echo "#!$BASH"; cat <<'P'; } >bin/podman
case "$1 $2" in
"image exists") exit 0 ;;
"image inspect") case $5 in *Entrypoint*) printf '%b' "${ENTRYPOINT-}" ;; *) printf '%b' "${CMD-}" ;; esac ;;
*) printf '%s|' "$@" ;;
esac
P
chmod +x bin/podman
run() { IMAGE=x ARGUMENT=${ARGUMENT-} INITS=$assets/own-inits bash "$assets/podman-with-init.sh" run --name=a x; }
with='run|--init|--name=a|x|' without='run|--name=a|x|'
[ "$(ENTRYPOINT='/docker-entrypoint.sh\nserve\n' run)" = "$with" ] || fail "a plain entrypoint"
[ "$(ENTRYPOINT='/init\n' run)" = "$without" ] || fail "s6"
[ "$(ENTRYPOINT='/sbin/tini\n--\napp\n' run)" = "$without" ] || fail "tini"
[ "$(CMD='dumb-init\napp\n' run)" = "$without" ] || fail "an init as the command"
[ "$(CMD='dumb-init\n' ARGUMENT=app run)" = "$with" ] || fail "its arguments take the command's place"
[ "$(CMD='initdb\n' run)" = "$with" ] || fail "initdb is no init"
[ "$(IMAGE=x INITS=$assets/own-inits bash "$assets/podman-with-init.sh" stop a)" = "stop|a|" ] || fail "only a run has one"

# --- waiting ----------------------------------------------------------------
{ echo "#!$BASH"; cat <<'P'; } >bin/podman
case "$1" in
container) cat "state-$3" ;;
unshare) shift 3; exec "$@" ;;
esac
P
wait_for() { ANSWERS=$assets/answers.sh timeout 4 bash "$parts/parts-ready.sh" "$@"; }
echo "true 1 127.0.0.1 " >state-up
echo "false 0 " >state-down
wait_for up '' '' || fail "running is enough"
wait_for up 8099 /ok up 8099 '' || fail "both answer"
! wait_for down '' '' || fail "one that is down"
! wait_for up 8099 /no || fail "one that is not ready"
! wait_for up 8099 '' none '' '' || fail "one that is not there"
( sleep 2; echo "true 1 127.0.0.1 " >state-down ) &
wait_for down 8099 /ok || fail "one that comes later"
# Three minutes and no more, with the clock moved on.
sed 's/SECONDS + 180/SECONDS + 1/' "$parts/parts-ready.sh" >short.sh
ANSWERS=$assets/answers.sh timeout 9 bash short.sh up 8099 /no 2>said && fail "never ready"
[ "$(cat said)" = "the part up does not answer after three minutes" ] || fail "$(cat said)"
echo ok
