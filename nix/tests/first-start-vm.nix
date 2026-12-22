# A VM test of a new box's first start (nix/stacks/daedalus/enrollment.nix):
# the controller, its unit and its host commands exactly as the example host
# evaluates them, over empty state directories. Nothing is run by hand. It
# ends with a first owner signed in, an authority record and an MCP token the
# /mcp door accepts, and then takes the parts away one at a time: a start that
# finds only some of them, or an older database, is refused and makes nothing.
#
# What is not the real unit: no containers (their sockets are absent, as they
# are while images are still being pulled), an empty page instead of the built
# UI, and the unit's PATH without claude.
#
# Not a flake check (no VM builds in CI). Run it by hand:
# `nix build .#vmtest-first-start -L`.
{ pkgs, host }:
let
  inherit (pkgs) lib;
  inherit (host) config;
  real = config.systemd.services.daedalus-controller;
  user = config.fleet.operator.user;
  site = config.fleet.webApps.daedalus.hostname;
  store = "${config.fleet.machineState}/controller";
  data = real.serviceConfig.WorkingDirectory;
  assets = pkgs.runCommand "assets-1" { } "mkdir $out && echo shell > $out/index.html";
  command =
    name:
    lib.findFirst (p: (p.name or "") == name) (throw "no ${name}") config.environment.systemPackages;
in
pkgs.testers.runNixOSTest {
  name = "first-start";
  nodes.machine = {
    virtualisation.memorySize = 2048;
    users.users.${user} = {
      isNormalUser = true;
      inherit (config.fleet.operator) uid;
      linger = true;
    };
    environment.systemPackages = [
      pkgs.jq
      pkgs.curl
      (command "daedalus-access-setup")
      (command "daedalus-access-repair")
    ];
    environment.etc."nixos/site".source = ../../example-host/site;
    # The controller's own rules, as they are.
    systemd.tmpfiles.rules = lib.filter (lib.hasInfix "daedalus") config.systemd.tmpfiles.rules;
    # What platform/podman.nix's state-paths does for these two on a box.
    systemd.services.state-paths = {
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        User = user;
      };
      script = "install -d -m 0700 ${store} ${data}";
    };
    systemd.services.daedalus-controller = {
      wantedBy = [ "multi-user.target" ];
      after = [
        "state-paths.service"
        "user@${toString config.fleet.operator.uid}.service"
      ];
      wants = [ "state-paths.service" ];
      environment = removeAttrs real.environment [
        "PATH"
        "LOCALE_ARCHIVE"
        "TZDIR"
      ];
      serviceConfig = real.serviceConfig // {
        Environment = map (
          v: if lib.hasPrefix "DAEDALUS_WEB_ASSETS=" v then "DAEDALUS_WEB_ASSETS=${assets}" else v
        ) real.serviceConfig.Environment;
      };
      unitConfig = { inherit (real.unitConfig) StartLimitBurst StartLimitIntervalSec; };
    };
  };
  testScript = ''
    import json

    UNIT = "daedalus-controller"
    STORE = "${store}"
    RECORD = "/var/lib/daedalus-enrollment/authority/record"
    MARKER = "/var/lib/daedalus-enrollment/first-start"
    WITNESS = "/var/lib/daedalus-enrollment-witness"
    CENSUS = "${lib.getExe config.fleet.census.checks.enrollment-authority.command}"
    HOST = "${site}"
    REVISION = "${baseNameOf assets}"

    def call(path, body, *headers):
        args = " ".join(f"-H '{h}'" for h in headers)
        return machine.succeed(
            f"su - ${user} -c \"cat > /tmp/body\" <<'JSON'\n{json.dumps(body)}\nJSON\n"
            f"setpriv --reuid=${user} --regid=users --clear-groups curl -sS -i --unix-socket /run/daedalus-web/web.sock "
            f"-H 'host: {HOST}' -H 'content-type: application/json' {args} "
            f"--data @/tmp/body http://{HOST}{path}"
        ).replace("\r", "")

    def browser(path, body, *headers):
        return call(path, body, f"origin: https://{HOST}", "sec-fetch-site: same-origin", *headers)

    def mcp(token):
        out = call("/mcp", {"jsonrpc": "2.0", "id": 1, "method": "tools/list"},
                   f"authorization: Bearer {token}", "accept: application/json, text/event-stream")
        return out.split("\n", 1)[0].split()[1]

    def up():
        machine.wait_for_unit(UNIT)
        # The socket file outlives a stopped controller: wait for an answer.
        machine.wait_until_succeeds(
            f"setpriv --reuid=${user} --regid=users --clear-groups curl -sS --unix-socket /run/daedalus-web/web.sock"
            f" -H 'host: {HOST}' http://{HOST}/access/api/session", timeout=60)
        machine.succeed(CENSUS)

    def refused(*words):
        # -shm is SQLite's scratch index, rewritten by any reader.
        machine.succeed("journalctl --rotate && journalctl --vacuum-time=1s")
        before = machine.succeed("find /var/lib/daedalus-enrollment* " + STORE + " -type f ! -name '*-shm' | sort | xargs sha256sum")
        machine.fail(f"systemctl start {UNIT}")
        machine.succeed(f"systemctl stop {UNIT}; systemctl reset-failed {UNIT}; true")
        log = machine.succeed(f"journalctl -u {UNIT} -o cat")
        for w in words:
            assert w in log, f"{w!r} not in: {log}"
        after = machine.succeed("find /var/lib/daedalus-enrollment* " + STORE + " -type f ! -name '*-shm' | sort | xargs sha256sum")
        assert before == after, f"a refused start changed something:\n{before}\n{after}"
        machine.fail(CENSUS)

    with subtest("an empty box starts by itself, with an authority of its own"):
        up()
        print(machine.succeed(f"journalctl -u {UNIT} -o cat | head -20"))
        assert machine.succeed(f"stat -c '%U %a' {RECORD}").split() == ["root", "644"]
        assert machine.succeed(f"stat -c '%U %a' {WITNESS}").split() == ["${user}", "700"]
        machine.fail(f"test -e {MARKER}")

    machine.succeed(f"systemctl stop {UNIT} && cp -a {STORE} /root/old && systemctl start {UNIT}")
    up()

    with subtest("the first owner, and a token for /mcp"):
        code = machine.succeed("su - ${user} -c daedalus-access-setup").strip().split("\n")[-1].strip()
        out = browser("/access/api/setup", {"code": code, "username": "alice", "password": "a long enough passphrase"})
        assert " 200 " in out.split("\n", 1)[0], out
        cookie = next(l for l in out.split("\n") if l.lower().startswith("set-cookie:")).split(":", 1)[1].split(";")[0].strip()
        out = browser("/operations/settings.mint_mcp_token",
                      {"id": "settings.mint_mcp_token", "version": 1, "revision": REVISION,
                       "requestId": "00000000-0000-4000-8000-000000000001",
                       "input": {"label": "laptop", "scope": "read"}}, f"cookie: {cookie}")
        found = [w for w in out.replace('"', " ").split() if w.startswith("dmcp_")]
        print(out.split("\n\n", 1)[0])
        assert found, out
        token = found[0]
        assert mcp(token) == "200", mcp(token)
        assert mcp("nobody") == "401"

    with subtest("a second start only checks, and keeps everything"):
        record = machine.succeed(f"sha256sum {RECORD}")
        machine.succeed(f"systemctl restart {UNIT}")
        up()
        assert record == machine.succeed(f"sha256sum {RECORD}")
        assert mcp(token) == "200"

    machine.succeed(f"systemctl stop {UNIT}")

    with subtest("an older database is refused"):
        machine.succeed(f"mv {STORE} /root/now && cp -a /root/old {STORE}")
        refused("disagree", "daedalus-access-repair")
        machine.succeed(f"rm -r {STORE} && mv /root/now {STORE}")

    with subtest("each missing part is named, and none is made"):
        machine.succeed(f"mv {RECORD} /root/record")
        refused("the host's record missing", "daedalus-access-repair")
        machine.succeed(f"mv /root/record {RECORD}")
        machine.succeed(f"cp -a {WITNESS} /root/witness && find {WITNESS} -type f -delete")
        refused("the witness missing", "daedalus-access-repair")
        machine.succeed(f"cp -a /root/witness/. {WITNESS}/")
        machine.succeed(f"cp -a {STORE} /root/now && rm {STORE}/core.sqlite*")
        refused("the database's enrollment missing", "daedalus-access-repair")
        machine.succeed(f"rm -r {STORE} && mv /root/now {STORE}")

    with subtest("whole again, it starts and the token still works"):
        machine.succeed(f"systemctl start {UNIT}")
        up()
        assert mcp(token) == "200"

    with subtest("a first start cut off before its record is finished"):
        machine.succeed(
            f"systemctl stop {UNIT} && rm {STORE}/core.sqlite* {RECORD} /var/lib/daedalus-mcp/revoked"
            f" && find {WITNESS} -type f -delete && touch {MARKER} && systemctl start {UNIT}")
        up()
        machine.fail(f"test -e {MARKER}")
        assert mcp(token) == "401"
  '';
}
