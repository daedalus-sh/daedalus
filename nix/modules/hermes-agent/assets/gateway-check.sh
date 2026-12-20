# shellcheck shell=bash
# Is the gateway running? — the body of hermes-agent-gateway-check,
# concatenated into a writeShellApplication wrapper in
# stacks/hermes-agent/hermes-agent.nix.
#
# Parameters (assigned by the wrapper): DASHBOARD_PORT.
#
# The gateway runs under s6 and a crash is restarted silently, so the unit and
# the container both stay up. Ask the dashboard's unauthenticated /api/status
# from inside (curl is in the image) whether the gateway is running; fail
# (-> monitoredJobs mail) when it is not. A container up less than 3 minutes
# is still booting; a stopped unit is nobody's fault here.
# A planted cron job fails it too.

[ "$(systemctl is-active podman-hermes-agent.service)" = active ] || exit 0
started=$(podman ps --filter name=^hermes-agent$ --format '{{.StartedAt}}')
if [ -z "$started" ]; then
  echo "hermes-agent gateway-check: the unit is active but the container is gone" >&2
  exit 1
fi
[ $(($(date +%s) - started)) -gt 180 ] || exit 0
status=$(podman exec hermes-agent curl -s --max-time 10 "http://127.0.0.1:${DASHBOARD_PORT}/api/status") || status=
if ! echo "$status" | jq -e '.gateway_running == true' >/dev/null 2>&1; then
  echo "hermes-agent gateway-check: /api/status does not report gateway_running" >&2
  exit 1
fi

# No scheduled job may exist. The cronjob toolset is off and the shell's
# `hermes cron` is denied, so a jobs file with jobs in it was planted (a job
# runs prompts unattended, on a timer, with the agent's tools). The scheduler
# stores them in /opt/data/cron/jobs.json, either {"jobs": [...]} or a bare
# list; an absent file is the normal case. A file that cannot be read or
# parsed fails too: it is not known to be empty.
if podman exec hermes-agent test -e /opt/data/cron/jobs.json; then
  if ! jobs=$(podman exec hermes-agent cat /opt/data/cron/jobs.json) ||
    ! echo "$jobs" | jq -e 'if type == "array" then . else (.jobs // []) end | length == 0' >/dev/null 2>&1; then
    echo "hermes-agent gateway-check: /opt/data/cron/jobs.json holds a scheduled job (or cannot be read); nothing here declares one" >&2
    exit 1
  fi
fi
