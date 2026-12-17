#!/usr/bin/env bash
# Writes parity.json: today's answers to the decisions the updates crate
# re-implements, from today's code. The ceremony gate and the queue edits
# come from the real TypeScript (lib/image-ceremony.ts, lib/update-queue.ts),
# run by tsx in a throwaway node:24 with no network; the image-lock edit comes
# from image-lock.sh's own two jq programs, cut out of the script (not copied),
# run by the jq on PATH. The Rust test (src/parity.rs) reads it. Run from
# anywhere after `app/node_modules` is installed (NODE_MODULES names another
# install); commit the result with any change to either side.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../.." && pwd)"
nm="${NODE_MODULES:-$repo/app/node_modules}"
lock_sh="$repo/nix/stacks/daedalus/host/image-lock.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# ── TypeScript ────────────────────────────────────────────────────────────
podman run --rm --network none --log-driver=none -i -v "$repo:/w:ro" -v "$nm:/w/app/node_modules:ro" \
  -w /w/app docker.io/library/node:24 \
  bash -ec 'cat >/tmp/p.mts; node_modules/.bin/tsx /tmp/p.mts' >"$work/ts.json" <<'TS'
import { ceremonyArmed, ceremonyFor, ceremonyRefusal } from '/w/app/src/lib/image-ceremony.ts'
import { coveredBy, withItem, withoutItem, type QueueItem } from '/w/app/src/lib/update-queue.ts'

const typed = [null, '', 'pg', ' pg ', 'PG', '\u00a0pg\u2028', '\tpg\n', 'pg.', '\u200bpg']
const armed = []
for (const ceremony of [null, 'restarts every database tenant'])
  for (const t of typed)
    armed.push({ container: 'pg', ceremony, typed: t, armed: ceremonyArmed('pg', ceremony, t),
      refusal: ceremony === null ? null : ceremonyRefusal('pg', ceremony) })

const tags = ['16', '17', 'v3.1.0', 'v3.2.0', 'v4.0.0', 'latest', '24-slim', '25-slim', '01', '1', 'vv1', 'v', '2024.1']
const forCases = []
for (const pin of [
  { tag: '16', ceremony: null, majorCeremony: 'rewrites the data directory' },
  { tag: 'v3.1.0', ceremony: null, majorCeremony: 'migrates the schema' },
  { tag: 'latest', ceremony: null, majorCeremony: 'migrates the schema' },
  { tag: '1', ceremony: null, majorCeremony: 'x' },
  { tag: '16', ceremony: 'restarts every tenant', majorCeremony: 'y' },
  { tag: '16', ceremony: null },
])
  for (const toTag of [null, undefined, ...tags])
    forCases.push({ pin: { ...pin, majorCeremony: pin.majorCeremony ?? null }, toTag: toTag ?? null,
      out: ceremonyFor(pin, toTag) })

const item = (container: string, lockstep: string[] = [], toTag: string | null = null): QueueItem =>
  ({ container, toTag, tag: '1', lockstep, ceremony: null, typed: '' })
const q0 = [item('immich', ['immich-ml']), item('pg'), item('jellyfin', [], '10.11')]
const queue = [
  { queue: q0, op: 'with', item: item('pg', [], '17'), out: withItem(q0, item('pg', [], '17')) },
  { queue: q0, op: 'with', item: item('grafana'), out: withItem(q0, item('grafana')) },
  { queue: [], op: 'with', item: item('pg'), out: withItem([], item('pg')) },
  { queue: q0, op: 'without', container: 'pg', out: withoutItem(q0, 'pg') },
  { queue: q0, op: 'without', container: 'nope', out: withoutItem(q0, 'nope') },
  ...['immich-ml', 'immich', 'pg', 'nope'].map((c) => ({ queue: q0, op: 'covered', container: c, out: coveredBy(q0, c) })),
]
process.stdout.write(JSON.stringify({ armed, ceremonyFor: forCases, queue }) + '\n')
TS

# ── image-lock.sh's jq, cut out verbatim ──────────────────────────────────
cut_jq() { # $1: the text before the opening quote, $2: the text after the closing one
  perl -0ne 'BEGIN { ($a, $b) = (shift, shift) } print $1 if /\Q$a\E\x27(.*?)\x27\Q$b\E/s or die "not found: $a\n"' "$1" "$2" "$lock_sh"
}
cut_jq 'jq -c --slurpfile pins "$PINS" --arg path "$lock_rel" ' ' <<<"$MOVES")' >"$work/locked.jq"
cut_jq 'jq -eS --argjson moves "$locked" ' ' <<<"$before")' >"$work/after.jq"
# The header line the script splices in, checked to still be the one it writes.
grep -qF "after='{\"managedBy\":\"daedalus\",\"version\":1,'\$'\\n'\"\${after#*\$'\\n'}\"" "$lock_sh"

d() { printf 'sha256:%064d' "$1"; }
pin() { jq -n --arg repo "$1" --arg path "$2" --arg id "$3" '{repo:"r",tag:"1",updatable:true,pinnedIn:({repo:$repo,path:$path} + (if $id == "" then {} else {pinId:$id} end))}'; }
jq -n --argjson a "$(pin config site/images.lock.json '')" --argjson b "$(pin config site/images.lock.json shared)" \
  --argjson c "$(pin config site/images.lock.json shared)" --argjson e "$(pin engine nix/x.nix '')" \
  --argjson o "$(pin config other.json '')" \
  '{immich:$a, "litellm-a":$b, "litellm-b":$c, builder:$e, other:$o}' >"$work/pins.json"
mv() { # container from-tag from-digest to-tag to-digest changed [repository]
  jq -nc --arg c "$1" --arg ft "$2" --arg fd "$3" --arg tt "$4" --arg td "$5" --argjson ch "$6" --arg r "${7:-ghcr.io/x/$1}" \
    '{container:$c, repo:$r, fromTag:$ft, fromDigest:$fd, toTag:$tt, toDigest:$td, changed:$ch}'
}
lock() { # extra jq to apply to the base lock
  jq -c "$1" <<EOF
{"version":1,"managedBy":"daedalus","images":{"zeta":{"tag":"9","repository":"docker.io/z","digest":"$(d 9)","note":"ü \u2028 \"q\" \u001f / \t"},
 "immich":{"repository":"ghcr.io/x/immich","tag":"v1.0.0","digest":"$(d 1)"},
 "shared":{"repository":"ghcr.io/x/litellm","tag":"1.2","digest":"$(d 2)"}}}
EOF
}
cases=(
  "one move|.|[$(mv immich v1.0.0 "$(d 1)" v1.1.0 "$(d 11)" true)]"
  "a re-pull|.|[$(mv immich v1.0.0 "$(d 1)" v1.0.0 "$(d 12)" true)]"
  "nothing changed|.|[$(mv immich v1.0.0 "$(d 1)" v1.0.0 "$(d 1)" false)]"
  "two names, one pin|.|[$(mv litellm-a 1.2 "$(d 2)" 1.3 "$(d 3)" true ghcr.io/x/litellm),$(mv litellm-b 1.2 "$(d 2)" 1.3 "$(d 3)" true ghcr.io/x/litellm),$(mv immich v1.0.0 "$(d 1)" v1.1.0 "$(d 11)" true)]"
  "two names, two moves|.|[$(mv litellm-a 1.2 "$(d 2)" 1.3 "$(d 3)" true ghcr.io/x/litellm),$(mv litellm-b 1.2 "$(d 2)" 1.4 "$(d 4)" true ghcr.io/x/litellm)]"
  "two names, two repositories|.|[$(mv litellm-a 1.2 "$(d 2)" 1.3 "$(d 3)" true),$(mv litellm-b 1.2 "$(d 2)" 1.3 "$(d 3)" true)]"
  "an engine pin|.|[$(mv builder 1 "$(d 1)" 2 "$(d 2)" true)]"
  "another file|.|[$(mv other 1 "$(d 1)" 2 "$(d 2)" true)]"
  "no registry entry|.|[$(mv ghost 1 "$(d 1)" 2 "$(d 2)" true)]"
  "stale|.images.immich.digest = \"$(d 5)\"|[$(mv immich v1.0.0 "$(d 1)" v1.1.0 "$(d 11)" true)]"
  "bad tag|.|[$(mv immich v1.0.0 "$(d 1)" '-bad' "$(d 11)" true)]"
  "bad digest|.|[$(mv immich v1.0.0 "$(d 1)" v1.1.0 sha256:abc true)]"
  "upper-case digest|.|[$(mv immich v1.0.0 "$(d 1)" v1.1.0 "sha256:$(printf 'A%.0s' {1..64})" true)]"
  "an extra key|.extra = 1|[$(mv immich v1.0.0 "$(d 1)" v1.1.0 "$(d 11)" true)]"
  "version 2|.version = 2|[$(mv immich v1.0.0 "$(d 1)" v1.1.0 "$(d 11)" true)]"
  "version 1.0|.version = 1.0|[$(mv immich v1.0.0 "$(d 1)" v1.1.0 "$(d 11)" true)]"
)
err() { sed -n 's/^jq: error (at [^)]*): //p' "$1" | head -1; }
for c in "${cases[@]}"; do
  IFS='|' read -r name edit moves <<<"$c"
  before="$(lock "$edit" | jq .)"
  if locked="$(jq -c --slurpfile pins "$work/pins.json" --arg path site/images.lock.json -f "$work/locked.jq" <<<"$moves" 2>"$work/e1")"; then
    if [ "$locked" = '[]' ]; then
      after=null aerr=null
    elif a="$(jq -eS --argjson moves "$locked" -f "$work/after.jq" <<<"$before" 2>"$work/e2")"; then
      a='{"managedBy":"daedalus","version":1,'$'\n'"${a#*$'\n'}"
      after="$(jq -Rs . <<<"$a")" aerr=null
    else
      after=null aerr="$(err "$work/e2" | jq -Rs 'rtrimstr("\n")')"
    fi
    lerr=null
  else
    locked=null after=null aerr=null lerr="$(err "$work/e1" | jq -Rs 'rtrimstr("\n")')"
  fi
  jq -nc --arg name "$name" --arg before "$before" --argjson moves "$moves" --argjson locked "$locked" \
    --argjson lockedError "$lerr" --argjson after "$after" --argjson afterError "$aerr" \
    '{$name,$before,$moves,$locked,$lockedError,$after,$afterError}'
done | jq -s . >"$work/lock.json"

jq -S --slurpfile ts "$work/ts.json" --slurpfile pins "$work/pins.json" --slurpfile lock "$work/lock.json" -n \
  '$ts[0] + {pins: $pins[0], lock: $lock[0]}' >"$here/parity.json"
echo "wrote $here/parity.json"
