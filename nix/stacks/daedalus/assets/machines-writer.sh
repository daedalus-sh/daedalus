# shellcheck shell=bash
# Converges the role the controller writes the `nodes` copy with once Rust
# owns the machines (wave 6.3.4, `fleet.daedalus.machinesOwner = "rust"`):
# Postgres is then the passive copy, fed in order from the controller's
# journal until 6.3.5, and Node's to take back on the way back.
# MODE=install mints the role's password into PASSFILE (libpq's pgpass
# format) the first time and grants it `nodes`: read, insert, update,
# delete (a deletion cascades to node_tokens and node_tunnels as Node's
# does), the same on the seven game tables and the two runner tables,
# whose journal it feeds too,
# and a read of `node_tunnels`, whether a machine logged in with a
# tunnel (revoke and forget ask). MODE=remove, the default switch, takes
# the login away and drops the password. Parameters: MODE, DB, ROLE,
# PASSFILE.

umask 077
psql_db() { podman exec -i pg psql -X -q -U postgres -d "$DB" -tA -v ON_ERROR_STOP=1; }

if [ "$MODE" = remove ]; then
  if [ "$(echo "SELECT 1 FROM pg_roles WHERE rolname='$ROLE'" | psql_db)" = 1 ]; then
    echo "ALTER ROLE $ROLE NOLOGIN; REVOKE ALL ON public.nodes FROM $ROLE; REVOKE ALL ON public.node_tunnels FROM $ROLE; REVOKE ALL ON public.league_games, public.league_frames, public.league_latest, public.aoe_clients, public.aoe_games, public.aoe_ops, public.aoe_names, public.runner_jobs, public.runners FROM $ROLE; REVOKE CONNECT ON DATABASE \"$DB\" FROM $ROLE" | psql_db
  fi
  rm -f "$PASSFILE"
  echo "machines-writer: removed"
  exit 0
fi

if [ "$(echo "SELECT count(*) FROM pg_tables WHERE schemaname='public' AND tablename='nodes'" | psql_db)" != 1 ]; then
  echo "machines-writer: no nodes table yet; waiting for the app's migrations" >&2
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
# Over stdin, so the password is never on a command line.
psql_db <<SQL
ALTER ROLE $ROLE LOGIN PASSWORD '$PASS' NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS CONNECTION LIMIT 2;
ALTER ROLE $ROLE SET statement_timeout = '30s';
ALTER ROLE $ROLE SET idle_in_transaction_session_timeout = '60s';
GRANT CONNECT ON DATABASE "$DB" TO $ROLE;
GRANT USAGE ON SCHEMA public TO $ROLE;
GRANT SELECT, INSERT, UPDATE, DELETE ON public.nodes TO $ROLE;
GRANT SELECT ON public.node_tunnels TO $ROLE;
GRANT SELECT, INSERT, UPDATE, DELETE ON public.league_games, public.league_frames,
  public.league_latest, public.aoe_clients, public.aoe_games, public.aoe_ops,
  public.aoe_names, public.runner_jobs, public.runners TO $ROLE;
SQL
echo "machines-writer: converged"
