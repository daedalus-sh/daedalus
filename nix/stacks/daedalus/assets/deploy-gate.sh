# shellcheck shell=bash
# Converges the deploy ownership gate (deploy-gate.sql) on the control
# plane's database and checks that its owner row names the configured Rust
# writer, the only deploy writer since Daedalus 1.0 wave 6.8.6. A site that
# never ran the transfer gets its owner row here, at the configured writer.
# Parameters: DB, SQL, WRITER (the writer's generation) and STALE (files
# the retired capture and handoff left, deleted if present).

umask 077
psql_db() { podman exec -i pg psql -X -q -U postgres -d "$DB" -tA -v ON_ERROR_STOP=1 "$@"; }

[[ "$WRITER" =~ ^[1-9][0-9]{0,15}$ ]] || {
  echo "deploy-gate: bad writer generation" >&2
  exit 1
}
for f in ${STALE:-}; do rm -f -- "$f"; done

psql_db -v writer="$WRITER" <"$SQL" >/dev/null
actual=$(echo "SELECT executor||':'||generation FROM public.deploy_owner WHERE singleton AND NOT paused" | psql_db)
if [ "$actual" != "rust:$WRITER" ]; then
  echo "deploy-gate: PostgreSQL owner is '${actual:-paused}', not rust:$WRITER" >&2
  exit 1
fi
echo "deploy-gate: converged (owner rust:$WRITER)"
