# shellcheck shell=bash
# Waits until each part answers: "$@" is `<container> <port> <path>` for each,
# the last two empty when running is enough. Three minutes for one, then it
# fails, and what waited is tried again.
#
# Parameters: ANSWERS (lib/plan/assets/answers.sh).
answers() {
  local state running pid address
  state=$(podman container inspect "$1" \
    --format '{{.State.Running}} {{.State.Pid}} {{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}' 2>/dev/null) || return 1
  read -r running pid address _ <<<"$state"
  [ "$running" = true ] || return 1
  [ -z "$2" ] || podman unshare nsenter --net="/proc/$pid/ns/net" \
    timeout 5 bash "$ANSWERS" "${address:-127.0.0.1}" "$2" "$3" 2>/dev/null
}
while [ $# -gt 0 ]; do
  end=$((SECONDS + 180))
  until answers "$1" "$2" "$3"; do
    if [ "$SECONDS" -ge "$end" ]; then
      echo "the part $1 does not answer after three minutes" >&2
      exit 1
    fi
    sleep 1
  done
  shift 3
done
