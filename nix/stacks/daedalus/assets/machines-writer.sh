# shellcheck shell=bash
# Converges the role the controller reads the app's `node_tunnels` with
# (whether a machine logged in with a tunnel: revoke and forget ask), the
# app's until 6.4.3. Until 6.3.6 the same role wrote the passive copy of
# the machines (`nodes`, the seven game tables, the two runner tables);
# those tables are gone, the controller's store being their only copy, and
# what it was granted on them went with them. MODE=install mints the
# role's password into PASSFILE (libpq's pgpass format) the first time and
# grants it a read of `node_tunnels`, the two `providers.box` functions
# below and (6.10.1) the Apply's publication fence; four connections, the
# fence's calls beside the tail's and the machine writes'. MODE=remove
# takes the login away, drops the functions and the password.
# Parameters: MODE, DB, ROLE, PASSFILE.

umask 077
psql_db() { podman exec -i pg psql -X -q -U postgres -d "$DB" -tA -v ON_ERROR_STOP=1; }

if [ "$MODE" = remove ]; then
  if [ "$(echo "SELECT 1 FROM pg_roles WHERE rolname='$ROLE'" | psql_db)" = 1 ]; then
    echo "ALTER ROLE $ROLE NOLOGIN; REVOKE ALL ON public.node_tunnels FROM $ROLE; REVOKE CONNECT ON DATABASE \"$DB\" FROM $ROLE" | psql_db
  fi
  echo "DROP SCHEMA IF EXISTS machines_writer CASCADE" | psql_db
  rm -f "$PASSFILE"
  echo "machines-writer: removed"
  exit 0
fi

if [ "$(echo "SELECT count(*) FROM pg_tables WHERE schemaname='public' AND tablename='node_tunnels'" | psql_db)" != 1 ]; then
  echo "machines-writer: no node_tunnels table yet; waiting for the app's migrations" >&2
  exit 1
fi

if [ ! -s "$PASSFILE" ]; then
  install -d -m 0700 "$(dirname "$PASSFILE")"
  pass=$(head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n')
  printf '*:*:%s:%s:%s\n' "$DB" "$ROLE" "$pass" >"$PASSFILE.tmp"
  mv -f "$PASSFILE.tmp" "$PASSFILE"
  echo "machines-writer: minted a password into $PASSFILE"
fi
PASS=$(cut -d: -f5- "$PASSFILE")
# Minted as hex; refuse anything else rather than quote it into SQL.
if ! printf '%s' "$PASS" | grep -qE '^[a-f0-9]{48}$'; then
  echo "machines-writer: the password in $PASSFILE has an unexpected shape; refusing" >&2
  exit 1
fi

if [ "$(echo "SELECT 1 FROM pg_roles WHERE rolname='$ROLE'" | psql_db)" != 1 ]; then
  echo "CREATE ROLE $ROLE NOLOGIN" | psql_db
fi
# Over stdin, so the password is never on a command line. Read-only now.
psql_db <<SQL
ALTER ROLE $ROLE LOGIN PASSWORD '$PASS' NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS CONNECTION LIMIT 4;
ALTER ROLE $ROLE SET default_transaction_read_only = on;
ALTER ROLE $ROLE SET statement_timeout = '30s';
ALTER ROLE $ROLE SET idle_in_transaction_session_timeout = '60s';
GRANT CONNECT ON DATABASE "$DB" TO $ROLE;
GRANT USAGE ON SCHEMA public TO $ROLE;
GRANT SELECT ON public.node_tunnels TO $ROLE;
SQL
# The one setting a machine decision writes, `providers.box` (the Lemonade
# switches: decisions.rs BOX_PROVIDERS_KEY), as the app's writeSetting
# writes it, and its read for a lost answer's evidence. Two functions owned
# by the settings table's owner, so the role is granted these and never the
# table, and nothing past this key (6.3.6: the app's step door is gone).
psql_db <<SQL
CREATE SCHEMA IF NOT EXISTS machines_writer;
REVOKE ALL ON SCHEMA machines_writer FROM PUBLIC;
CREATE OR REPLACE FUNCTION machines_writer.write_box_providers(v jsonb) RETURNS void
  LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS \$f\$
  INSERT INTO public.settings(key, value) VALUES ('providers.box', v)
  ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now();
\$f\$;
CREATE OR REPLACE FUNCTION machines_writer.box_providers() RETURNS jsonb
  LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS \$f\$
  SELECT value FROM public.settings WHERE key = 'providers.box';
\$f\$;
DO \$o\$
DECLARE owner name := (SELECT tableowner FROM pg_tables WHERE schemaname = 'public' AND tablename = 'settings');
BEGIN
  EXECUTE format('ALTER SCHEMA machines_writer OWNER TO %I', owner);
  EXECUTE format('ALTER FUNCTION machines_writer.write_box_providers(jsonb) OWNER TO %I', owner);
  EXECUTE format('ALTER FUNCTION machines_writer.box_providers() OWNER TO %I', owner);
END
\$o\$;
REVOKE ALL ON FUNCTION machines_writer.write_box_providers(jsonb), machines_writer.box_providers() FROM PUBLIC;
GRANT USAGE ON SCHEMA machines_writer TO $ROLE;
GRANT EXECUTE ON FUNCTION machines_writer.write_box_providers(jsonb), machines_writer.box_providers() TO $ROLE;
SQL
# The Apply's publication fence (deploy-gate.sql's `apply_gate`), which the
# controller calls as this role since wave 6.10.1. deploy-gate.sql grants it
# when the role already exists; this grants it when the gate came first.
psql_db <<SQL
DO \$g\$
BEGIN
  IF to_regprocedure('deploy_history.apply_gate(text,bigint,text,uuid)') IS NOT NULL THEN
    GRANT USAGE ON SCHEMA deploy_history TO $ROLE;
    GRANT EXECUTE ON FUNCTION deploy_history.apply_gate(text,bigint,text,uuid) TO $ROLE;
  END IF;
END
\$g\$;
SQL
echo "machines-writer: converged"
