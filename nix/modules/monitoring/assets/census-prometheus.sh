# census-prometheus — one census check read from Prometheus, by MODE:
#   alerts    every firing alert, named by its labels
#   targets   every scrape target that is not up
#   probes    every probe whose last result failed (gatus_results_endpoint_success)
#   machines  every machine whose agent link is down (daedalus_agent_link_up)
# Prometheus is asked from inside its own container: its port is on a bridge,
# not on the host.
# Set ahead: MODE, CONTAINER, USER_NAME, USER_RUNTIME.

PATH="$PATH:/run/wrappers/bin"

api() {
  runuser -u "$USER_NAME" -- env -C / XDG_RUNTIME_DIR="$USER_RUNTIME" \
    podman exec "$CONTAINER" wget -qO- "http://localhost:9090$1"
}
query() {
  api "/api/v1/query?query=$(jq -rn --arg q "$1" '$q | @uri')"
}

case "$MODE" in
  alerts)
    out=$(api /api/v1/alerts | jq -r '.data.alerts[] | select(.state == "firing") | .labels
      | .alertname + (del(.alertname, .severity) | to_entries | sort_by(.key)
        | map("\(.key)=\(.value)") | join(",") | if . == "" then "" else "{" + . + "}" end)')
    ;;
  targets)
    out=$(api '/api/v1/targets?state=active' | jq -r '.data.activeTargets[] | select(.health != "up")
      | "\(.labels.job)\t\(.scrapeUrl): \(.lastError)"')
    ;;
  probes)
    out=$(query 'gatus_results_endpoint_success == 0' | jq -r '.data.result[].metric | .key // .name')
    ;;
  machines)
    out=$(query 'daedalus_agent_link_up == 0' | jq -r '.data.result[].metric | (.machine // .node) + "\t" + (.os // "")')
    ;;
  *)
    echo "census-prometheus: unknown MODE $MODE" >&2
    exit 2
    ;;
esac

[ -z "$out" ] && exit 0
printf '%s\n' "$out" | sort -u
exit 1
