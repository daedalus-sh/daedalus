#!/usr/bin/env bash
# Run the real converger against a disposable socket-only PostgreSQL.
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
tmp=$(mktemp -d /tmp/deploy-operator.XXXXXXXX)
export PGHOST="$tmp" PGUSER=postgres PGDATABASE=postgres
unset PGSERVICE PGHOSTADDR PGPORT
initdb --no-locale --encoding=UTF8 -U postgres -D "$tmp/db" >/dev/null
pg_ctl -D "$tmp/db" -l "$tmp/log" -o "-c listen_addresses='' -c unix_socket_directories=$tmp -c log_statement=none -c log_min_error_statement=panic -c log_min_messages=panic" -w start >/dev/null
trap 'pg_ctl -D "$tmp/db" -m fast -w stop >/dev/null && rm -rf -- "$tmp"' EXIT
pg(){ psql -X -w -h "$tmp" -U postgres -d postgres -v ON_ERROR_STOP=1 -qAt "$@"; }
pg -c 'CREATE ROLE daedalus; REVOKE CONNECT ON DATABASE postgres FROM PUBLIC'
for f in "$root"/app/drizzle/*.sql; do pg -f "$f" >/dev/null; done
podman(){
  [[ "$1 $2 $3 $4" == "exec -i pg psql" ]] || return 1
  shift 4
  psql -h "$tmp" "$@"
}
assets="$root/nix/stacks/daedalus/assets"
export MODE=install DB=postgres ROLE=daedalus_deploy_history PASSFILE="$tmp/pass"
export HANDOFF_PATH="$tmp/transfer" EXPECT_OWNER=""
export SQL="$assets/deploy-capture.sql" GATE="$assets/deploy-gate.sql"
converge(){
  # shellcheck disable=SC1091
  (source "$assets/deploy-capture.sh")
}
TRANSFER_PASSFILE="$tmp/transfer" converge
test "$(stat -c %a "$tmp/transfer")" = 600
test "$(pg -c "SELECT rolcanlogin AND NOT rolinherit AND pg_has_role(oid,'daedalus_deploy_transfer','SET') FROM pg_roles WHERE rolname='daedalus_deploy_operator'")" = t
test "$(pg -c "SELECT NOT pg_has_role('daedalus_deploy_history','daedalus_deploy_transfer','SET')")" = t

# Removing login or membership alone cannot undo an earlier SET ROLE.
coproc OPERATOR { psql -X -w -h "$tmp" -U daedalus_deploy_operator -d postgres -v ON_ERROR_STOP=1 -qAt; }
printf '%s\n' "SET ROLE daedalus_deploy_transfer; SELECT current_user;" >&"${OPERATOR[1]}"
read -r -t 5 selected <&"${OPERATOR[0]}"
test "$selected" = daedalus_deploy_transfer
refused(){
  if TRANSFER_PASSFILE='' EXPECT_OWNER="$1" converge; then
    echo 'unexpected writer admission' >&2
    exit 1
  fi
}
refused legacy:1
test ! -e "$HANDOFF_PATH"
test "$(pg -c "SELECT NOT rolcanlogin AND NOT pg_has_role(oid,'daedalus_deploy_transfer','SET') AND NOT has_database_privilege(oid,'postgres','CONNECT') FROM pg_roles WHERE rolname='daedalus_deploy_operator'")" = t
pid=$OPERATOR_PID
printf '%s\n' '\q' >&"${OPERATOR[1]}"
wait "$pid"
TRANSFER_PASSFILE='' EXPECT_OWNER=legacy:1 converge
refused rust:2
TRANSFER_PASSFILE="$tmp/transfer" converge
pg -c "SELECT deploy_history.pause_writer('legacy',1)" >/dev/null
refused legacy:1
pg -c "UPDATE public.deploy_owner SET executor='rust', generation=2, checkpoint=repeat('a',64)"
refused rust:2
pg -c "SELECT deploy_history.resume_writer('rust',2,repeat('a',64))" >/dev/null
TRANSFER_PASSFILE='' EXPECT_OWNER=rust:2 converge
refused legacy:1

# 6.8.5: replication stopped under the Rust writer. The reader loses its
# login and password file; the capture, its head and the gate stay.
head=$(pg -c "SELECT deploy_history.current()")
test "$(pg -c "SELECT rolcanlogin FROM pg_roles WHERE rolname='daedalus_deploy_history'")" = t
test -s "$PASSFILE"
PASSIVE=off TRANSFER_PASSFILE='' EXPECT_OWNER=rust:2 converge
test ! -e "$PASSFILE"
test "$(pg -c "SELECT NOT rolcanlogin AND rolpassword IS NULL AND NOT has_database_privilege('daedalus_deploy_history','postgres','CONNECT') FROM pg_authid WHERE rolname='daedalus_deploy_history'")" = t
test "$(pg -c "SELECT deploy_history.current()")" = "$head"
test "$(pg -c "SELECT executor||':'||generation||':'||paused FROM public.deploy_owner WHERE singleton")" = rust:2:false
test "$(pg -c "SELECT count(*) FROM pg_trigger t JOIN pg_proc p ON p.oid=t.tgfoid JOIN pg_namespace n ON n.oid=p.pronamespace WHERE n.nspname='deploy_history' AND NOT t.tgisinternal")" -gt 0
# The gate still refuses a stale writer with replication stopped.
if PASSIVE=off TRANSFER_PASSFILE='' EXPECT_OWNER=legacy:1 converge; then
  echo 'unexpected writer admission with replication stopped' >&2
  exit 1
fi
# The way back turns it on again: a fresh password, the login restored.
PASSIVE=on TRANSFER_PASSFILE='' EXPECT_OWNER=rust:2 converge
test -s "$PASSFILE"
test "$(pg -c "SELECT rolcanlogin AND has_database_privilege('daedalus_deploy_history','postgres','CONNECT') FROM pg_roles WHERE rolname='daedalus_deploy_history'")" = t
test "$(pg -c "SELECT deploy_history.current()")" = "$head"

TRANSFER_PASSFILE="$tmp/transfer" converge
pg -c "SELECT deploy_history.pause_writer('rust',2)" >/dev/null
pg -c "UPDATE public.deploy_owner SET executor='legacy', generation=3, checkpoint=repeat('b',64)"
pg -c "SELECT deploy_history.resume_writer('legacy',3,repeat('b',64))" >/dev/null
TRANSFER_PASSFILE='' EXPECT_OWNER=legacy:3 converge
refused legacy:1
refused rust:2
TRANSFER_PASSFILE="$tmp/transfer" converge
GATE='' refused legacy:3
test ! -e "$HANDOFF_PATH"
test "$(pg -c "SELECT NOT rolcanlogin FROM pg_roles WHERE rolname='daedalus_deploy_operator'")" = t
echo 'operator separation, withdrawal and forward/reverse readiness passed'
