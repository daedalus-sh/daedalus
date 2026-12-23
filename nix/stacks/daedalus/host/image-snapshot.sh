# Publish each running container's image LABELS for daedalus to read.
#
# The problem this solves: a container pinned by digest to a moving tag —
# `:latest`, `jvm-stable`, a bare major — carries no version in its pin, so the
# dashboard had nothing to report for Shelfmark, Recyclarr, Janitorr or
# SearXNG. Two of those were being read back out of a startup banner in Loki,
# which works only while the container has restarted inside Loki's retention;
# one was reported as genuinely unknowable, which was wrong.
#
# It is not unknowable: the image itself states it. `org.opencontainers.image.
# version` is a standard OCI annotation and most publishers set it, alongside
# `revision` (the source commit) and `source` (the repo). That is a fact about
# the artefact actually on disk, so it needs no network, no API on the service
# and no log retention.
#
# NOT a substitute for the flake tag, and the app treats it as the fallback —
# see `imageVersion`. Some images inherit the annotation from their BASE image
# and report something unrelated: cleanuparr's says `24.04`, which is Ubuntu's,
# while the tag correctly says 2.10.1. The pin is what we asked for and wins;
# this is what can be learned when the pin says nothing.
#
# No secrets here — labels are public metadata baked into a published image —
# so unlike env-snapshot this is world-readable and could live anywhere. It
# stays in /run for the same reason: it is derived state that should not
# survive a reboot or ride the ZFS snapshots.
#
# Runs as the operator (daedalus-snapshots.nix), whose rootless store the
# containers live in; podman_ below goes through as_operator (host/lib.sh),
# which runs the command as it is when the unit is not root.

set -euo pipefail

install -d -m 0755 -o "$OPERATOR_USER" -g "$OPERATOR_GROUP" "$OUT_DIR"

# Absolute paths, because the privilege-dropped child does NOT inherit
# writeShellApplication's PATH — the same trap deploy.sh and env-snapshot.sh
# both document. Getting it wrong fails silently.
podman_() {
  as_operator \
    "$ENV_BIN" HOME="$OPERATOR_HOME" XDG_RUNTIME_DIR="$OPERATOR_RUNTIME_DIR" \
    "$PODMAN" "$@"
}

# Two podman calls and one jq for the whole box. Asked per container, this
# script cost 9 CPU seconds a run, 96 runs a day (2026-12-21).
#
# Each image is inspected by the ID its container runs, not by name: a
# container keeps running its image after the tag has moved on and the weekly
# prune has taken the tag, and the ID lives as long as the container does (a
# vector store's sidecar failed every run for two days, 2026-09-07). An ID that
# is gone all the same makes `inspect` exit non-zero with the others still
# printed; that container is published with nothing known, so the app can tell
# "no labels" from "no such container".
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

podman_ ps -a --format json >"$work/all.json"
"$JQ" '[.[] | select(.State == "running")]' "$work/all.json" >"$work/ps.json"
mapfile -t ids < <("$JQ" -r '[.[].ImageID] | unique[]' "$work/ps.json")
printf '[]' >"$work/images.json"
if [ "${#ids[@]}" -gt 0 ]; then
  podman_ image inspect "${ids[@]}" >"$work/images.json" 2>/dev/null || true
fi

# `configVersion` is the version a stock RUNTIME image states about itself.
#
# Docker's official language images publish no OCI labels at all — python's are
# empty to the last field — and their tags name a LINE rather than a release:
# `3.13-alpine` is every 3.13.x that has ever been built. So for those the two
# sources this file already has both answer "3.13", and a changelog computed
# from that reports sixteen pending releases when the truth is one.
#
# What they do carry is `<LANG>_VERSION` in the image config — the convention
# across python, node, golang, ruby. Derived from the image's OWN name rather
# than by scanning for anything matching `*VERSION`, because python alone also
# exports PYTHON_PIP_VERSION and PYTHON_SETUPTOOLS_VERSION and picking one of
# those would be worse than having no answer. Absent for every image that does
# not follow the convention, which is the correct outcome — see the refinement
# rule in the app's images.ts for why it can only ever sharpen the pin, never
# contradict it.
tmp="$work/labels.json"
"$JQ" -n --slurpfile ps "$work/ps.json" --slurpfile images "$work/images.json" '
  (($images[0] // []) | INDEX(.Id)) as $image
  | [ $ps[0][] | . as $c | $image[.ImageID] as $i | ($i.Labels // {}) as $l
      | ($c.Image | sub("@sha256:.*"; "") | sub(":[^:/]*$"; "") | sub(".*/"; "")
         | ascii_upcase | gsub("-"; "_") + "_VERSION=") as $var
      | { key: $c.Names[0], value: {
            version: $l["org.opencontainers.image.version"],
            revision: $l["org.opencontainers.image.revision"],
            source: $l["org.opencontainers.image.source"],
            created: $l["org.opencontainers.image.created"],
            configVersion: (first($i.Config.Env[]? | select(startswith($var)) | ltrimstr($var)) // null
              | if . == "" then null else . end)
          } } ]
  | from_entries' >"$tmp"

# Validate before publishing. A half-written or malformed file would make every
# version on the dashboard read "unknown", which is exactly the failure this
# script exists to remove — better to keep the previous snapshot.
if ! "$JQ" -e . "$tmp" >/dev/null 2>&1; then
  echo "image snapshot was not valid JSON; keeping the previous one" >&2
  exit 1
fi

# Built in root's own /tmp, published into $OUT_DIR — an operator-owned
# directory, so the publish runs as the operator (host/lib.sh's rule: root
# never chmods, chowns or renames by name where someone else can plant a
# link). Still temp-beside-target and a rename: daedalus reads this on render
# and would otherwise be able to see a partial file.
write_json_atomic "$OUT_DIR/labels.json" <"$tmp"

# Every container there is, running or not: "Everything that runs" shows the
# ones no unit starts, which nothing else on the machine names.
"$JQ" '[.[] | {name: .Names[0], image: (.Image | sub("@sha256:.*"; "")), state: .State,
    startedAt: (.StartedAt | if . == null or . <= 0 then null else . end)}]' "$work/all.json" |
  write_json_atomic "$OUT_DIR/containers.json"

# Say what happened, every run, and not only on failure.
#
# A oneshot that succeeds silently has NO lines under its own unit: systemd's
# "Starting"/"Finished" messages are emitted by PID 1 and journald attributes
# them to init.scope, not here. So the unit was invisible in Loki — which made
# it the one thing on the dashboard that could stop working with no way to see
# that it had, while the pages it feeds quietly went back to reporting
# "unknown".
#
# The counts are the useful part, not the fact that it ran: `labelled` falling
# to zero means every publisher's annotation vanished at once, which is a bug
# here rather than upstream.
#
# Counted from the private copy just published, not read back out of $OUT_DIR
# as root.
total=$("$JQ" 'length' "$tmp")
labelled=$("$JQ" '[.[] | select(.version != null)] | length' "$tmp")
echo "published labels for $total containers, $labelled with a version"
