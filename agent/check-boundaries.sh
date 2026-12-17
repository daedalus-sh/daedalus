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
deny='^(tokio|hyper) |^daedalus-(controller-core|queries|edge|edge-protocol|store|root) '
check_tree -p daedalus-agent --no-default-features
