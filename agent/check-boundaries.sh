#!/bin/sh
# Check the resolved transitive graph, including build dependencies.
set -eu
check_tree() {
  tree=$(cargo tree --locked -e normal,build --prefix none --target all "$@")
  forbidden=$(printf '%s\n' "$tree" | grep -E "$deny" || :)
  if [ -n "$forbidden" ]; then
    printf 'Forbidden dependency of %s:\n%s\n' "$*" "$forbidden" >&2
    exit 1
  fi
}
deny='^daedalus-(agent|core|controller-core|store|root|deploy) '
check_tree -p daedalus-edge
deny='^(tokio|hyper) |^daedalus-(agent|core|edge|root) |^(gtk|wry|tao|libsystemd|systemd|tray-icon) '
check_tree -p daedalus-controller-core
check_tree -p daedalus-queries
check_tree -p daedalus-store
check_tree -p daedalus-updates
check_tree -p daedalus-deploy
deny='^(gtk|wry|tao|tauri) |^daedalus-(app|controller-core|queries|edge|edge-protocol|store|root) '
check_tree -p daedalus-agent
# The agent is blocking threads, so it asks for no async runtime itself. One
# comes with the direct line: iroh is async, and core/src/net/line.rs keeps
# it to itself and hands out blocking connections.
deny='^(iroh|noq|tokio|hyper)[a-z-]* '
check_tree -p daedalus-agent --depth 1
# The phone's library is built without the line.
check_tree -p daedalus-core
named=$(
  {
    grep -rlE '\biroh(_[a-z]+)?::' --include='*.rs' src app core controller-core
    grep -rlE '\btokio::' --include='*.rs' core/src
  } 2>/dev/null | sort -u | grep -vx 'core/src/net/line.rs' || :
)
if [ -n "$named" ]; then
  printf 'iroh or tokio is named outside core/src/net/line.rs:\n%s\n' "$named" >&2
  exit 1
fi
