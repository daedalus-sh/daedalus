# t3code-projects: every workspace the control plane keeps is a project in
# T3 Code, so a repo cloned from Daedalus can be opened there at once.
#
# Reads the published workspace list (WORKSPACES_FILE, rewritten on every
# clone and sync) plus EXTRA_ROOTS (one directory per line: the config
# checkout), and adds each git checkout T3 does not know yet, titled by its
# directory name. It only ever ADDS, with one exception: HIDDEN_FILE (one
# root per line, the switches turned off on System › T3 Code). A hidden
# root is never added, and one T3 lists is removed, but only while it holds
# no thread: removal without --force refuses a project with threads,
# archived ones included, and this never passes --force. A project the
# operator made by hand is left alone unless they hid it.
#
# `t3 project add` is not idempotent (a known path is an error), hence the
# list first. It also must not run against a stopped server: the CLI would
# then open the database itself. So no answer from the server means no work.
: "${WORKSPACES_FILE:?}"

base="$(origin)"
for _ in $(seq 1 30); do
  [ -n "$base" ] && alive "$base" && break
  sleep 2
  base="$(origin)"
done
if [ -z "$base" ] || ! alive "$base"; then
  echo "T3 Code is not answering; nothing synced"
  exit 0
fi
ensure_reader "$base" || {
  echo "no reader session; nothing synced" >&2
  exit 1
}

known="$(api "$base" /api/projects | jq -r '.projects[].workspaceRoot')"
hidden=""
if [ -n "${HIDDEN_FILE:-}" ] && [ -r "$HIDDEN_FILE" ]; then
  hidden="$(cat "$HIDDEN_FILE")"
fi
is_hidden() { [ -n "$hidden" ] && grep -qxF -- "$1" <<<"$hidden"; }

# Hidden first, so a workspace that is both listed and hidden ends removed.
while IFS= read -r dir; do
  [ -n "$dir" ] || continue
  grep -qxF -- "$dir" <<<"$known" || continue
  if out="$(t3 project remove "$dir" 2>&1)"; then
    echo "removed $dir (hidden)"
  else
    # Most often ProjectNotEmpty: it holds threads, archived ones included.
    echo "kept $dir: hidden, but T3 would not remove it: $(head -n 1 <<<"$out")"
  fi
done <<<"$hidden"

{
  if [ -r "$WORKSPACES_FILE" ]; then
    jq -r '.data.root as $r | .data.workspaces[] | "\($r)/\(.name)"' "$WORKSPACES_FILE"
  fi
  printf '%s\n' "${EXTRA_ROOTS:-}"
} | while IFS= read -r dir; do
  [ -n "$dir" ] || continue
  [ -e "$dir/.git" ] || continue
  is_hidden "$dir" && continue
  if grep -qxF -- "$dir" <<<"$known"; then
    continue
  fi
  if t3 project add "$dir" --title "$(basename "$dir")" >/dev/null 2>&1; then
    echo "added $dir"
  else
    echo "could not add $dir" >&2
  fi
done
