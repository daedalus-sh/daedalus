# webapps-answer — every published hostname, asked at its health path
# through the proxy on the LAN address, answers below 500. A stalled first
# connection is common on this kind of box (a rootless port's SYN can be
# lost), so a failure is asked again twice, a little later each time.
# Set ahead: WEBAPPS (a TSV file of hostname, path), LAN_IP.

out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT

probe() {
  local host=$1 path=$2 code="" attempt
  for attempt in 1 2 3; do
    code=$(curl -sk -o /dev/null -w '%{http_code}' --connect-timeout 4 --max-time 20 \
      --resolve "$host:443:$LAN_IP" "https://$host$path" || true)
    if [ -n "$code" ] && [ "$code" != 000 ] && [ "$code" -lt 500 ]; then
      return 0
    fi
    sleep "$attempt"
  done
  printf '%s\t%s at %s\n' "$host" "${code:-no answer}" "$path"
}

i=0
while IFS=$'\t' read -r host path; do
  [ -n "$host" ] || continue
  i=$((i + 1))
  probe "$host" "$path" >"$out/$i" &
  while [ "$(jobs -rp | wc -l)" -ge 8 ]; do wait -n || true; done
done <"$WEBAPPS"
wait

result=$(cat "$out"/* 2>/dev/null || true)
[ -z "$result" ] && exit 0
printf '%s\n' "$result"
exit 1
