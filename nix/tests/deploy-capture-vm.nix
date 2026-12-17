# A VM test of the deploy platform's change stream (wave 6.8.2,
# nix/stacks/daedalus/assets/deploy-capture.sql) on a disposable PostgreSQL:
# the capture applied as the box's unit applies it, twice (it is idempotent),
# over tables shaped as Node's, then:
#   - a write to a `settings` key the deploy platform does not own (the
#     local session secret among them) never leaves a capture row, nor moves
#     the head;
#   - each deploy key's insert, update and delete leaves one batch, with the
#     image or the key's tombstone;
#   - `settings_images()` returns exactly the four deploy keys, to a role
#     granted nothing on `settings` itself (the grants deploy-capture.sh
#     makes), and that role cannot read `settings`;
#   - one settings write costs this much more once the capture is armed:
#     EXPLAIN ANALYZE's execution time, the median of 50, before and after,
#     printed to the log.
#
# Not a flake check (the operator's rule: no VM builds in CI). Run it by hand
# after changing the capture: `nix build .#vmtest-deploy-capture -L`.
{ pkgs }:
let
  sql = ../stacks/daedalus/assets/deploy-capture.sql;
  tables = pkgs.writeText "tables.sql" ''
    CREATE TABLE apps (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), name text NOT NULL);
    CREATE TABLE app_env_vars (id uuid PRIMARY KEY DEFAULT gen_random_uuid());
    CREATE TABLE app_tasks (id uuid PRIMARY KEY DEFAULT gen_random_uuid());
    CREATE TABLE deployments (id uuid PRIMARY KEY DEFAULT gen_random_uuid());
    CREATE TABLE builds (id uuid PRIMARY KEY DEFAULT gen_random_uuid());
    CREATE TABLE github_deliveries (id text PRIMARY KEY);
    -- As app/src/host/schema.ts declares it.
    CREATE TABLE settings (
      key text PRIMARY KEY,
      value jsonb NOT NULL,
      updated_at timestamptz NOT NULL DEFAULT now()
    );
    INSERT INTO settings (key, value) VALUES
      ('auth.localSessionSecret', '"fixture"'), ('ui.theme', '"dark"');
  '';
  # deploy-capture.sh's grants, for the reader's role.
  grants = pkgs.writeText "grants.sql" ''
    CREATE ROLE reader LOGIN;
    GRANT USAGE ON SCHEMA public, deploy_history TO reader;
    GRANT SELECT ON public.apps, public.app_env_vars, public.app_tasks, public.deployments,
      public.builds, public.github_deliveries TO reader;
    GRANT EXECUTE ON FUNCTION deploy_history.current(), deploy_history.meta(bigint),
      deploy_history.next(uuid, bigint), deploy_history.settings_images() TO reader;
  '';
in
pkgs.testers.runNixOSTest {
  name = "deploy-capture";
  nodes.machine = {
    services.postgresql = {
      enable = true;
      package = pkgs.postgresql_17;
      ensureDatabases = [ "fixture" ];
    };
  };
  testScript = ''
    import json
    import shlex
    import statistics

    def psql(sql):
        return f"sudo -u postgres psql -X -q -d fixture -tA -v ON_ERROR_STOP=1 -c {shlex.quote(sql)}"

    def q(sql):
        return machine.succeed(psql(sql)).strip()

    def as_reader(sql):
        # The reader's privileges, in a session the peer-authenticated
        # superuser opened (the VM has no password for it).
        return "SET ROLE reader; " + sql

    def head():
        return int(q("SELECT position FROM deploy_history.head WHERE singleton"))

    def events():
        return int(q("SELECT count(*) FROM deploy_history.event"))

    def write_ms(key):
        out = q(
            f"EXPLAIN (ANALYZE, FORMAT JSON) UPDATE settings SET value = to_jsonb(clock_timestamp()) WHERE key = '{key}'"
        )
        return json.loads(out)[0]["Execution Time"]

    def median(key, n=50):
        return statistics.median(write_ms(key) for _ in range(n))

    machine.wait_for_unit("postgresql.service")
    machine.succeed("sudo -u postgres psql -X -q -d fixture -v ON_ERROR_STOP=1 -f ${tables}")
    q("INSERT INTO settings (key, value) VALUES ('builds.lastSweep', '{}')")

    unarmed = {k: median(k) for k in ("builds.lastSweep", "ui.theme")}

    for _ in range(2):
        machine.succeed("sudo -u postgres psql -X -q -d fixture -v ON_ERROR_STOP=1 -f ${sql}")
    machine.succeed("sudo -u postgres psql -X -q -d fixture -v ON_ERROR_STOP=1 -f ${grants}")

    # Writes to keys that are not the deploy platform's leave nothing.
    start, rows = head(), events()
    q("UPDATE settings SET value = '\"rotated\"' WHERE key = 'auth.localSessionSecret'")
    q("INSERT INTO settings (key, value) VALUES ('auth.localSetupToken', '{}')")
    q("DELETE FROM settings WHERE key = 'auth.localSetupToken'")
    q("UPDATE settings SET value = '\"light\"' WHERE key = 'ui.theme'")
    assert head() == start, "a non-deploy settings write took a batch"
    assert events() == rows, "a non-deploy settings write left a capture row"
    assert q("SELECT count(*) FROM deploy_history.event WHERE image::text LIKE '%auth.%'") == "0"

    # Each deploy key's change is one batch: its image, or its tombstone.
    q("INSERT INTO settings (key, value) VALUES ('builds.reportFailures', '{}')")
    assert head() == start + 1
    q("UPDATE settings SET value = '{\"x\": 1}' WHERE key = 'builds.reportFailures'")
    assert head() == start + 2
    q("DELETE FROM settings WHERE key = 'builds.reportFailures'")
    assert head() == start + 3
    last = q(
        "SELECT removed || ' ' || image::text FROM deploy_history.event ORDER BY position DESC, ordinal DESC LIMIT 1"
    )
    assert last == 'true {"key": "builds.reportFailures"}', last
    assert q("SELECT image->>'key' FROM deploy_history.event WHERE position = "
             + str(start + 2)) == "builds.reportFailures"

    # The reader sees the four deploy keys and nothing else of settings.
    for key in ("builds.reportFailures", "github.app.creation", "github.app.pendingApply"):
        q(f"INSERT INTO settings (key, value) VALUES ('{key}', '{{}}')")
    keys = q(as_reader(
        "SELECT string_agg(image::jsonb->>'key', ',' ORDER BY image::jsonb->>'key') FROM deploy_history.settings_images() image"
    ))
    assert keys == "builds.lastSweep,builds.reportFailures,github.app.creation,github.app.pendingApply", keys
    machine.fail(psql(as_reader("SELECT key FROM settings")))

    armed = {k: median(k) for k in ("builds.lastSweep", "ui.theme")}
    for k in unarmed:
        print(f"settings write, {k}: unarmed {unarmed[k]:.3f} ms, armed {armed[k]:.3f} ms (median of 50)")
  '';
}
