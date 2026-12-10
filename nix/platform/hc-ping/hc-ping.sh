# shellcheck shell=bash
# hc-ping <slug> [start|fail] [patient]: one dead-man ping. Always exits 0
# unless run as "patient".
#
# Parameters, set by the wrapper: BASE_URL, KEY_PATH.
#
# A result ping (success or fail) that cannot be delivered is handed to a
# transient unit that keeps trying for ten minutes. A job that runs while the
# box is still booting finishes before healthchecks is up; without the late
# ping its check goes red on a backup that worked. A start ping is never sent
# late: arriving after the result, it would mark the job as still running.

slug="$1"
suffix="${2:-}"
mode="${3:-}"

key="$(cat "$KEY_PATH" 2>/dev/null)" || exit 0
[ -n "$key" ] || exit 0
path="$slug"
[ -z "$suffix" ] || path="$slug/$suffix"

# The URL holds the key: curl reads it from stdin, never from its arguments.
send() {
  curl -fsS -m 10 -o /dev/null "$@" --config - <<<"url = \"$BASE_URL/$key/$path?create=1\""
}

if [ "$mode" = patient ]; then
  send --retry 60 --retry-delay 10 --retry-max-time 600 --retry-all-errors
  exit
fi

send --retry 2 && exit 0
[ "$suffix" != start ] || exit 0

systemd-run --quiet --collect --no-block \
  --unit "hc-ping-late-${path//\//-}" \
  --description "Late dead-man ping for $slug" \
  "$0" "$slug" "$suffix" patient || true
exit 0
