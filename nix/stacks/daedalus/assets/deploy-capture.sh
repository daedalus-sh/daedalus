# shellcheck shell=bash
# Converges the deploy platform's change stream (deploy-capture.sql) on the
# control plane's database, and the read-only role its passive mirror reads
# it with (wave 6.8.2). MODE=install applies the capture, mints the role's
# password into PASSFILE (libpq's pgpass format) the first time, and grants
# the role exactly the six captured tables and the reader's functions; of
# `settings` it reads only the deploy rows, through settings_images().
# MODE=remove drops the capture (the triggers go with their functions) and
# takes the role's login away; with nothing installed it changes nothing.
# Parameters: MODE, DB, ROLE, PASSFILE, SQL.

umask 077
psql_db() { podman exec -i pg psql -X -q -U postgres -d "$DB" -tA -v ON_ERROR_STOP=1; }

if [ "$MODE" = remove ]; then
  echo "SET client_min_messages = warning; DROP SCHEMA IF EXISTS deploy_history CASCADE" | psql_db
  if [ "$(echo "SELECT 1 FROM pg_roles WHERE rolname='$ROLE'" | psql_db)" = 1 ]; then
    echo "ALTER ROLE $ROLE NOLOGIN; REVOKE CONNECT ON DATABASE \"$DB\" FROM $ROLE" | psql_db
  fi
  rm -f "$PASSFILE"
  echo "deploy-capture: removed"
  exit 0
fi

# Node's migrations make the seven tables when the app starts: until then
# there is nothing to capture, and the unit fails and is started again.
tables=$(echo "SELECT count(*) FROM pg_tables WHERE schemaname='public' AND tablename IN
  ('apps','app_env_vars','app_tasks','deployments','builds','github_deliveries','settings')" | psql_db)
if [ "$tables" != 7 ]; then
  echo "deploy-capture: $tables of the 7 captured tables exist; waiting for the app's migrations" >&2
  exit 1
fi

if [ ! -s "$PASSFILE" ]; then
  install -d -m 0700 "$(dirname "$PASSFILE")"
  pass=$(head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n')
  printf '*:*:%s:%s:%s\n' "$DB" "$ROLE" "$pass" >"$PASSFILE.tmp"
  mv -f "$PASSFILE.tmp" "$PASSFILE"
  echo "deploy-capture: minted a password into $PASSFILE"
fi
PASS=$(cut -d: -f5- "$PASSFILE")
# Minted as hex; refuse anything else rather than quote it into SQL.
if ! printf '%s' "$PASS" | grep -qE '^[a-f0-9]{48}$'; then
  echo "deploy-capture: the password in $PASSFILE has an unexpected shape; refusing" >&2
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
GRANT USAGE ON SCHEMA public, deploy_history TO $ROLE;
GRANT SELECT ON public.apps, public.app_env_vars, public.app_tasks, public.deployments,
  public.builds, public.github_deliveries TO $ROLE;
GRANT EXECUTE ON FUNCTION deploy_history.current(), deploy_history.meta(bigint),
  deploy_history.next(uuid, bigint), deploy_history.settings_images() TO $ROLE;
SQL
echo "deploy-capture: converged"
