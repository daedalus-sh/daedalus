# What the Rust updaters would have done, beside what the bash verb did
# (Daedalus 1.0 wave 6.7.2): the ExecStopPost of the image, version and
# engine update units while `fleet.daedalus.updatesPlan = "compare"`, after
# their reapers, so the status file it reads is the run's last word.
#
# $1 is the run (the unit's instance). Its trace is $TRACE_DIR/<run>.jsonl,
# written by the verb (host/update-trace.sh); `daedalus-agent updates-compare`
# replays it against the machine the same request builds and prints one JSON
# line: the verdict (match, differ, cut, invalid), the run, its kind, and for
# anything but a match the first step where the two part and why, by effect
# kind and field name only. The line is kept in $RESULTS (the last 500) and
# written to the journal. It is also counted, by kind and verdict, in
# $COUNTS, which the controller exports as
# `daedalus_updates_plan_comparisons_total` (controller/updates_plan.rs).
# Never fails the unit: a comparison is a report.

set -uo pipefail

run="${1-}"
[ -n "$run" ] || exit 0
trace="$TRACE_DIR/$run.jsonl"
# A verb refused before it wrote anything (a busy helper, a bad run file).
[ -s "$trace" ] || exit 0

if ! verdict="$(daedalus-agent updates-compare "$trace" "$VERBS_DIR" 2>/dev/null)" || [ -z "$verdict" ]; then
  verdict="$(jq -cn --arg r "$run" '{verdict: "invalid", run: $r, detail: "the comparison did not run"}')"
fi

kept="$(mktemp "$RESULTS.XXXXXX")" || exit 0
{
  tail -n 499 "$RESULTS" 2>/dev/null || true
  printf '%s\n' "$verdict"
} >"$kept"
chmod 0644 "$kept"
mv -f "$kept" "$RESULTS" || rm -f "$kept"

# The counter: one more for this kind and verdict, under a lock (two
# update units can end together).
kind="$(jq -r '.kind // "" | if . == "" then "unknown" else . end' <<<"$verdict" 2>/dev/null)" || kind=unknown
word="$(jq -r '.verdict // "invalid"' <<<"$verdict" 2>/dev/null)" || word=invalid
(
  flock -x 9 || exit 0
  next="$(mktemp "$COUNTS.XXXXXX")" || exit 0
  if jq -c --arg k "$kind" --arg v "$word" \
    '(if type == "object" then . else {} end) | .[$k][$v] = ((.[$k][$v] // 0) + 1)' \
    "$COUNTS" >"$next" 2>/dev/null || jq -cn --arg k "$kind" --arg v "$word" '{($k): {($v): 1}}' >"$next"; then
    chmod 0644 "$next"
    mv -f "$next" "$COUNTS" || rm -f "$next"
  else
    rm -f "$next"
  fi
) 9>>"$COUNTS.lock"

echo "updates plan: $verdict"
exit 0
