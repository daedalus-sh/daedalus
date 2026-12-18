# A VM test of the deploy platform's change stream (wave 6.8.2) on a
# disposable PostgreSQL: the box's own capture script
# (nix/stacks/daedalus/assets/deploy-capture.sh, with its SQL) over tables
# shaped as Node's, and the controller's own follower
# (`daedalus-agent deploy-copy-check`) reading it as the read-only role, over
# a password login, as the box does. It proves:
#   - install converges, twice (idempotent), and mints the role's password;
#   - a transaction writing all six tables leaves one batch, its rows in
#     statement order; consecutive transactions take consecutive positions;
#     a key change leaves the old key's tombstone and the new image;
#   - a rolled-back write leaves nothing, nor moves the head;
#   - a write to a `settings` key the deploy platform does not own (the
#     local session secret among them) never leaves a capture row;
#   - `settings_images()` returns exactly the four deploy keys to the role,
#     and the role cannot read `settings` itself;
#   - the follower seeds a fresh copy from a snapshot, then follows the
#     batches since into the same copy (no new snapshot), and each time the
#     copy equals the source by count and content (table by table here, row
#     by row in the follower's own comparison);
#   - remove mode drops the capture and the role's login, twice (idempotent),
#     and the follower is then refused;
#   - one settings write costs this much more once the capture is armed:
#     EXPLAIN ANALYZE's execution time, the median of 50, printed to the log.
#
# Not a flake check (the operator's rule: no VM builds in CI). Run it by hand
# after changing the capture or the follower:
# `nix build --no-link -L .#vmtest-deploy-capture`.
{ pkgs }:
let
  agent = pkgs.callPackage ../pkgs/daedalus-agent.nix { };
  psqlBin = "${pkgs.postgresql_17}/bin/psql";
  role = "daedalus_deploy_history";
  passFile = "/var/lib/deploy-check/pgpass";
  tables = pkgs.writeText "tables.sql" ''
    -- Node's six tables, cut to the column kinds whose JSON rendering the
    -- capture and the snapshot must agree on, and `settings` as
    -- app/src/host/schema.ts declares it.
    CREATE TABLE apps (
      id uuid PRIMARY KEY DEFAULT gen_random_uuid(), name text NOT NULL,
      created_at timestamptz NOT NULL DEFAULT now(), config jsonb NOT NULL DEFAULT '{}',
      weight double precision NOT NULL DEFAULT 0.1
    );
    CREATE TABLE app_env_vars (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), app_id uuid, value text);
    CREATE TABLE app_tasks (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), app_id uuid, position integer);
    CREATE TABLE deployments (
      id uuid PRIMARY KEY DEFAULT gen_random_uuid(), app_id uuid,
      started_at timestamptz NOT NULL DEFAULT now()
    );
    CREATE TABLE builds (
      id uuid PRIMARY KEY DEFAULT gen_random_uuid(), app_id uuid,
      timings jsonb NOT NULL DEFAULT '{"total": 12.5}'
    );
    CREATE TABLE github_deliveries (id text PRIMARY KEY, received_at timestamptz NOT NULL DEFAULT now());
    CREATE TABLE settings (
      key text PRIMARY KEY,
      value jsonb NOT NULL,
      updated_at timestamptz NOT NULL DEFAULT now()
    );
    -- What is there before the capture: the follower's snapshot.
    INSERT INTO apps (name, config) VALUES ('alpha', '{"port": 3000}'), ('beta', '{"tags": ["x"]}');
    INSERT INTO app_env_vars (app_id, value) SELECT id, 'v-' || name FROM apps;
    INSERT INTO app_tasks (app_id, position) SELECT id, 1 FROM apps;
    INSERT INTO deployments (app_id) SELECT id FROM apps;
    INSERT INTO builds (app_id) SELECT id FROM apps;
    INSERT INTO github_deliveries (id) VALUES ('d-1'), ('d-2');
    INSERT INTO settings (key, value) VALUES
      ('auth.localSessionSecret', '"fixture"'), ('ui.theme', '"dark"'),
      ('builds.lastSweep', '{}');
  '';
  # deploy-capture.sh reaches the cluster as `podman exec -i pg psql …`; in
  # the VM the cluster is the host's own.
  podman = pkgs.writeShellScriptBin "podman" ''
    [ "$1 $2 $3 $4" = "exec -i pg psql" ] || { echo "unexpected: podman $*" >&2; exit 2; }
    shift 4
    exec /run/wrappers/bin/sudo -u postgres ${psqlBin} "$@"
  '';
  capture =
    mode:
    pkgs.writeShellApplication {
      name = "deploy-capture-${mode}";
      runtimeInputs = [
        podman
        pkgs.coreutils
        pkgs.gnugrep
      ];
      runtimeEnv = {
        MODE = mode;
        DB = "fixture";
        ROLE = role;
        PASSFILE = passFile;
        SQL = "${../stacks/daedalus/assets/deploy-capture.sql}";
      };
      text = builtins.readFile ../stacks/daedalus/assets/deploy-capture.sh;
    };
  install = capture "install";
  remove = capture "remove";
  check = pkgs.writeShellScript "deploy-copy-check" ''
    export DAEDALUS_DEPLOY_PSQL=${psqlBin}
    export DAEDALUS_DEPLOY_PASSFILE=${passFile}
    export DAEDALUS_DEPLOY_DSN="host=127.0.0.1 port=5432 dbname=fixture user=${role} connect_timeout=10"
    exec ${agent}/bin/daedalus-agent deploy-copy-check /var/lib/deploy-check/copy.sqlite
  '';
in
pkgs.testers.runNixOSTest {
  name = "deploy-capture";
  nodes.machine = {
    services.postgresql = {
      enable = true;
      package = pkgs.postgresql_17;
      ensureDatabases = [ "fixture" ];
      # The role logs in with its password over TCP, as on the box.
      authentication = "host fixture ${role} 127.0.0.1/32 scram-sha-256";
    };
  };
  testScript = ''
    import json
    import shlex
    import statistics

    SIX = ("apps", "app_env_vars", "app_tasks", "deployments", "builds", "github_deliveries")

    def psql(sql):
        return f"sudo -u postgres psql -X -q -d fixture -tA -v ON_ERROR_STOP=1 -c {shlex.quote(sql)}"

    def q(sql):
        return machine.succeed(psql(sql)).strip()

    def as_role(sql):
        # The role's privileges, in a session the peer-authenticated
        # superuser opened.
        return "SET ROLE ${role}; " + sql

    def head():
        return int(q("SELECT position FROM deploy_history.head WHERE singleton"))

    def events():
        return int(q("SELECT count(*) FROM deploy_history.event"))

    def batch(position):
        return q(
            "SELECT string_agg(source || ':' || removed, ',' ORDER BY ordinal) "
            f"FROM deploy_history.event WHERE position = {position}"
        )

    def counts():
        out = {t: int(q(f"SELECT count(*) FROM {t}")) for t in SIX}
        out["settings"] = int(q(
            "SELECT count(*) FROM settings WHERE key = ANY (deploy_history.settings_keys())"
        ))
        return out

    def follow():
        report = json.loads(machine.succeed("${check}"))
        assert report["verified"] == "equal", report
        assert report["position"] == head(), (report, head())
        rows = {name: t["rows"] for name, t in report["tables"].items()}
        assert rows == counts(), (rows, counts())
        return report

    def write_ms(key):
        out = q(
            f"EXPLAIN (ANALYZE, FORMAT JSON) UPDATE settings SET value = to_jsonb(clock_timestamp()) WHERE key = '{key}'"
        )
        return json.loads(out)[0]["Execution Time"]

    def median(key, n=50):
        return statistics.median(write_ms(key) for _ in range(n))

    machine.wait_for_unit("postgresql.service")
    machine.succeed("sudo -u postgres psql -X -q -d fixture -v ON_ERROR_STOP=1 -f ${tables}")
    unarmed = {k: median(k) for k in ("builds.lastSweep", "ui.theme")}

    with subtest("install converges, twice"):
        for _ in range(2):
            out = machine.succeed("${install}/bin/deploy-capture-install")
            assert "deploy-capture: converged" in out, out
        assert machine.succeed("stat -c %a ${passFile}").strip() == "600"
        assert q("SELECT rolcanlogin FROM pg_roles WHERE rolname = '${role}'") == "t"

    with subtest("the follower seeds a fresh copy from a snapshot"):
        seeded = follow()
        assert (seeded["seeded"], seeded["advanced"], seeded["replaced"]) == (1, 0, 0), seeded
    first = head()

    with subtest("one transaction over the six tables is one batch, in statement order"):
        q("""BEGIN;
            INSERT INTO apps (name, weight) VALUES ('gamma', 0.30000000000000004);
            INSERT INTO app_env_vars (app_id, value) SELECT id, 'g' FROM apps WHERE name = 'gamma';
            INSERT INTO app_tasks (app_id, position) SELECT id, 2 FROM apps WHERE name = 'gamma';
            INSERT INTO deployments (app_id) SELECT id FROM apps WHERE name = 'gamma';
            INSERT INTO builds (app_id) SELECT id FROM apps WHERE name = 'gamma';
            INSERT INTO github_deliveries (id) VALUES ('d-3');
            COMMIT;""")
        assert head() == first + 1
        assert batch(first + 1) == ",".join(f"{t}:false" for t in SIX), batch(first + 1)

    with subtest("consecutive transactions take consecutive positions"):
        q("UPDATE apps SET config = '{\"port\": 3001}' WHERE name = 'alpha'")
        q("DELETE FROM deployments WHERE app_id = (SELECT id FROM apps WHERE name = 'beta')")
        q("UPDATE github_deliveries SET id = 'd-9' WHERE id = 'd-1'")
        assert head() == first + 4
        assert batch(first + 2) == "apps:false"
        assert batch(first + 3) == "deployments:true"
        # A key change: the old key's tombstone, then the new image.
        assert batch(first + 4) == "github_deliveries:true,github_deliveries:false", batch(first + 4)

    with subtest("a rolled-back write leaves nothing"):
        before, rows = head(), events()
        q("BEGIN; INSERT INTO apps (name) VALUES ('ghost'); DELETE FROM builds; ROLLBACK;")
        assert head() == before and events() == rows

    with subtest("settings: only the four deploy keys, through the function"):
        before, rows = head(), events()
        q("UPDATE settings SET value = '\"rotated\"' WHERE key = 'auth.localSessionSecret'")
        q("INSERT INTO settings (key, value) VALUES ('auth.localSetupToken', '{}')")
        q("DELETE FROM settings WHERE key = 'auth.localSetupToken'")
        q("UPDATE settings SET value = '\"light\"' WHERE key = 'ui.theme'")
        assert head() == before, "a non-deploy settings write took a batch"
        assert events() == rows, "a non-deploy settings write left a capture row"
        assert q("SELECT count(*) FROM deploy_history.event WHERE image::text LIKE '%auth.%'") == "0"
        # Each deploy key's change is one batch: its image, or its tombstone.
        q("INSERT INTO settings (key, value) VALUES ('builds.reportFailures', '{}')")
        q("UPDATE settings SET value = '{\"x\": 1}' WHERE key = 'builds.reportFailures'")
        q("DELETE FROM settings WHERE key = 'builds.reportFailures'")
        assert head() == before + 3
        last = q(
            "SELECT removed || ' ' || image::text FROM deploy_history.event ORDER BY position DESC, ordinal DESC LIMIT 1"
        )
        assert last == 'true {"key": "builds.reportFailures"}', last
        for key in ("builds.reportFailures", "github.app.creation", "github.app.pendingApply"):
            q(f"INSERT INTO settings (key, value) VALUES ('{key}', '{{}}')")
        keys = q(as_role(
            "SELECT string_agg(image::jsonb->>'key', ',' ORDER BY image::jsonb->>'key') FROM deploy_history.settings_images() image"
        ))
        assert keys == "builds.lastSweep,builds.reportFailures,github.app.creation,github.app.pendingApply", keys
        machine.fail(psql(as_role("SELECT key FROM settings")))

    with subtest("the follower takes the batches since into the same copy"):
        followed = follow()
        assert followed["seeded"] == 0 and followed["replaced"] == 0, followed
        assert followed["advanced"] == head() - first, (followed, head(), first)

    armed = {k: median(k) for k in ("builds.lastSweep", "ui.theme")}
    for k in unarmed:
        print(f"settings write, {k}: unarmed {unarmed[k]:.3f} ms, armed {armed[k]:.3f} ms (median of 50)")

    with subtest("remove drops the capture and the login, twice"):
        for _ in range(2):
            out = machine.succeed("${remove}/bin/deploy-capture-remove")
            assert "deploy-capture: removed" in out, out
        assert q("SELECT count(*) FROM pg_namespace WHERE nspname = 'deploy_history'") == "0"
        assert q("SELECT rolcanlogin FROM pg_roles WHERE rolname = '${role}'") == "f"
        machine.fail("test -e ${passFile}")
        q("INSERT INTO apps (name) VALUES ('after')")
        machine.fail("${check}")
  '';
}
