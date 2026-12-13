# replication-recent — each replica's newest snapshot is younger than
# MAX_AGE_HOURS. Read from the replica itself, so it survives a reboot that
# forgets when the replication unit last ran.
# Set ahead: REPLICATIONS (a TSV file of source, target), MAX_AGE_HOURS.

now=$(date +%s)
bad=0
while IFS=$'\t' read -r _source target; do
  [ -n "$target" ] || continue
  newest=$(zfs list -H -p -t snapshot -o creation -s creation -d 1 "$target" 2>/dev/null | tail -n1 || true)
  if [ -z "$newest" ]; then
    printf '%s\tno snapshot on the replica\n' "$target"
    bad=1
    continue
  fi
  age=$(((now - newest) / 3600))
  if [ "$age" -ge "$MAX_AGE_HOURS" ]; then
    printf '%s\tnewest snapshot is %sh old\n' "$target" "$age"
    bad=1
  fi
done <"$REPLICATIONS"
exit "$bad"
