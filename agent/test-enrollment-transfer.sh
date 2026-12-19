#!/usr/bin/env bash
# Run with the path to the controller-feature library test executable.
# Everything here is synthetic. Accept no database or connection settings.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
bin=$(dirname "$(command -v initdb)")
export DAEDALUS_FIXTURE_DIR="$tmp" DAEDALUS_FIXTURE_PSQL="$bin/psql"
env -i "$bin/initdb" --no-locale --encoding=UTF8 --auth-local=trust --auth-host=reject -D "$tmp/db" >/dev/null
env -i "$bin/pg_ctl" -D "$tmp/db" -l "$tmp/log" -o "-c listen_addresses='' -c unix_socket_directories=$tmp" -w start >/dev/null
trap 'env -i "$bin/pg_ctl" -D "$tmp/db" -m fast -w stop >/dev/null && rm -rf "$tmp"' EXIT
pg() { env -i "$bin/psql" -X -h "$tmp" -d postgres -v ON_ERROR_STOP=1 -qAt "$@"; }
pg -c 'CREATE TABLE nodes(id text PRIMARY KEY)'
pg -f app/drizzle/0022_slippery_magneto.sql
pg -f app/drizzle/0031_phone_nodes.sql
pg -f app/drizzle/0036_enrollment_handoff.sql
pg <<'SQL'
CREATE ROLE transfer LOGIN;
GRANT USAGE ON SCHEMA enrollment_handoff TO transfer;
GRANT EXECUTE ON FUNCTION enrollment_handoff.pause(text), enrollment_handoff.snapshot(text,text),
    enrollment_handoff.state(text), enrollment_handoff.reconcile(text,jsonb), enrollment_handoff.activate(text,text) TO transfer;
INSERT INTO enrollment_handoff.operations(id,operation)
 SELECT gen_random_uuid(),'sweep' FROM enrollment_handoff.gate WHERE singleton AND phase='legacy' FOR SHARE;
DO $$
BEGIN
  BEGIN
    PERFORM enrollment_handoff.pause('fixture');
    RAISE EXCEPTION 'missed admission';
  EXCEPTION WHEN raise_exception THEN IF SQLERRM!='drain enrollment operations' THEN RAISE; END IF;
  END;
END $$;
DELETE FROM enrollment_handoff.operations;
INSERT INTO nodes VALUES ('0123456789abcdef');
INSERT INTO node_tokens VALUES ('0123456789abcdef',repeat('1',64),to_timestamp(1.234567),NULL);
INSERT INTO node_tunnels VALUES ('0123456789abcdef',1,'192.0.2.1',to_timestamp(1));
INSERT INTO node_pair_tickets VALUES(repeat('2',64),2,'192.0.2.2','owner',to_timestamp(20),NULL,to_timestamp(1));
INSERT INTO enroll_codes VALUES(repeat('3',64),'0123456789abcdef',1,repeat('a',43),'fixture','example.invalid',to_timestamp(20),to_timestamp(2));
SQL
"$@" --ignored --exact controller::enrollment::transfer::tests::disposable_postgres_transfer
pg <<'SQL'
DO $$ BEGIN
    ASSERT (SELECT phase='legacy' AND generation=3 FROM enrollment_handoff.gate);
    ASSERT (SELECT count(*)=1 FROM node_tokens);
    ASSERT (SELECT count(*)=1 FROM node_tunnels);
    ASSERT (SELECT count(*)=0 FROM enroll_codes);
    ASSERT (SELECT extract(epoch FROM spent_at)*1000000=1797636672258123 FROM node_pair_tickets);
END $$;
SQL
