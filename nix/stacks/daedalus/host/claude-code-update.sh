# Move the Claude Code pin — the engine's own `nix/platform/claude-code/
# manifest.zst.json` — the first half of the `claude-code-update` verb.
#
# The CLI on this box is a nix package, and platform/claude-code/ seals it
# with DISABLE_UPDATES precisely so that nothing else can move it. That makes
# this the only path, and it is two acts in two repositories:
#
#   1. put a newer release manifest in the ENGINE, commit it, push it;
#   2. move the configuration's `daedalus` lock onto that commit and rebuild.
#
# Only (1) is this script's. (2) is host/engine-update.sh — already written,
# already proven, already holding the rebuild lock and the revert — and the
# verb runs both in one unit, `daedalus-engine-update@<run>`: this first, as
# that script's child, then the rebuild when this pinned something. Two small
# scripts composed beat one that re-implements a switch-and-verify it would
# drift from.
#
# ── what "latest" means, and why the signature is checked ─────────────────
#
# Upstream publishes `claude-code-releases/latest` (a version string) and,
# per version, `manifest.json` with the per-platform checksums plus a
# detached `manifest.json.sig`. The manifest is what nixpkgs' own package
# takes as its `manifest` argument, so pointing the packaged expression at a
# newer copy is the supported override — platform/claude-code/claude-code.nix
# has the full argument.
#
# The signature check is not optional here, and the reason is this script's
# existence: until now that file was fetched by a person, who could see what
# they were committing. A machine fetching it on a button press has no such
# moment, and the file it writes decides which binary every `claude` on this
# box will be. `gpg --verify` against Anthropic's published release key, in a
# throwaway keyring, and the fingerprint is compared literally — importing a
# key proves nothing about whose it is.
#
# ── what makes this refuse ────────────────────────────────────────────────
#
# An engine override, for engine-update.sh's reason: the running system is
# then built from a local tree and moving pins under it commits a rev nothing
# runs. A clone that is diverged from origin, or whose manifest is dirty —
# this pushes, and neither case is ours to resolve. A manifest that is not
# newer than the one committed, which is a no-op and says so.
#
# Run by host/engine-update.sh for the `claude-code-update` verb
# (engine-update.nix), one run at a time; its status and log are root's, in
# $VERBS_DIR, which the container reads and cannot write.
#
# Runs as root because it writes into the engine clone; every git call drops
# to the operator with setpriv, since that tree is theirs and one root-owned
# object under .git is the "unable to open loose object" push failure. The
# fetch and the verify are root's own work in a temp directory — they touch
# nothing anyone owns.

set -euo pipefail

STATUS="$VERBS_DIR/claude-code-update-status.json"
LOGFILE="$VERBS_DIR/claude-code-update-last.log"

# The flake input that carries the manifest, and the manifest's path inside
# it. Both are the engine's own layout; a configuration that renames the
# input fails validating with the name rather than writing the wrong tree.
INPUT=daedalus
MANIFEST_REL=nix/platform/claude-code/manifest.zst.json

# The manifest upstream publishes for the ZSTD artifact, which is the one
# nixpkgs' expression vendors and unpacks. There is a second, `manifest.json`,
# naming the plain binary; pinning that one does not fail, it makes the
# engine's override unreachable and the whole run a no-op that reports
# success. platform/claude-code/claude-code.nix carries the incident.
MANIFEST_FILE=manifest.zst.json

RELEASES=https://downloads.claude.ai/claude-code-releases
RELEASE_KEY=https://downloads.claude.ai/keys/claude-code.asc
# Anthropic's release signing key, as their documentation publishes it.
# Compared literally against what gpg reports for the imported key: an
# import is not a trust decision, and a key fetched over the same connection
# as the file it signs proves nothing on its own.
RELEASE_FPR=31DDDE24DDFAB679F42D7BD2BAA929FF1A7ECACE

FROM_VERSION=""
TO_VERSION=""
COMMIT_SHA=""

write_status() {
  write_json_atomic "$STATUS" <<EOF
{"id":"$REQ_ID","state":"$1","phase":"$2","error":$(jq -Rn --arg e "${3-}" '$e'),"from":"$FROM_VERSION","to":"$TO_VERSION","startedAt":"$STARTED_AT","finishedAt":"$(date -Is)","commit":"$COMMIT_SHA"}
EOF
}

fail() {
  write_status failed "$1" "$2"
  echo "claude-code update failed at $1: $2" >&2
  exit 1
}

errtail() {
  log_errtail "$LOGFILE"
}

# The run (host/lib.sh run_id, run_payload).
REQ_ID="$(run_id)" || exit 1
REQ_JSON="$(run_payload)"
STARTED_AT="$(date -Is)"

ACTOR="$(jq -r '.actor // "daedalus"' <<<"$REQ_JSON")"

# The lock's node for $INPUT, as JSON, read as the operator.
lock_node() {
  { read_as_operator "$FLAKE/flake.lock" 2>/dev/null || true; } |
    jq -c --arg i "$INPUT" '.nodes[.nodes.root.inputs[$i] // ""] // empty' 2>/dev/null || true
}

# --- validate -------------------------------------------------------------
write_status "running" "validating" ""

override="$(site_engine_override)"
[ -z "$override" ] ||
  fail validating "clear the engine override first: the running system is built from the engine clone, not from the pinned engine (site.json developer.engineOverride, Settings › Developer)"

# What the updaters read at once (agent/updates claude::Facts), before the
# checks below take them one at a time. The header is engine-update.sh's.
if trace_on; then
  t_node="$(lock_node)" t_clone="" t_git=false t_manifest=null t_branch="" t_clean=false
  t_url="$(jq -r '.original.url // ""' <<<"${t_node:-null}" 2>/dev/null || true)"
  case "$t_url" in file://*) t_clone="${t_url#file://}" ;; esac
  if [ -n "$t_clone" ] && [ -d "$t_clone/.git" ]; then
    t_git=true
    t_branch="$(git_op "$t_clone" rev-parse --abbrev-ref HEAD 2>/dev/null || true)"
    git_op "$t_clone" diff --quiet HEAD -- "$MANIFEST_REL" && t_clean=true
  fi
  if [ -n "$t_clone" ] && [ -f "$t_clone/$MANIFEST_REL" ]; then
    t_manifest="$({ read_as_operator "$t_clone/$MANIFEST_REL" 2>/dev/null || true; } |
      jq -c '{version: (.version // ""), binary: ((.platforms // {}) | to_entries[0].value.binary // "")}' 2>/dev/null || true)"
    [ -n "$t_manifest" ] || t_manifest='{"version":"","binary":""}'
  fi
  trace_step '{effect: "inspect-claude"}' \
    '{reply: "claude", value: {node: (if $n == "" then null else ($n | fromjson | {kind: (.original.type // ""), url: (.original.url // ""), reference: (.original.ref // null)}) end), clone_is_git: $g, manifest: $m, branch: $b, manifest_clean: $c}}' \
    --arg n "$t_node" --argjson g "$t_git" --argjson m "$t_manifest" --arg b "$t_branch" --argjson c "$t_clean"
fi

node="$(lock_node)"
[ -n "$node" ] || fail validating "flake.lock in $FLAKE has no '$INPUT' input"

# Only a local clone can be written to. A `github:` engine is somebody
# else's tree; the manifest would have to be changed there and pushed from
# wherever that checkout lives.
kind="$(jq -r '.original.type // ""' <<<"$node")"
url="$(jq -r '.original.url // ""' <<<"$node")"
REF="$(jq -r '.original.ref // "main"' <<<"$node")"
[ "$kind" = git ] ||
  fail validating "the '$INPUT' input is of type '$kind'; this agent writes to a local clone (git+file) and cannot edit a remote engine"
case "$url" in
file://*) CLONE="${url#file://}" ;;
*) fail validating "the '$INPUT' input is not a local clone ($url)" ;;
esac
[ -d "$CLONE/.git" ] || fail validating "$CLONE (the '$INPUT' input's clone) is not a git checkout"

MANIFEST="$CLONE/$MANIFEST_REL"
[ -f "$MANIFEST" ] ||
  fail validating "$CLONE has no $MANIFEST_REL — this engine does not pin Claude Code"

# The committed manifest's bytes, read as the operator and never through a
# link: the clone is theirs (host/lib.sh has the rule).
manifest_json() {
  read_as_operator "$MANIFEST" 2>/dev/null || true
}

FROM_VERSION="$(manifest_json | jq -r '.version // ""' 2>/dev/null || true)"
[ -n "$FROM_VERSION" ] || fail validating "$MANIFEST_REL has no version"

current="$(git_op "$CLONE" rev-parse --abbrev-ref HEAD 2>/dev/null || true)"
[ "$current" = "$REF" ] ||
  fail validating "the clone $CLONE is on '${current:-?}', not '$REF' — check it out first"

# The one file this writes must be clean — in the work tree AND the index —
# or the commit below would carry somebody's work-in-progress, and undoing it
# would throw that work away. The rest of the tree may be dirty; that is the
# operator's business, and nothing below touches any other path.
if ! git_op "$CLONE" diff --quiet HEAD -- "$MANIFEST_REL"; then
  fail validating "$MANIFEST_REL has uncommitted changes in $CLONE — commit or restore it first"
fi

log_reset "$LOGFILE"

# --- resolve --------------------------------------------------------------
# The release, its manifest and the detached signature, into a temp dir root
# owns. Nothing is written into the clone until the signature has been
# checked.
write_status "running" "resolving" ""

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

fetch() {
  curl -fsSL --max-time 60 --retry 2 --retry-delay 2 -o "$2" "$1"
}

rc=0
TO_VERSION="$(curl -fsSL --max-time 30 --retry 2 "$RELEASES/latest" 2>/dev/null | tr -d '[:space:]')" || rc=$?
if [ "$rc" -eq 0 ]; then reply='{reply: "text", value: $v}'; else reply='{reply: "err", value: "curl failed"}'; fi
trace_step '{effect: "latest-release"}' "$reply" --arg v "$TO_VERSION"
[ "$rc" -eq 0 ] ||
  fail resolving "could not ask $RELEASES/latest what the current release is"
[[ "$TO_VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] ||
  fail resolving "$RELEASES/latest answered '${TO_VERSION:-<empty>}', which is not a version"

if [ "$TO_VERSION" = "$FROM_VERSION" ]; then
  write_status "done" "no-change" ""
  echo "claude-code update: already pinned to $TO_VERSION"
  exit 0
fi

rc=0
fetch "$RELEASES/$TO_VERSION/$MANIFEST_FILE" "$WORK/manifest.json" || rc=$?
if trace_on; then
  if [ "$rc" -eq 0 ]; then
    reply="{reply: \"release\", value: $(jq -c '{version: (.version // ""), binary: ((.platforms // {}) | to_entries[0].value.binary // "")}' \
      <"$WORK/manifest.json" 2>/dev/null || echo '{version: "", binary: ""}')}"
  else
    reply='{reply: "err", value: "fetch failed"}'
  fi
  trace_step '{effect: "fetch-manifest", version: $v}' "$reply" --arg v "$TO_VERSION"
fi
[ "$rc" -eq 0 ] ||
  fail resolving "could not fetch $MANIFEST_FILE for $TO_VERSION"
rc=0
fetch "$RELEASES/$TO_VERSION/$MANIFEST_FILE.sig" "$WORK/manifest.json.sig" || rc=$?
trace_step '{effect: "fetch-signature", version: $v}' "$(trace_rc "$rc" "fetch failed")" --arg v "$TO_VERSION"
[ "$rc" -eq 0 ] ||
  fail resolving "could not fetch the signature for $TO_VERSION (signatures exist from 2.1.89 onward)"
rc=0
fetch "$RELEASE_KEY" "$WORK/key.asc" || rc=$?
trace_step '{effect: "fetch-key"}' "$(trace_rc "$rc" "fetch failed")"
[ "$rc" -eq 0 ] ||
  fail resolving "could not fetch the release signing key from $RELEASE_KEY"

# The artifact shape must match the one already pinned, or the engine's
# override goes dormant and this whole run is a no-op that reported success —
# the failure platform/claude-code/claude-code.nix documents. Compared
# against the committed manifest rather than against a literal, so the day
# upstream renames its artifacts this refuses loudly instead of pinning
# something the build will ignore.
want="$(manifest_json | jq -r '.platforms | to_entries[0].value.binary // ""' 2>/dev/null || true)"
got="$(jq -r '.platforms | to_entries[0].value.binary // ""' <"$WORK/manifest.json" 2>/dev/null || true)"
if [ -n "$want" ] && [ -n "$got" ] && [ "${want##*.}" != "${got##*.}" ]; then
  fail resolving "the pinned manifest names '$want' and $TO_VERSION's names '$got' — pinning it would make the engine's override unreachable and change nothing. platform/claude-code/claude-code.nix has the argument."
fi

# The manifest must actually be about the release it was fetched for.
# Upstream has never served a mismatch; this is here so that a redirect or a
# cache that does would not be committed as the version it is not.
said="$(jq -r '.version // ""' <"$WORK/manifest.json" 2>/dev/null || true)"
[ "$said" = "$TO_VERSION" ] ||
  fail resolving "the manifest at $TO_VERSION says it is version '${said:-<none>}'"

# --- verify ---------------------------------------------------------------
# A throwaway keyring: this proves a signature, it does not add anyone to a
# trust store the box keeps.
write_status "running" "verifying" ""

export GNUPGHOME="$WORK/gnupg"
mkdir -p "$GNUPGHOME"
chmod 700 "$GNUPGHOME"

if ! log_run "$LOGFILE" gpg --batch --import "$WORK/key.asc"; then
  import_error="$(errtail)"
  trace_step '{effect: "import-key"}' '{reply: "err", value: $e}' --arg e "$import_error"
  fail verifying "could not import the release signing key — $import_error"
fi
trace_step '{effect: "import-key"}' '{reply: "ok"}'

# `--with-colons` so the fingerprint is a field rather than something to
# parse out of prose. Every fpr the key carries is considered, because a key
# with a subkey prints more than one and only one of them is the primary.
if trace_on; then
  trace_step '{effect: "key-fingerprints"}' '{reply: "list", value: $l}' --argjson l "$(
    { gpg --batch --with-colons --fingerprint 2>/dev/null || true; } |
      jq -Rsc '[split("\n")[] | split(":") | select(.[0] == "fpr") | .[9]]'
  )"
fi
if ! gpg --batch --with-colons --fingerprint 2>/dev/null | grep -q "^fpr:::::::::$RELEASE_FPR:"; then
  fail verifying "the key served by $RELEASE_KEY is not $RELEASE_FPR — refusing to trust this manifest"
fi

if ! log_run "$LOGFILE" gpg --batch --verify "$WORK/manifest.json.sig" "$WORK/manifest.json"; then
  verify_error="$(errtail)"
  trace_step '{effect: "verify-signature"}' '{reply: "err", value: $e}' --arg e "$verify_error"
  fail verifying "the manifest for $TO_VERSION is not signed by $RELEASE_FPR — $verify_error"
fi
trace_step '{effect: "verify-signature"}' '{reply: "ok"}'

# --- commit ---------------------------------------------------------------
# Everything from here touches the clone, and the clone is also a workspace:
# the 30-minute sync and the clone verb run git in it under the workspace
# lock (host/lib.sh lock_workspaces_root), so this takes it too. Held until
# the push is done; released when fd 8 closes at exit.
write_status running committing ""
rc=0
lock_workspaces_root || rc=$?
trace_step '{effect: "acquire-workspace-lock"}' "$(trace_rc "$rc" "timed out")"
[ "$rc" -eq 0 ] ||
  fail committing "the workspace lock under $WORKSPACES_DIR was held for 10 minutes (a workspace sync or clone) — nothing was changed"

# A step in the clone, as the updaters name it: $1 the effect, $2 its reply.
trace_clone() {
  trace_step "{effect: \"$1\", clone: \$c, branch: \$b}" "$2" --arg c "$CLONE" --arg b "$REF" "${@:3}"
}

# Pull origin in BEFORE writing, so the commit is a fast-forward of origin
# and the merge never meets a file this run changed. Refuses a diverged clone
# rather than deciding what to do with unpushed work — push it, then press
# this again.
if ! log_run "$LOGFILE" git_op "$CLONE" fetch --quiet --prune origin "$REF"; then
  fetch_error="$(errtail)"
  trace_clone fetch-clone '{reply: "err", value: $e}' --arg e "$fetch_error"
  fail committing "could not fetch origin/$REF in $CLONE — $fetch_error"
fi
trace_clone fetch-clone '{reply: "ok"}'
ahead="$(git_op "$CLONE" rev-list --count "origin/$REF..$REF" 2>/dev/null || echo "?")"
trace_clone ahead '{reply: "text", value: $n}' --arg n "$ahead"
[ "$ahead" = 0 ] ||
  fail committing "$CLONE has $ahead commit(s) on '$REF' that are not on origin — push them first"
if ! log_run "$LOGFILE" git_op "$CLONE" merge --ff-only --quiet "origin/$REF"; then
  ff_error="$(errtail)"
  trace_clone fast-forward '{reply: "err", value: $e}' --arg e "$ff_error"
  fail committing "could not fast-forward $CLONE to origin/$REF — $ff_error"
fi
trace_clone fast-forward '{reply: "ok"}'
# Origin may have moved the pin itself since this run read it; writing over
# that would pin against a manifest nobody compared.
now="$(manifest_json | jq -r '.version // ""' 2>/dev/null || true)"
trace_step '{effect: "read-manifest-version"}' '{reply: "text", value: $v}' --arg v "$now"
[ "$now" = "$FROM_VERSION" ] ||
  fail committing "origin moved $MANIFEST_REL to '${now:-?}' while this ran — press Update again"

# Put the manifest back as HEAD has it — index and work tree, that one path
# and nothing else. Validating proved it matched HEAD when this started.
restore_manifest() {
  local rc=0
  git_op "$CLONE" checkout --quiet HEAD -- "$MANIFEST_REL" || rc=$?
  trace_step '{effect: "restore-manifest"}' "$(trace_rc "$rc" "checkout failed")"
  [ "$rc" -eq 0 ] ||
    log_line "$LOGFILE" "could not restore $MANIFEST_REL in $CLONE — restore it by hand"
}

# Written as the operator, so the file keeps the ownership the rest of the
# tree has and the commit below can be made by the same user.
if ! as_operator_fn op_publish "$MANIFEST" 0644 json <"$WORK/manifest.json"; then
  trace_step '{effect: "write-manifest"}' '{reply: "err", value: "publish failed"}'
  restore_manifest
  fail committing "could not write $MANIFEST_REL in $CLONE"
fi
trace_step '{effect: "write-manifest"}' '{reply: "ok"}'

COMMIT_MESSAGE="claude-code: pin $FROM_VERSION → $TO_VERSION

The release manifest for $TO_VERSION, signature-verified against
$RELEASE_FPR before it was written.

Pinned from daedalus by $ACTOR."
trace_commit() {
  trace_step '{effect: "commit", repo: "engine", paths: [$p], message: ($m | split("\n\n"))}' "$1" \
    --arg p "$MANIFEST_REL" --arg m "$COMMIT_MESSAGE" "${@:2}"
}

# Scoped to the one path: the index is shared with whoever works in this
# clone, and a commit with a pathspec leaves everything else they staged
# where it was.
if ! log_run "$LOGFILE" git_op "$CLONE" -c "user.email=$(commit_email)" -c "user.name=$(commit_name "$HOSTNAME")" \
  commit --quiet -m "$COMMIT_MESSAGE" -- "$MANIFEST_REL"; then
  commit_error="$(errtail)"
  trace_commit '{reply: "err", value: $e}' --arg e "$commit_error"
  restore_manifest
  fail committing "could not commit $MANIFEST_REL in $CLONE — $commit_error"
fi
COMMIT_FULL="$(git_op "$CLONE" rev-parse HEAD 2>/dev/null || true)"
COMMIT_SHA="${COMMIT_FULL:0:7}"
trace_commit '{reply: "sha", value: $s}' --arg s "$COMMIT_FULL"

# Pushed before the rebuild, not after: the engine update fast-forwards this
# same clone from origin, so a commit that only exists locally would be
# fast-forwarded away before nix ever resolved it.
#
# A refused push undoes THIS commit and nothing else: HEAD steps back one
# (`--soft`, so no file and no other staged change moves) and the manifest is
# put back. Never a `reset --hard` — the clone is the operator's working tree
# and may hold uncommitted work, which a hard reset would destroy.
if ! log_run "$LOGFILE" git_op "$CLONE" push origin "$REF"; then
  push_error="$(errtail)"
  trace_step '{effect: "push", repo: "engine", branch: $b}' '{reply: "err", value: $e}' --arg b "$REF" --arg e "$push_error"
  if [ "$(git_op "$CLONE" rev-parse HEAD 2>/dev/null || true)" = "$COMMIT_FULL" ]; then
    trace_step '{effect: "head-is", commit: $c}' '{reply: "flag", value: true}' --arg c "$COMMIT_FULL"
    if git_op "$CLONE" reset --quiet --soft HEAD~1; then
      trace_step '{effect: "undo-commit", commit: $c}' '{reply: "ok"}' --arg c "$COMMIT_FULL"
      restore_manifest
      COMMIT_SHA=""
      fail committing "could not push $REF to origin — $push_error. The pin commit was undone; nothing is pinned and nothing else in $CLONE was touched."
    fi
    trace_step '{effect: "undo-commit", commit: $c}' '{reply: "err", value: "reset failed"}' --arg c "$COMMIT_FULL"
  else
    trace_step '{effect: "head-is", commit: $c}' '{reply: "flag", value: false}' --arg c "$COMMIT_FULL"
  fi
  fail committing "could not push $REF to origin — $push_error. The pin commit $COMMIT_SHA is still in $CLONE (HEAD moved under this run, so it was left alone) — push or drop it by hand."
fi
trace_step '{effect: "push", repo: "engine", branch: $b}' '{reply: "ok"}' --arg b "$REF"

write_status "done" "complete" ""
verb_done "pinned $FROM_VERSION → $TO_VERSION ($COMMIT_SHA); the engine update follows"
