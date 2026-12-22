# The history change stream's removal (assets/history-capture.sh) on a
# disposable PostgreSQL: the app's `providers.box` row is kept in a file
# before the stream goes, the reader's login goes with it, and a second run,
# a missing row and a missing table are all fine.
{ pkgs }:
let
  # The unit reaches the cluster through its container; here it is local.
  podman = pkgs.writeShellScriptBin "podman" ''
    shift 3 # exec -i pg
    exec "$@"
  '';
  capture = pkgs.writeShellApplication {
    name = "daedalus-history-capture";
    text = builtins.readFile ../stacks/daedalus/assets/history-capture.sh;
  };
in
pkgs.runCommand "history-capture-check"
  {
    nativeBuildInputs = [
      pkgs.postgresql
      podman
      capture
    ];
  }
  ''
    export PGDATA=$PWD/db PGHOST=$PWD DB=daedalus ROLE=daedalus_history PASSFILE=$PWD/pgpass ROW=$PWD/row.json
    initdb -U postgres >/dev/null
    pg_ctl -w -l log -o "-k $PWD -c listen_addresses=" start >/dev/null
    trap 'pg_ctl -m immediate stop >/dev/null' EXIT
    q() { psql -X -q -U postgres -d "''${2:-daedalus}" -tA -v ON_ERROR_STOP=1 -c "$1"; }
    is() { [ "$1" = "$2" ] || { echo "got: $1, want: $2" >&2; exit 1; }; }
    q 'CREATE DATABASE daedalus' postgres

    daedalus-history-capture # no settings table yet
    [ ! -e "$ROW" ]

    q "CREATE TABLE settings(key text PRIMARY KEY, value jsonb NOT NULL);
       CREATE SCHEMA history;
       CREATE FUNCTION history.record() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN NULL; END';
       CREATE TRIGGER history AFTER INSERT ON settings FOR EACH ROW EXECUTE FUNCTION history.record();
       CREATE ROLE daedalus_history LOGIN;"
    touch "$PASSFILE"
    daedalus-history-capture # no such row: an empty file
    [ -e "$ROW" ] && [ ! -s "$ROW" ] && [ ! -e "$PASSFILE" ]
    is "$(q "SELECT to_regnamespace('history') IS NULL")" t
    is "$(q "SELECT count(*) FROM pg_trigger WHERE NOT tgisinternal")" 0
    is "$(q "SELECT rolcanlogin FROM pg_roles WHERE rolname = 'daedalus_history'")" f

    q "INSERT INTO settings VALUES ('ui.theme', '\"dark\"'), ('providers.box', '{\"ollama\": true}')"
    daedalus-history-capture
    is "$(cat "$ROW")" '{"key": "providers.box", "value": {"ollama": true}}'
    touch $out
  ''
