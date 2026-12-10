# shellcheck shell=bash
# hc-ping-result <slug>: ExecStopPost. Turns systemd's $SERVICE_RESULT into a
# success or fail ping. Always exits 0.
#
# Parameters, set by the wrapper: HC_PING.

if [ "${SERVICE_RESULT:-}" = success ]; then
  "$HC_PING" "$1" || true
else
  "$HC_PING" "$1" fail || true
fi
exit 0
