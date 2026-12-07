# shellcheck shell=bash
# The quiet window (host/grafana-lib.sh) for a switch or a boot that no
# daedalus verb started: a `nixos-rebuild` run by hand, and every boot. Both
# restart containers on purpose, and the restarts are the very symptoms the
# quiet rules watch for. The verbs open their own window and close it when
# they finish; nothing here knows when a hand-run switch ends, so the window
# is opened for its whole length and expires on its own. It only defers
# notification: whatever still fires when it ends is mailed then.
#
# Parameters: QUIET_MINUTES, QUIET_COMMENT, WAIT_FOR_GRAFANA (1 at boot,
# when Grafana comes up after this unit can start; 0 on a switch, which
# waits for this unit and must never wait on Grafana); the grafana-lib vars.

# A daedalus verb holding a window covers this switch already.
if [ -n "$(ls -A "$QUIET_DIR" 2>/dev/null)" ]; then
  echo "a daedalus verb holds a quiet window; nothing to add"
  exit 0
fi

grafana_ready || exit 0

if [ "$WAIT_FOR_GRAFANA" = 1 ]; then
  for _ in $(seq 60); do
    grafana_api GET /api/health >/dev/null 2>&1 && break
    sleep 5
  done
fi

quiet_begin switch "$QUIET_COMMENT" "$QUIET_MINUTES"
# No quiet_end will come for this window: forget it here, so the check above
# never mistakes it for a verb's.
rm -f -- "$QUIET_DIR/switch"
echo "quiet window opened for $QUIET_MINUTES minutes"
