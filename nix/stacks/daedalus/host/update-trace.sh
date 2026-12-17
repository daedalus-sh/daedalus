# The updaters' trace (Daedalus 1.0 wave 6.7.2): with
# `fleet.daedalus.updatesPlan = "compare"` the unit sets UPDATES_TRACE, and
# the image, version, engine and Claude Code verbs write each step they take
# to it, in the words of the Rust updaters (agent/updates: an effect and the
# reply it got). Once the run has ended, `daedalus-agent updates-compare`
# replays the trace against the machine the same request builds.
#
# Off (UPDATES_TRACE unset), every helper returns at its first test: the verb
# runs no jq and writes nothing. On, a helper never fails the verb: a line it
# cannot write is a trace the comparison reports as cut, never a run that
# stops. Each helper takes a jq program and jq's own arguments (--arg,
# --argjson, --slurpfile) for the values in it.

trace_on() {
  [ -n "${UPDATES_TRACE-}" ]
}

trace_put() {
  printf '%s\n' "$1" >>"$UPDATES_TRACE" 2>/dev/null || true
}

# $1: the header's object (kind, id, request, the facts read at the start).
trace_header() {
  trace_on || return 0
  local prog="$1" line
  shift
  line="$(jq -cn "$@" "{t: \"header\"} + ($prog)" 2>/dev/null)" && trace_put "$line"
  return 0
}

# $1: the effect, $2: its reply.
trace_step() {
  trace_on || return 0
  local effect="$1" reply="$2" line
  shift 2
  line="$(jq -cn "$@" "{t: \"step\", effect: ($effect), reply: ($reply)}" 2>/dev/null)" && trace_put "$line"
  return 0
}

# A step inside the engine verb's watchdog: written before the watchdog's own
# step, which carries its report.
trace_watch() {
  trace_on || return 0
  local effect="$1" reply="$2" line
  shift 2
  line="$(jq -cn "$@" "{t: \"watch\", effect: ($effect), reply: ($reply)}" 2>/dev/null)" && trace_put "$line"
  return 0
}

# The facts every header carries (agent/updates policy::Site). $1: the
# override as site_engine_override printed it.
trace_site() {
  jq -cn --arg o "$1" --arg flake "${FLAKE-}" --arg host "${HOSTNAME-}" \
    --arg lock "${LOCKFILE-}" --arg ws "${WORKSPACES_DIR-}" \
    '{engineOverride: ($o != ""), flake: $flake, hostname: $host, lockfile: $lock, workspaces: $ws}'
}

# An ok or an err reply from an exit code. $1: the code, $2: the error text.
trace_rc() {
  trace_on || return 0
  if [ "$1" -eq 0 ]; then
    printf '%s' '{reply: "ok"}'
  else
    printf '%s' "{reply: \"err\", value: $(jq -cn --arg e "$2" '$e')}"
  fi
}
