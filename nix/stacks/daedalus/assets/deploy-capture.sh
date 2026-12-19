# shellcheck shell=bash
# Converges the deploy platform's change stream (deploy-capture.sql) on the
# control plane's database, and the read-only role its passive mirror reads
# it with (wave 6.8.2). MODE=install applies the capture, mints the role's
# password into PASSFILE (libpq's pgpass format) the first time, and grants
# the role exactly the six captured tables and the reader's functions; of
# `settings` it reads only the deploy rows, through settings_images().
# MODE=remove drops the capture (the triggers go with their functions) and
# takes the role's login away; with nothing installed it changes nothing.
# PASSIVE=off (wave 6.8.5) keeps the capture and the gate installed but
# takes the reader's login and password file away: no follower reads it.
# Parameters: MODE, DB, ROLE, PASSFILE, SQL, GATE, TRANSFER_PASSFILE,
# HANDOFF_PATH, EXPECT_OWNER (executor:generation outside a pause) and PASSIVE.

umask 077
psql_db() { podman exec -i pg psql -X -q -U postgres -d "$DB" -tA -v ON_ERROR_STOP=1; }

# Withdraw temporary authority before convergence, even if the schema
# no longer validates. NOLOGIN and REVOKE cannot undo a prior SET ROLE.
# Refuse to admit either writer while a handoff session can still commit.
if [ -n "${GATE:-}" ] || [ -n "${HANDOFF_PATH:-}" ]; then
  if [ -n "${HANDOFF_PATH:-}" ]; then rm -f -- "$HANDOFF_PATH"; fi
  psql_db >/dev/null <<'SQL'
DO $gate$ BEGIN
 IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname='daedalus_deploy_operator') THEN
   IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname='daedalus_deploy_operator'
     AND (rolsuper OR rolcreaterole OR rolcreatedb OR rolreplication OR rolbypassrls OR rolinherit)) THEN
     RAISE EXCEPTION 'unexpected handoff login';
   END IF;
   ALTER ROLE daedalus_deploy_operator NOLOGIN PASSWORD NULL;
   EXECUTE format('REVOKE CONNECT ON DATABASE %I FROM daedalus_deploy_operator', current_database());
   IF EXISTS (SELECT 1 FROM pg_auth_members m JOIN pg_roles t ON t.oid=m.roleid
     JOIN pg_roles u ON u.oid=m.member WHERE t.rolname='daedalus_deploy_transfer'
      AND u.rolname='daedalus_deploy_operator') THEN
     REVOKE daedalus_deploy_transfer FROM daedalus_deploy_operator;
   END IF;
 END IF;
END $gate$;
SQL
  if [ "$(echo "SELECT count(*) FROM pg_stat_activity WHERE usename='daedalus_deploy_operator'" | psql_db)" != 0 ]; then
    echo "deploy-capture: waiting for the previous handoff session to exit" >&2
    exit 1
  fi
fi

# Ownership lives outside the disposable capture. Never drop its guard
# functions on a rollback or silently re-enable an unconfigured writer.
if [ "$MODE" = remove ] || [ -z "${GATE:-}" ]; then
  if [ "$(echo "SELECT to_regclass('public.deploy_owner') IS NOT NULL" | psql_db)" != f ]; then
    echo "deploy-capture: ownership gate installed; reconcile before changing capture mode" >&2
    exit 1
  fi
fi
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

if [ "${PASSIVE:-on}" != off ]; then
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
fi

psql_db <"$SQL" >/dev/null
if [ -n "${GATE:-}" ]; then
  psql_db <"$GATE" >/dev/null
  if [ -n "${TRANSFER_PASSFILE:-}" ]; then
    [ -z "${EXPECT_OWNER:-}" ] || exit 1
    handoff=$(head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n')
    [[ "$handoff" =~ ^[a-f0-9]{48}$ ]] || exit 1
    printf '*:*:%s:daedalus_deploy_operator:%s\n' "$DB" "$handoff" >"$TRANSFER_PASSFILE.tmp"
    mv -f "$TRANSFER_PASSFILE.tmp" "$TRANSFER_PASSFILE"
    if ! psql_db >/dev/null 2>&1 <<SQL
BEGIN;
SET LOCAL log_statement='none';
SET LOCAL log_min_error_statement='panic';
SET LOCAL password_encryption='scram-sha-256';
DO \$gate\$ BEGIN
 IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname='daedalus_deploy_operator') THEN
   CREATE ROLE daedalus_deploy_operator NOLOGIN NOINHERIT;
 END IF;
END \$gate\$;
ALTER ROLE daedalus_deploy_operator LOGIN NOINHERIT CONNECTION LIMIT 1 PASSWORD '$handoff';
GRANT CONNECT ON DATABASE "$DB" TO daedalus_deploy_operator;
GRANT daedalus_deploy_transfer TO daedalus_deploy_operator WITH INHERIT FALSE, SET TRUE;
COMMIT;
SQL
    then
      echo "deploy-capture: could not stage transfer login" >&2
      exit 1
    fi
    unset handoff
  else
    # Never guess the writer from a local switch alone. No credential
    # grants a scheduler access to the ownership tables.
    actual=$(echo "SELECT executor||':'||generation FROM public.deploy_owner WHERE singleton AND NOT paused" | psql_db)
    if [ -z "$actual" ] || [ "$actual" != "${EXPECT_OWNER:-}" ]; then
      echo "deploy-capture: PostgreSQL owner paused or generation mismatch" >&2
      exit 1
    fi
  fi
fi

# 6.8.5, replication stopped: the schema, its frozen head and the gate
# stay; the passive copy's reader loses its login and its password file.
if [ "${PASSIVE:-on}" = off ]; then
  if [ "$(echo "SELECT 1 FROM pg_roles WHERE rolname='$ROLE'" | psql_db)" = 1 ]; then
    echo "ALTER ROLE $ROLE NOLOGIN PASSWORD NULL; REVOKE CONNECT ON DATABASE \"$DB\" FROM $ROLE" | psql_db
  fi
  rm -f "$PASSFILE"
  echo "deploy-capture: converged; passive replication stopped"
  exit 0
fi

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
