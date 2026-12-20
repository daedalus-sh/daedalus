# A VM test of the deploy ownership gate (Daedalus 1.0 wave 6.8.6) on a
# disposable PostgreSQL: the box's own converge script
# (nix/stacks/daedalus/assets/deploy-gate.sh, with its SQL), run as the
# daedalus-deploy-gate unit runs it. It proves:
#   - a fresh site converges, twice (idempotent), with the owner row at the
#     configured Rust writer: a site that never ran the transfer starts
#     under Rust ownership;
#   - a site as 6.8.5 left it (the capture's schema with a guard trigger on
#     Node's `apps`, the reader, operator and transfer roles, the owner row
#     at rust:2 with its checkpoint) converges at writer 2: the capture's
#     schema and the three roles go, the owner row and the activity stay,
#     Node's role can no longer write its frozen tables, and the files the
#     capture and the handoff left are deleted;
#   - a writer the owner row does not name fails the unit, and changes nothing;
#   - the Rust Apply's gate (`deploy_history.apply_gate`) admits, checks and
#     finishes a claim for the named writer only, as Node's role.
#
# Not a flake check (the operator's rule: no VM builds in CI). Run it by hand
# after changing the gate: `nix build --no-link -L .#vmtest-deploy-gate`.
{ pkgs }:
let
  psqlBin = "${pkgs.postgresql_17}/bin/psql";
  stale = "/var/lib/deploy-check/pgpass /var/lib/deploy-check/handoff.pgpass";
  # What 6.8.2–6.8.5 left on the box, cut to what the gate must clean up.
  legacy = pkgs.writeText "legacy.sql" ''
    CREATE TABLE apps (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), name text NOT NULL);
    CREATE TABLE builds (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), app_id uuid);
    ALTER TABLE apps OWNER TO daedalus;
    ALTER TABLE builds OWNER TO daedalus;
    INSERT INTO apps (name) VALUES ('alpha');
    CREATE SCHEMA deploy_history;
    CREATE TABLE deploy_history.head (singleton boolean PRIMARY KEY, position bigint);
    CREATE FUNCTION deploy_history.lock() RETURNS trigger LANGUAGE plpgsql AS $$
    BEGIN RAISE EXCEPTION 'deploy tables frozen'; END $$;
    CREATE TRIGGER apps_lock BEFORE INSERT OR UPDATE OR DELETE ON apps
      FOR EACH STATEMENT EXECUTE FUNCTION deploy_history.lock();
    CREATE ROLE daedalus_deploy_history NOLOGIN;
    CREATE ROLE daedalus_deploy_operator NOLOGIN;
    CREATE ROLE daedalus_deploy_transfer NOLOGIN NOINHERIT;
    GRANT CONNECT ON DATABASE daedalus TO daedalus_deploy_history;
    GRANT USAGE ON SCHEMA deploy_history TO daedalus_deploy_history;
    GRANT SELECT ON apps TO daedalus_deploy_history;
    CREATE TABLE public.deploy_owner (
      singleton boolean PRIMARY KEY CHECK (singleton),
      executor text NOT NULL CHECK (executor IN ('legacy','rust')),
      generation bigint NOT NULL CHECK (generation > 0),
      paused boolean NOT NULL,
      checkpoint text CHECK (checkpoint ~ '^[0-9a-f]{64}$'),
      CHECK (generation = 1 OR checkpoint IS NOT NULL)
    );
    INSERT INTO public.deploy_owner VALUES (true, 'rust', 2, false, repeat('ab', 32));
    CREATE TABLE public.deploy_activity (
      id uuid PRIMARY KEY, generation bigint NOT NULL,
      kind text NOT NULL CHECK (kind ~ '^[a-z][a-z0-9.-]{0,63}$'),
      started_at timestamptz NOT NULL DEFAULT clock_timestamp()
    );
    INSERT INTO public.deploy_activity (id, generation, kind)
      VALUES ('00000000-0000-4000-8000-000000000001', 2, 'scheduler');
  '';
  # deploy-gate.sh reaches the cluster as `podman exec -i pg psql …`; in
  # the VM the cluster is the host's own.
  podman = pkgs.writeShellScriptBin "podman" ''
    [ "$1 $2 $3 $4" = "exec -i pg psql" ] || { echo "unexpected: podman $*" >&2; exit 2; }
    shift 4
    exec /run/wrappers/bin/sudo -u postgres ${psqlBin} "$@"
  '';
  gate =
    writer:
    pkgs.writeShellApplication {
      name = "deploy-gate-${toString writer}";
      runtimeInputs = [
        podman
        pkgs.coreutils
      ];
      runtimeEnv = {
        DB = "daedalus";
        SQL = "${../stacks/daedalus/assets/deploy-gate.sql}";
        WRITER = toString writer;
        STALE = stale;
      };
      text = builtins.readFile ../stacks/daedalus/assets/deploy-gate.sh;
    };
  gate1 = gate 1;
  gate2 = gate 2;
  gate3 = gate 3;
in
pkgs.testers.runNixOSTest {
  name = "deploy-gate";
  nodes.machine = {
    services.postgresql = {
      enable = true;
      package = pkgs.postgresql_17;
      ensureDatabases = [ "daedalus" ];
      ensureUsers = [
        {
          name = "daedalus";
          ensureDBOwnership = true;
        }
      ];
    };
  };
  testScript = ''
    import shlex

    def psql(sql, user="postgres"):
        return f"sudo -u postgres psql -X -q -d daedalus -tA -v ON_ERROR_STOP=1 -c {shlex.quote(sql)}"

    def q(sql):
        return machine.succeed(psql(sql)).strip()

    def as_node(sql):
        # Node's privileges, in a session the peer-authenticated superuser opened.
        return psql("SET ROLE daedalus; " + sql)

    def owner():
        return q("SELECT executor || ':' || generation || ':' || paused FROM deploy_owner")

    def gate_call(w, g, action, token="00000000-0000-4000-8000-0000000000aa"):
        return as_node(f"SELECT deploy_history.apply_gate('{w}', {g}, '{action}', '{token}')")

    machine.wait_for_unit("postgresql.service")
    machine.wait_until_succeeds(psql("SELECT 1 FROM pg_roles WHERE rolname = 'daedalus'"))

    with subtest("a fresh site starts under Rust ownership, twice"):
        for _ in range(2):
            out = machine.succeed("${gate1}/bin/deploy-gate-1")
            assert "deploy-gate: converged (owner rust:1)" in out, out
        assert owner() == "rust:1:false", owner()
        machine.succeed(gate_call("rust", 1, "claim"))
        machine.succeed(gate_call("rust", 1, "check"))
        machine.succeed(gate_call("rust", 1, "finish"))
        machine.fail(gate_call("legacy", 1, "claim"))
        machine.fail(gate_call("rust", 2, "claim"))
        # Only postgres changes the owner row.
        machine.fail(as_node("UPDATE deploy_owner SET generation = 5"))

    machine.succeed("sudo -u postgres psql -X -q -c 'DROP DATABASE daedalus' -c 'CREATE DATABASE daedalus OWNER daedalus'")
    machine.succeed("sudo -u postgres psql -X -q -d daedalus -v ON_ERROR_STOP=1 -f ${legacy}")
    machine.succeed("mkdir -p /var/lib/deploy-check && touch ${stale}")

    with subtest("a writer the owner row does not name fails, and changes nothing"):
        machine.fail("${gate3}/bin/deploy-gate-3")
        assert owner() == "rust:2:false", owner()

    with subtest("a site as 6.8.5 left it converges at its writer, twice"):
        for _ in range(2):
            out = machine.succeed("${gate2}/bin/deploy-gate-2")
            assert "deploy-gate: converged (owner rust:2)" in out, out
        assert owner() == "rust:2:false", owner()
        assert q("SELECT checkpoint FROM deploy_owner") == "ab" * 32
        assert q("SELECT count(*) FROM deploy_activity") == "1"
        roles = q("SELECT count(*) FROM pg_roles WHERE rolname LIKE 'daedalus_deploy_%'")
        assert roles == "0", roles
        assert q("SELECT count(*) FROM pg_trigger WHERE tgname = 'apps_lock'") == "0"
        assert q("SELECT count(*) FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace WHERE n.nspname = 'deploy_history'") == "1"
        assert q("SELECT to_regclass('deploy_history.head') IS NULL") == "t"
        machine.fail("test -e /var/lib/deploy-check/pgpass")
        machine.fail("test -e /var/lib/deploy-check/handoff.pgpass")

    with subtest("Node's role reads its frozen tables and writes none"):
        assert machine.succeed(as_node("SELECT name FROM apps")).strip() == "alpha"
        machine.fail(as_node("INSERT INTO apps (name) VALUES ('beta')"))
        machine.fail(as_node("DELETE FROM builds"))
        machine.fail(as_node("TRUNCATE apps"))

    with subtest("the Apply's gate answers the Rust writer at 2 alone"):
        machine.succeed(gate_call("rust", 2, "claim"))
        machine.succeed(gate_call("rust", 2, "check"))
        machine.succeed(gate_call("rust", 2, "release"))
        machine.fail(gate_call("rust", 2, "check"))
        machine.fail(gate_call("rust", 1, "claim"))
        machine.fail(gate_call("legacy", 2, "claim"))

    with subtest("a migration that drops the tables leaves the gate converging"):
        q("DROP TABLE apps, builds")
        out = machine.succeed("${gate2}/bin/deploy-gate-2")
        assert "deploy-gate: converged (owner rust:2)" in out, out
  '';
}
