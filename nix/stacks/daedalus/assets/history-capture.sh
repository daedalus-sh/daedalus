# shellcheck shell=bash
# Converges the game history change stream (history-capture.sql) on the
# control plane's database, and the read-only role its passive mirror reads
# it with. MODE=install applies the capture, mints the role's password into
# PASSFILE (libpq's pgpass format) the first time, and grants the role
# exactly the captured tables (the seven game tables, nodes and the two
# runner tables), the view of the allowlisted settings rows (never
# public.settings) and the reader's functions. MODE=remove
# drops the capture (the triggers go with their functions) and takes the
# role's login away. Parameters: MODE, DB, ROLE, PASSFILE, SQL.

umask 077
psql_db() { podman exec -i pg psql -X -q -U postgres -d "$DB" -tA -v ON_ERROR_STOP=1; }

if [ "$MODE" = remove ]; then
  echo "SET client_min_messages = warning; DROP SCHEMA IF EXISTS history CASCADE" | psql_db
  if [ "$(echo "SELECT 1 FROM pg_roles WHERE rolname='$ROLE'" | psql_db)" = 1 ]; then
    echo "ALTER ROLE $ROLE NOLOGIN; REVOKE CONNECT ON DATABASE \"$DB\" FROM $ROLE" | psql_db
  fi
  rm -f "$PASSFILE"
  echo "history-capture: removed"
  exit 0
fi

# Node's migrations make the eleven tables when the app starts: until then
# there is nothing to capture, and the unit fails and is started again.
tables=$(echo "SELECT count(*) FROM pg_tables WHERE schemaname='public' AND tablename IN
  ('league_games','league_frames','league_latest','aoe_clients','aoe_names','aoe_games','aoe_ops','nodes','settings',
  'runner_jobs','runners')" | psql_db)
if [ "$tables" != 11 ]; then
  echo "history-capture: $tables of the 11 captured tables exist; waiting for the app's migrations" >&2
  exit 1
fi

if [ ! -s "$PASSFILE" ]; then
  install -d -m 0700 "$(dirname "$PASSFILE")"
  pass=$(head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n')
  printf '*:*:%s:%s:%s\n' "$DB" "$ROLE" "$pass" >"$PASSFILE.tmp"
  mv -f "$PASSFILE.tmp" "$PASSFILE"
  echo "history-capture: minted a password into $PASSFILE"
fi
PASS=$(cut -d: -f5- "$PASSFILE")
# Minted as hex; refuse anything else rather than quote it into SQL.
if ! printf '%s' "$PASS" | grep -qE '^[a-f0-9]{48}$'; then
  echo "history-capture: the password in $PASSFILE has an unexpected shape; refusing" >&2
  exit 1
fi

psql_db <"$SQL" >/dev/null

if [ "$(echo "SELECT 1 FROM pg_roles WHERE rolname='$ROLE'" | psql_db)" != 1 ]; then
  echo "CREATE ROLE $ROLE NOLOGIN" | psql_db
fi
# Over stdin, so the password is never on a command line.
psql_db <<SQL
ALTER ROLE $ROLE LOGIN PASSWORD '$PASS' NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS CONNECTION LIMIT 2;
ALTER ROLE $ROLE SET default_transaction_read_only = on;
ALTER ROLE $ROLE SET statement_timeout = '30s';
ALTER ROLE $ROLE SET idle_in_transaction_session_timeout = '60s';
GRANT CONNECT ON DATABASE "$DB" TO $ROLE;
GRANT USAGE ON SCHEMA public, history TO $ROLE;
GRANT SELECT ON public.league_games, public.league_frames, public.league_latest,
  public.aoe_clients, public.aoe_names, public.aoe_games, public.aoe_ops, public.nodes,
  public.runner_jobs, public.runners, history.settings, history.league_frames TO $ROLE;
GRANT EXECUTE ON FUNCTION history.current(), history.meta(bigint), history.setting_keys(),
  history.next(uuid, bigint) TO $ROLE;
SQL
echo "history-capture: converged"
