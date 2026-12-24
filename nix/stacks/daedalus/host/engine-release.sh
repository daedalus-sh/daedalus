# The newest release of Daedalus itself, for a server that follows releases
# (fleet.daedalus.follow). Runs before the daily look at the registries and
# with "Check now" (daedalus-snapshots.nix): one file beside freshness.json,
# which the controller sets against the build that runs
# (agent src/service/web/deploy/builder/pending.rs).
#
# `daedalus-agent engine-release` asks, and holds the answer to its signature.
# A feed that does not answer is not a failed run, as a registry's silence is
# not: the last answer stays, the page shows how old it is, and after three
# days it counts as not known.

set -euo pipefail

if ! newest="$(daedalus-agent engine-release)"; then
  echo "the release feed did not answer; the last answer stays"
  exit 0
fi
jq -n --arg g "$(date -Is)" --argjson newest "$newest" '{
  daedalusExport: 1,
  domain: "engine-release",
  schemaVersion: 1,
  source: "host",
  revision: null,
  generatedAt: $g,
  data: { newest: $newest }
}' | write_json_atomic "$OUT_DIR/engine-release.json"
echo "newest release: $(jq -r '.tag // "the one that runs"' <<<"$newest")"
