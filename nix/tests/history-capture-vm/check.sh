# shellcheck shell=bash
# The game history capture (wave 6.3.2) inside the VM, against the VM's own
# PostgreSQL (default.nix). Three parts:
#   1. Write cost: single-frame transactions as the app writes them, plain
#      and captured, three runs each, alone and four writers at once, with
#      WAL inserted; the queue's size at a full retention window; every
#      retained image equal to its row as the snapshot reads it; the byte
#      bound.
#   2. The unit script twice (idempotent), its role and its refusals, and
#      remove mode.
#   3. The Rust source and mirror (agent/src/service/history.rs
#      `live_postgres`), through the same psql the controller spawns, with
#      a crash and a logical restore driven from inside the VM.
# Environment: SCHEMA (the app's game migrations and the nodes and settings
# tables), ASSETS (history-capture.{sh,sql}), HISTORY_TEST (the agent's test
# binary), PGUSER=postgres. Prints its figures; fails on a refusal that did
# not happen, an image that is not its row, or a failed live_postgres.
q() { psql -XqAt -v ON_ERROR_STOP=1 "$@"; }
q -c "CREATE ROLE daedalus LOGIN"

# The unit's own script, with `podman exec -i pg` dropped.
mkdir -p /tmp/shim
printf '#!/bin/sh\nshift 3\nexec "$@"\n' >/tmp/shim/podman
chmod +x /tmp/shim/podman
unit() { PATH=/tmp/shim:$PATH MODE=$1 DB=$2 ROLE=daedalus_history PASSFILE=/tmp/pass-$2/pgpass \
  SQL=$ASSETS/history-capture.sql bash -euo pipefail "$ASSETS/history-capture.sh"; }

fresh() {
  q -c "CREATE DATABASE $1 OWNER daedalus"
  q -U daedalus -d "$1" -f "$SCHEMA/0032_league.sql" -f "$SCHEMA/0033_aoe.sql" \
    -f "$SCHEMA/nodes-settings.sql"
}

# ---- 1. Write cost -----------------------------------------------------
fresh bench
q -U daedalus -d bench <<'SQL'
INSERT INTO league_games(game_id) VALUES (123);
-- As insertFrames: one frame per statement and per transaction. The
-- observed frame sizes (p50 491, p95 8,047, p99 37,325, max 267,256 bytes).
CREATE PROCEDURE write_frames(label text, start_n int) LANGUAGE plpgsql AS $$
DECLARE
    started timestamptz;
    varied text;
    payload jsonb;
BEGIN
    SELECT string_agg(md5(n::text), '') INTO varied FROM generate_series(1, 8352) n;
    started := clock_timestamp();
    FOR i IN start_n..start_n + 511 LOOP
        payload := jsonb_build_object('v', left(varied,
            CASE WHEN i % 512 = 0 THEN 267256 WHEN i % 100 = 0 THEN 37325
                 WHEN i % 20 = 0 THEN 8047 ELSE 491 END));
        INSERT INTO league_frames(game_id, n, at, kind, key, "full", body)
            VALUES (123, i, now(), 'type', 'sample', true, payload);
        COMMIT;
    END LOOP;
    RAISE NOTICE '%: % ms for 512 commits', label,
        round(extract(epoch FROM clock_timestamp() - started) * 1000, 1);
END $$;
SQL
run() { q -U daedalus -d bench -c "CALL write_frames('$1', $2)" 2>&1 | sed 's/^NOTICE: *//'; }
wal() { q -d bench -c 'SELECT pg_current_wal_insert_lsn()'; }
burst() {
  local label=$1 first=$2 lsn pids=()
  lsn=$(wal)
  for w in 0 1 2 3; do run "$label-$w" $((first + w * 512)) >/tmp/burst-$w & pids+=("$!"); done
  for p in "${pids[@]}"; do wait "$p"; done
  sort -t: -k2 -n /tmp/burst-* | tail -1 | sed "s/^/slowest of four /"
  echo "$label WAL bytes for 2048 commits: $(q -d bench -c "SELECT pg_wal_lsn_diff(pg_current_wal_insert_lsn(), '$lsn')")"
}
n=1
for r in 1 2 3; do
  lsn=$(wal); run "plain run $r" $n; n=$((n + 512))
  echo "plain run $r WAL bytes: $(q -d bench -c "SELECT pg_wal_lsn_diff(pg_current_wal_insert_lsn(), '$lsn')")"
done
burst plain-burst $n; n=$((n + 2048))
unit install bench
for r in 1 2 3; do
  lsn=$(wal); run "captured run $r" $n; n=$((n + 512))
  echo "captured run $r WAL bytes: $(q -d bench -c "SELECT pg_wal_lsn_diff(pg_current_wal_insert_lsn(), '$lsn')")"
done
burst captured-burst $n; n=$((n + 2048))
q -d bench <<'SQL'
SELECT 'retained batches ' || count(*) || ', positions ' || min(position) || '..' || max(position)
     || ', logical bytes ' || sum(bytes) FROM history.batch;
SELECT 'queue on disk ' || pg_size_pretty(sum(pg_total_relation_size(c.oid)))
  FROM pg_class c JOIN pg_namespace s ON s.oid = c.relnamespace
  WHERE s.nspname = 'history' AND c.relkind = 'r';
SQL
# Every retained image is its row as the snapshot reads it: the view, with
# the body's stored size (`body_bytes`), whatever storage the body took
# (inline, compressed, out of line).
same=$(q -d bench -c "SELECT count(*) = 256 AND bool_and(e.image = to_jsonb(f))
  FROM history.event e JOIN history.league_frames f
    ON f.game_id = (e.image->>'game_id')::bigint AND f.n = (e.image->>'n')::int")
[ "$same" = t ] || { echo "FAIL a retained image is not its row"; exit 1; }
echo "PASS every retained image is its row as the snapshot reads it"
# The byte bound: four 20 MiB transactions keep only what fits in 64 MiB.
q -U daedalus -d bench -c "INSERT INTO league_games(game_id) VALUES (124)"
for i in 1 2 3 4; do
  q -U daedalus -d bench -c "INSERT INTO league_frames(game_id, n, at, kind, key, \"full\", body)
    SELECT 124, $i * 100 + g, now(), 't', 'k', true, jsonb_build_object('v', repeat(md5(g::text), 131072))
    FROM generate_series(1, 5) g"
done
q -d bench -c "SELECT 'after four 20 MiB transactions: ' || count(*) || ' batches, ' || sum(bytes) || ' bytes (earlier batches at most 67108864, plus the newest)'
  FROM history.batch WHERE bytes > 1000000"

# ---- 2. The unit, its role and its refusals -----------------------------
fresh daedalus
unit install daedalus
unit install daedalus
test "$(stat -c %a /tmp/pass-daedalus/pgpass)" = 600
grep -qE '^\*:\*:daedalus:daedalus_history:[a-f0-9]{48}$' /tmp/pass-daedalus/pgpass
as_reader() { q -U daedalus_history -d daedalus -c "SET default_transaction_read_only = off" -c "$1"; }
for sql in "SELECT history.rotate()" "SELECT history.bootstrap()" "SELECT history.trim(1, 1)" \
  "SELECT * FROM history.event" "SELECT * FROM history.head" "DELETE FROM league_games" \
  "INSERT INTO aoe_names(kind, id, name) VALUES ('x', 1, 'x')" \
  "CREATE TABLE history.probe (n int)"; do
  if as_reader "$sql" 2>/tmp/refusal >/dev/null; then echo "FAIL reader may: $sql"; exit 1; fi
  grep -q "permission denied" /tmp/refusal || { cat /tmp/refusal; exit 1; }
done
for sql in "SELECT history.rotate()" "SELECT history.trim(1, 1)" "SELECT * FROM history.event" \
  "UPDATE history.head SET position = 0"; do
  if q -U daedalus -d daedalus -c "$sql" 2>/tmp/refusal >/dev/null; then echo "FAIL app may: $sql"; exit 1; fi
  grep -q "permission denied" /tmp/refusal || { cat /tmp/refusal; exit 1; }
done
q -U daedalus_history -d daedalus -c "SELECT history.current(), history.meta(1)" >/dev/null
echo "PASS unit twice, pgpass shape, eight reader and four app refusals"
unit remove bench
test "$(q -d bench -c "SELECT count(*) FROM pg_trigger WHERE tgname LIKE 'history_%'")" = 0
test "$(q -d bench -c "SELECT count(*) FROM pg_namespace WHERE nspname = 'history'")" = 0
q -U daedalus -d bench -c "INSERT INTO aoe_names(kind, id, name) VALUES ('after', 1, 'removed')"
q -c "ALTER ROLE daedalus_history LOGIN"
echo "PASS remove drops every trigger and the schema; the app writes on"

# ---- 3. The Rust source and mirror ---------------------------------------
# The steps live_postgres asks for (HISTORY_LIVE_HOOK): an immediate stop
# (SIGQUIT to the postmaster: a crash to the cluster) and a start; the unit
# again; a logical dump and restore of the database.
cat >/tmp/hook <<HOOK
#!/usr/bin/env bash
set -euo pipefail
export PATH=$PATH PGUSER=postgres
case \$1 in
  crash) systemctl kill --kill-whom=main --signal=SIGQUIT postgresql.service
         while systemctl is-active -q postgresql.service; do sleep 0.2; done
         systemctl start postgresql.service ;;
  bootstrap) PATH=/tmp/shim:\$PATH MODE=install DB=daedalus ROLE=daedalus_history \
               PASSFILE=/tmp/pass-daedalus/pgpass SQL=$ASSETS/history-capture.sql \
               bash -euo pipefail $ASSETS/history-capture.sh >/dev/null ;;
  restore) pg_dump -Fc -d daedalus -f /tmp/daedalus.dump
           dropdb --force daedalus
           createdb -O daedalus daedalus
           pg_restore -d daedalus /tmp/daedalus.dump ;;
esac
HOOK
chmod +x /tmp/hook
out=$(HISTORY_LIVE_PSQL=$(command -v psql) HISTORY_LIVE_HOOK=/tmp/hook \
  HISTORY_LIVE_READER_DSN="host=/run/postgresql dbname=daedalus user=daedalus_history" \
  HISTORY_LIVE_ADMIN_DSN="host=/run/postgresql dbname=daedalus user=postgres" \
  TMPDIR=/tmp "$HISTORY_TEST" --ignored --exact service::history::tests::live_postgres \
  --nocapture 2>&1) || { echo "$out"; echo "FAIL live_postgres"; exit 1; }
echo "$out" | grep -E "^(test |stage)" || true
echo "$out" | grep -q "^test result: ok. 1 passed" || { echo "$out"; echo "FAIL live_postgres"; exit 1; }
echo "PASS live capture, ordered stream, checkpoint refusals, retention, epochs, crash, restore, thread"
