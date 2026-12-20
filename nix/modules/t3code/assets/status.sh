# t3code-status: what the control plane shows about T3 Code, as one file.
#
# Writes STATUS_FILE (atomic rename) from four reads: the server's public
# environment descriptor, its project and thread lists (reader session,
# lib.sh), and the CLI's lists of paired devices and unspent pairing links,
# which carry no token. The page reads the file through a read-only mount,
# so no T3 credential ever sits in the control plane's container.
#
# Never fails on a server that is down: that is a state to report
# (`reachable: false`), and the unit's own failure would only add mail.
: "${STATUS_FILE:?}" "${T3CODE_INSTALLED:?}"

now="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
base="$(origin)"

publish() {
  local tmp="$STATUS_FILE.new"
  cat >"$tmp"
  chmod 0644 "$tmp"
  mv "$tmp" "$STATUS_FILE"
}

descriptor=""
if [ -n "$base" ]; then
  descriptor="$(curl -fsS -m 5 "$base/.well-known/t3/environment" 2>/dev/null || true)"
fi
if ! jq -e '.serverVersion' >/dev/null 2>&1 <<<"$descriptor"; then
  jq -n --arg now "$now" --arg installed "$T3CODE_INSTALLED" \
    '{schemaVersion: 1, generatedAt: $now, reachable: false, installedVersion: $installed}' | publish
  exit 0
fi

projects='{"projects":[]}'
shell='{"threads":[],"archivedThreads":[]}'
reader=false
if ensure_reader "$base"; then
  if p="$(api "$base" /api/projects)" && s="$(api "$base" /api/orchestration/shell)"; then
    projects="$p"
    shell="$s"
    reader=true
  fi
fi
# The CLI prints its errors on stdout (a CLI newer than the running server
# refuses to open its database, for one), so only a JSON array is kept.
json_list() {
  local out
  out="$("$@" 2>/dev/null)" || out=""
  if jq -e 'type == "array"' >/dev/null 2>&1 <<<"$out"; then
    printf '%s' "$out"
  else
    printf '[]'
  fi
}
devices="$(json_list t3 auth session list --json)"
pairings="$(json_list t3 auth pairing list --json)"
started="$(jq -r '.startedAt // empty' "$runtime" 2>/dev/null || true)"
# The next release, when the candidate unit has resolved one (candidate.sh).
update=null
if [ -r "${CANDIDATE_FILE:-}" ] && c="$(jq -c . "$CANDIDATE_FILE" 2>/dev/null)"; then
  update="$c"
fi

# The lists go to jq as files: the thread list alone outgrows the kernel's
# 128 KiB cap on one argument (--argjson failed with "Argument list too
# long" on 2026-12-07).
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
printf '%s' "$descriptor" >"$work/env"
printf '%s' "$projects" >"$work/projects"
printf '%s' "$shell" >"$work/shell"
printf '%s' "$update" >"$work/update"
printf '%s' "$devices" >"$work/devices"
printf '%s' "$pairings" >"$work/pairings"

jq -n \
  --arg now "$now" --arg installed "$T3CODE_INSTALLED" --arg started "$started" \
  --argjson reader "$reader" \
  --slurpfile env "$work/env" --slurpfile projects "$work/projects" \
  --slurpfile shell "$work/shell" --slurpfile update "$work/update" \
  --slurpfile devices "$work/devices" --slurpfile pairings "$work/pairings" '
  $env[0] as $env | $projects[0] as $projects | $shell[0] as $shell
  | $update[0] as $update | $devices[0] as $devices | $pairings[0] as $pairings
  | ($projects.projects | map(select(.deletedAt == null and .archivedAt == null))) as $ps
  | ($ps | map({key: .id, value: .title}) | from_entries) as $titles
  | ($shell.threads // []) as $ts
  | def waiting: .pendingRuntimeRequest != null and (.pendingRuntimeRequest.blocking != false);
    def running: .activeRunId != null and (waiting | not);
    def row: {
      title, project: ($titles[.projectId] // null), status,
      state: (if waiting then "waiting" elif running then "running" else "idle" end),
      mode: .runtimeMode, model: (.modelSelection.model? // null),
      updatedAt, startedAt: (.activityRunStartedAt // .latestRunStartedAt // null),
      error: (.lastError // null)
    };
  {
    schemaVersion: 1,
    generatedAt: $now,
    reachable: true,
    reader: $reader,
    installedVersion: $installed,
    server: {
      version: $env.serverVersion,
      environmentId: $env.environmentId,
      label: $env.label,
      startedAt: (if $started == "" then null else $started end)
    },
    counts: {
      projects: ($ps | length),
      threads: ($ts | length),
      archived: (($shell.archivedThreads // []) | length),
      running: ($ts | map(select(running)) | length),
      waiting: ($ts | map(select(waiting)) | length),
      failed: ($ts | map(select(.status == "failed" or .status == "error")) | length)
    },
    projects: ($ps | map(. as $p | {
      title, workspaceRoot,
      repository: (.repositoryIdentity.displayName? // .repositoryIdentity.canonicalKey? // null),
      threads: ($ts | map(select(.projectId == $p.id)) | length)
    }) | sort_by(.title)),
    active: ($ts | map(select(waiting or running) | row)),
    recent: ($ts | sort_by(.updatedAt) | reverse | .[0:12] | map(row)),
    devices: ($devices | map({
      label: (.client.label // null), deviceType: (.client.deviceType // null),
      os: (.client.os // null), browser: (.client.browser // null),
      method, subject, connected, issuedAt, lastConnectedAt, expiresAt,
      fullAccess: ((.scopes // []) | index("terminal:operate") != null)
    })),
    pendingPairings: ($pairings | length),
    update: $update
  }' | publish
