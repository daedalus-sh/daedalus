# shellcheck shell=bash
# Takes the history change stream off the control plane's database: its
# schema, with the triggers on the app's `settings`, and its reader's login
# and password. In the transaction that drops the stream, the app's
# `providers.box` row is written to $ROW as one line of JSON (an empty file
# when there is no such row): the controller takes the setting over only
# when its store holds that value (Store::own_settings). No settings table,
# no file. Safe to run again. Parameters: DB, ROLE, PASSFILE, ROW.

umask 077
psql_db() { podman exec -i pg psql -X -q -U postgres -d "$DB" -tA -v ON_ERROR_STOP=1; }

drop="SET client_min_messages = warning; DROP SCHEMA IF EXISTS history CASCADE;"
if [ "$(echo "SELECT to_regclass('public.settings') IS NOT NULL" | psql_db)" = t ]; then
  psql_db >"$ROW.tmp" <<SQL
BEGIN;
LOCK TABLE public.settings IN SHARE ROW EXCLUSIVE MODE;
SELECT to_jsonb(s) FROM public.settings s WHERE key = 'providers.box';
$drop
COMMIT;
SQL
  mv -f "$ROW.tmp" "$ROW"
else
  echo "$drop" | psql_db
fi
if [ "$(echo "SELECT 1 FROM pg_roles WHERE rolname='$ROLE'" | psql_db)" = 1 ]; then
  echo "ALTER ROLE $ROLE NOLOGIN; REVOKE CONNECT ON DATABASE \"$DB\" FROM $ROLE" | psql_db
fi
rm -f "$PASSFILE"
echo "history-capture: removed"
