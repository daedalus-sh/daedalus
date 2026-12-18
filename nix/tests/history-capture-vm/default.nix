# A VM test of the game history capture (wave 6.3.2) on a disposable
# PostgreSQL of the box's major: the box's own unit script and SQL
# (nix/stacks/daedalus/assets/history-capture.{sh,sql}) over the app's real
# game schema (app/drizzle 0032 and 0033, owned by an app role, as on the
# box) and the `nodes` and `settings` tables it also captures, and the
# controller's own source and mirror (`live_postgres` in
# agent/src/service/history.rs, from the agent's test binary). check.sh
# beside this is the run: write cost, the unit and its refusals, and the
# Rust side with a crash and a logical restore.
#
# Not a flake check (the operator's rule: no VM builds in CI). Run it by hand
# after changing the capture, its SQL or the mirror:
# `nix build --no-link -L .#vmtest-history-capture`.
{ pkgs }:
let
  postgresql = pkgs.postgresql_19;
  agent = pkgs.callPackage ../../pkgs/daedalus-agent.nix { };
  # The agent's library tests, built as the package builds the agent; the
  # one this runs is `#[ignore]`d everywhere else.
  # The tests read fixtures beyond the package's own files (install.sh, the
  # edge's feeds), so they build from the whole crate.
  crate = ../../../agent;
  historyTest = agent.overrideAttrs (old: {
    pname = "daedalus-agent-lib-tests";
    src = pkgs.lib.fileset.toSource {
      root = crate;
      fileset = pkgs.lib.fileset.difference crate (pkgs.lib.fileset.maybeMissing (crate + "/target"));
    };
    nativeBuildInputs = old.nativeBuildInputs ++ [ pkgs.jq ];
    buildPhase = ''
      runHook preBuild
      cargo test --offline --release --no-default-features --features controller \
        --lib -p daedalus-agent --no-run --message-format=json >build.json
      runHook postBuild
    '';
    installPhase = ''
      runHook preInstall
      exe=$(jq -r 'select(.reason == "compiler-artifact" and .profile.test
        and .target.name == "daedalus_agent") | .executable' build.json | head -n 1)
      install -D "$exe" $out/bin/history-test
      runHook postInstall
    '';
    meta.mainProgram = "history-test";
  });
  schema = pkgs.runCommand "history-capture-schema" { } ''
    mkdir $out
    cp ${../../../app/drizzle/0032_league.sql} $out/0032_league.sql
    cp ${../../../app/drizzle/0033_aoe.sql} $out/0033_aoe.sql
    cp ${./nodes-settings.sql} $out/nodes-settings.sql
  '';
  assets = pkgs.runCommand "history-capture-assets" { } ''
    mkdir $out
    cp ${../../stacks/daedalus/assets/history-capture.sh} $out/history-capture.sh
    cp ${../../stacks/daedalus/assets/history-capture.sql} $out/history-capture.sql
  '';
  check = pkgs.writeShellApplication {
    name = "history-capture-check";
    runtimeInputs = [
      postgresql
      pkgs.coreutils
      pkgs.gnugrep
      pkgs.gnused
    ];
    runtimeEnv = {
      SCHEMA = "${schema}";
      ASSETS = "${assets}";
      HISTORY_TEST = "${historyTest}/bin/history-test";
      PGUSER = "postgres";
    };
    text = builtins.readFile ./check.sh;
  };
in
pkgs.testers.runNixOSTest {
  name = "history-capture";
  nodes.machine = {
    virtualisation.memorySize = 4096;
    virtualisation.diskSize = 4096;
    services.postgresql = {
      enable = true;
      package = postgresql;
      # A test cluster: every role over the socket, as the disposable
      # cluster of the old by-hand check did.
      authentication = pkgs.lib.mkForce "local all all trust";
    };
  };
  testScript = ''
    machine.wait_for_unit("postgresql.service")
    out = machine.succeed("${check}/bin/history-capture-check 2>&1")
    print(out)
    for line in (
        "PASS every retained image is its row as the snapshot reads it",
        "PASS unit twice, pgpass shape, eight reader and four app refusals",
        "PASS remove drops every trigger and the schema; the app writes on",
        "PASS live capture, ordered stream, checkpoint refusals, retention, epochs, crash, restore, thread",
    ):
        assert line in out, line
  '';
}
