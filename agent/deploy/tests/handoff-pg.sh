#!/usr/bin/env bash
# Exercise the ignored Rust test in a private, local-only PostgreSQL cluster.
set -euo pipefail
if [[ -z "${DAEDALUS_TEST_CRASH_FEED:-}" ]]; then
  DAEDALUS_TEST_CRASH_FEED=0 bash "$0"
  DAEDALUS_TEST_CRASH_FEED=1 bash "$0"
  exit
fi
root=$(cd "$(dirname "$0")/../../.." && pwd)
cd "$root/agent"
tmp=$(mktemp -d /tmp/deploy-pg.XXXXXXXX)
export PGHOST="$tmp" PGUSER=postgres PGDATABASE=postgres
unset PGSERVICE PGHOSTADDR PGPORT
initdb --no-locale --encoding=UTF8 -U postgres -D "$tmp/db" >/dev/null
pg_ctl -D "$tmp/db" -l "$tmp/log" -o "-c listen_addresses='' -c unix_socket_directories=$tmp -c log_statement=none -c log_min_error_statement=panic -c log_min_messages=panic" -w start >/dev/null
trap 'pg_ctl -D "$tmp/db" -m fast -w stop >/dev/null && rm -rf -- "$tmp"' EXIT
pg(){ psql -X -w -h "$tmp" -U postgres -d postgres -v ON_ERROR_STOP=1 -qAt "$@"; }
pg -c "CREATE ROLE daedalus; CREATE ROLE tester LOGIN NOINHERIT"
for f in "$root"/app/drizzle/*.sql; do pg -f "$f" >/dev/null; done
pg -f "$root/nix/stacks/daedalus/assets/deploy-capture.sql" >/dev/null
pg <<'SQL'
INSERT INTO apps (name,image) VALUES ('aurora','library/aurora:stable');
UPDATE apps SET created_at='2025-01-01T00:00:00.123456Z',auth_isolated=true,auth_allowed_groups=ARRAY['member'],notes='{"retained":"yes"}';
INSERT INTO app_env_vars(app_id,key,value) SELECT id,'DEMO_LOCALE','en_US' FROM apps;
INSERT INTO app_tasks(app_id,task_id,schedule,command) SELECT id,'cleanup','0 3 * * *','["cleanup"]' FROM apps;
INSERT INTO deployments(app_id,digest,result,started_at,finished_at) SELECT id,'sha256:demo','ok','2025-01-01T00:00:00.123456Z',now() FROM apps;
INSERT INTO builds(app_id,sha,strategy,requested_by,state,size_bytes,created_at) SELECT id,repeat('a',40),'auto','operator','succeeded',123,'2025-01-01T00:00:00.456789Z' FROM apps;
INSERT INTO github_deliveries(id,event,outcome) VALUES ('old','push','ignored');
INSERT INTO settings(key,value) VALUES ('builds.lastSweep','1'),('other','2');
SQL
pg -f "$root/nix/stacks/daedalus/assets/deploy-gate.sql" >/dev/null
pg -c "GRANT daedalus_deploy_transfer TO tester;"
DAEDALUS_TEST_PSQL=$(command -v psql)
export DAEDALUS_TEST_PSQL DAEDALUS_TEST_PG_SOCKET="$tmp"
cargo test --locked --offline -p daedalus-deploy --lib handoff_pg -- --ignored
pg -c "SELECT 1 FROM public.settings WHERE key='other' AND value='2'::jsonb" | grep -qx 1
